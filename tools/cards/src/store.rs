// SPDX-License-Identifier: MIT OR Apache-2.0
//! ChunkTech storage via `names chunk put` and wallet low-balance guard (< 20M LEZ).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::card::{format_count, strip_account_prefix};

/// Stop storing new cards when the payer wallet's balance drops below 20,000,000 LEZ (20M).
pub const MIN_WALLET_BALANCE: u128 = 20_000_000;

/// Configuration for invoking the `names` CLI against `CARDS_WALLET`.
#[derive(Debug, Clone)]
pub struct StoreConfig {
    pub names_bin: PathBuf,
    pub wallet_dir: PathBuf,
    pub from_account: Option<String>,
    pub wallet_password: Option<String>,
    pub rpc_url: String,
    pub chunk_program: Option<String>,
    pub lns_registry: Option<String>,
    pub network: Option<String>,
    pub min_balance: u128,
}

/// Errors returned by balance checks and ChunkTech uploads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// Wallet balance is below the configured safety floor (default 20M LEZ).
    LowBalance {
        account: String,
        balance: u128,
        minimum: u128,
    },
    /// Operational / CLI / RPC error.
    Failed(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LowBalance {
                account,
                balance,
                minimum,
            } => write!(
                f,
                "wallet balance is low: Public/{account} has {} LEZ (minimum required: {} LEZ). Refill CARDS_WALLET before storing more cards.",
                format_u128(*balance),
                format_u128(*minimum),
            ),
            Self::Failed(msg) => f.write_str(msg),
        }
    }
}

/// Formats a `u128` with comma separators.
#[must_use]
pub fn format_u128(n: u128) -> String {
    if let Ok(small) = u64::try_from(n) {
        return format_count(small);
    }
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

/// Parses `names balance` stdout and selects the payer account + balance.
///
/// Format produced by `names balance`:
/// ```text
/// public accounts (seen on chain):
///   Public/<id>  <balance>  (default)
///   Public/<id2>  <balance2>
/// ```
pub fn parse_balance_output(
    stdout: &str,
    requested_from: Option<&str>,
) -> Result<(String, u128), String> {
    let want = requested_from
        .map(strip_account_prefix)
        .filter(|s| !s.is_empty());

    let mut entries: Vec<(String, Result<u128, String>, bool)> = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("Public/") else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let Some(acct) = parts.next() else {
            continue;
        };
        let Some(bal_tok) = parts.next() else {
            continue;
        };
        let is_default = parts.any(|p| p == "(default)");
        let parsed = bal_tok
            .parse::<u128>()
            .map_err(|_| format!("Public/{acct} balance could not be read ('{bal_tok}')"));
        entries.push((acct.to_owned(), parsed, is_default));
    }

    if entries.is_empty() {
        return Err(
            "no public account found in CARDS_WALLET (`names balance` listed none)".to_owned(),
        );
    }

    let chosen = if let Some(target) = want {
        entries
            .into_iter()
            .find(|(acct, _, _)| acct == target)
            .ok_or_else(|| format!("account Public/{target} not found in CARDS_WALLET"))?
    } else if let Some(def) = entries.iter().position(|(_, _, is_def)| *is_def) {
        entries.swap_remove(def)
    } else if let Some(best_idx) = entries
        .iter()
        .enumerate()
        .filter_map(|(idx, (_, bal, _))| bal.as_ref().ok().map(|b| (idx, *b)))
        .max_by_key(|(_, b)| *b)
        .map(|(idx, _)| idx)
    {
        entries.swap_remove(best_idx)
    } else {
        entries.remove(0)
    };

    let balance = chosen.1?;
    Ok((chosen.0, balance))
}

/// Parses JSON progress lines emitted by `names chunk put --json` and returns a `cid://...` URI.
pub fn parse_chunk_put_cid(stdout: &str) -> Result<String, String> {
    for line in stdout.lines().rev() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if val.get("event").and_then(Value::as_str) == Some("done") {
            if let Some(cid) = val.get("cid").and_then(Value::as_str) {
                let clean = cid.trim();
                if !clean.is_empty() {
                    return Ok(normalize_cid_uri(clean));
                }
            }
        }
    }
    Err(format!(
        "names chunk put did not emit a done event with cid (stdout: {})",
        stdout.trim()
    ))
}

/// Ensures a CID string carries the `cid://` scheme prefix.
#[must_use]
pub fn normalize_cid_uri(cid: &str) -> String {
    let trimmed = cid.trim();
    if trimmed.starts_with("cid://") {
        trimmed.to_owned()
    } else {
        format!("cid://{trimmed}")
    }
}

fn configure_names_cmd(cfg: &StoreConfig) -> Command {
    let mut cmd = Command::new(&cfg.names_bin);
    cmd.env("LEE_WALLET_HOME_DIR", &cfg.wallet_dir);
    if let Some(pw) = &cfg.wallet_password {
        cmd.env("LEE_WALLET_PASSWORD", pw);
    }
    if let Some(prog) = &cfg.chunk_program {
        if !prog.trim().is_empty() {
            cmd.env("LEZ_CHUNK_PROGRAM", prog.trim());
        }
    }
    if let Some(net) = &cfg.network {
        let net_trimmed = net.trim();
        if !net_trimmed.is_empty() {
            cmd.arg("--network").arg(net_trimmed);
            // Built-in `local` profile has no default LNS registry, so `names balance`
            // requires `--program` / `LOGOS_NAMES_PROGRAM` to parse its top-level CLI args.
            if net_trimmed == "local" && std::env::var("LOGOS_NAMES_PROGRAM").is_err() {
                let fallback_prog = cfg
                    .lns_registry
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        cfg.chunk_program
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                    })
                    .unwrap_or("7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U");
                cmd.arg("--program").arg(fallback_prog);
            }
        }
    }
    cmd.arg("--rpc").arg(&cfg.rpc_url);
    cmd
}

/// Checks `CARDS_WALLET` public balance via `names balance` and enforces `balance >= min_balance`.
pub fn check_wallet_balance(cfg: &StoreConfig) -> Result<(String, u128), StoreError> {
    if !cfg.wallet_dir.exists() {
        return Err(StoreError::Failed(format!(
            "CARDS_WALLET directory does not exist: {}",
            cfg.wallet_dir.display()
        )));
    }
    let mut cmd = configure_names_cmd(cfg);
    cmd.arg("balance");
    let output = cmd.output().map_err(|e| {
        StoreError::Failed(format!(
            "failed to run {} balance: {e}",
            cfg.names_bin.display()
        ))
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(StoreError::Failed(format!(
            "names balance failed (exit {:?}): {}",
            output.status.code(),
            if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            }
        )));
    }

    let (account, balance) =
        parse_balance_output(&stdout, cfg.from_account.as_deref()).map_err(StoreError::Failed)?;
    if balance < cfg.min_balance {
        return Err(StoreError::LowBalance {
            account,
            balance,
            minimum: cfg.min_balance,
        });
    }
    Ok((account, balance))
}

/// Stores `png_path` on LEZ with ChunkTech via `names chunk put --json`, returning `cid://...`.
pub fn store_card_png(
    cfg: &StoreConfig,
    payer_account: &str,
    png_path: &Path,
    resume_state_path: &Path,
) -> Result<String, StoreError> {
    if let Some(parent) = resume_state_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut cmd = configure_names_cmd(cfg);
    cmd.arg("chunk")
        .arg("put")
        .arg("--json")
        .arg("--mime")
        .arg("image/png")
        .arg("--from")
        .arg(format!("Public/{}", strip_account_prefix(payer_account)))
        .arg("--state")
        .arg(resume_state_path)
        .arg(png_path);

    let output = cmd.output().map_err(|e| {
        StoreError::Failed(format!(
            "failed to run {} chunk put: {e}",
            cfg.names_bin.display()
        ))
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(StoreError::Failed(format!(
            "names chunk put failed (exit {:?}): {}{}",
            output.status.code(),
            stderr.trim(),
            if stdout.trim().is_empty() {
                String::new()
            } else {
                format!(" | stdout: {}", stdout.trim())
            }
        )));
    }

    let cid = parse_chunk_put_cid(&stdout).map_err(StoreError::Failed)?;
    let _ = fs::remove_file(resume_state_path);
    Ok(cid)
}
