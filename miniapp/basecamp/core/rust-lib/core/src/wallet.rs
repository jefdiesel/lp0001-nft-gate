// SPDX-License-Identifier: MIT OR Apache-2.0
//! Built-in LEZ wallet storage management and `pioneers` helper CLI runner.
//!
//! Security boundary:
//! - Wallet lives in `<data_dir>/wallet` (mode `0700`).
//! - Random 32-byte hex password lives in `<data_dir>/wallet.pass` (mode `0600`) — a known testnet
//!   limit documented in the report.
//! - Password is passed to the helper binary via `LEE_WALLET_PASSWORD` env var (never argv).
//! - NO function here returns keys, the password, or recovery words.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{ensure_private_dir, write_private_atomic, NetworkConfig};
use crate::prover::{bin_dir, find_helper, find_r0vm};

pub const EXIT_NOT_SEEN_YET: i32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedAccounts {
    pub public: String,
    #[serde(default)]
    pub public_initial_key: String,
    pub private: String,
}

#[derive(Debug, Clone)]
pub enum CliError {
    NotSeenYet { hash: String, message: String },
    Failed(String),
}

impl CliError {
    pub fn message(&self) -> &str {
        match self {
            CliError::NotSeenYet { message, .. } => message,
            CliError::Failed(m) => m,
        }
    }
}

pub fn wallet_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("wallet")
}

pub fn password_path(data_dir: &Path) -> PathBuf {
    data_dir.join("wallet.pass")
}

pub fn accounts_cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join("accounts.json")
}

/// Loads the random wallet password from `<data_dir>/wallet.pass` (mode `0600`), creating one
/// on first run via OS CSPRNG (`getrandom`). Never logged or returned via any module method.
pub fn load_or_create_password(data_dir: &Path) -> Result<String, String> {
    ensure_private_dir(data_dir)?;
    let path = password_path(data_dir);
    if path.exists() {
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read wallet password file: {e}"))?;
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_owned());
        }
    }
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|e| format!("OS randomness unavailable: {e}"))?;
    let pass = hex::encode(bytes);
    write_private_atomic(&path, pass.as_bytes())?;
    Ok(pass)
}

pub fn load_cached_accounts(data_dir: &Path) -> Option<CachedAccounts> {
    let raw = std::fs::read_to_string(accounts_cache_path(data_dir)).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_cached_accounts(data_dir: &Path, accounts: &CachedAccounts) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(accounts)
        .map_err(|e| format!("cannot encode account cache: {e}"))?;
    write_private_atomic(&accounts_cache_path(data_dir), &bytes)
}

/// Runs the `pioneers` helper binary with `args`, passing the wallet password in env (never argv)
/// and wiring `RISC0_SERVER_PATH` + `RISC0_PROVER=ipc` when outside dev mode.
pub fn run_helper_json(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &[String],
) -> Result<Value, CliError> {
    let helper = find_helper(data_dir, helper_override).ok_or_else(|| {
        CliError::Failed(
            "The Logos Pioneers helper binary isn't installed yet. Install the proving tools first."
                .to_owned(),
        )
    })?;
    let wdir = wallet_dir(data_dir);
    ensure_private_dir(&wdir).map_err(CliError::Failed)?;
    let password = load_or_create_password(data_dir).map_err(CliError::Failed)?;

    let mut cmd = Command::new(&helper);
    cmd.arg("--network")
        .arg(if cfg.cli_network.trim().is_empty() {
            "lez-testnet"
        } else {
            cfg.cli_network.trim()
        })
        .arg("--sequencer")
        .arg(cfg.rpc.trim())
        .args(args)
        .env("LEE_WALLET_HOME_DIR", &wdir)
        .env("LEE_WALLET_PASSWORD", &password)
        .stdin(Stdio::null());

    // Put our data_dir/bin first on PATH so helper and r0vm resolve cleanly.
    let mut path_parts = vec![bin_dir(data_dir).display().to_string()];
    if let Some(parent) = helper.parent() {
        path_parts.push(parent.display().to_string());
    }
    if let Ok(existing) = std::env::var("PATH") {
        path_parts.push(existing);
    }
    cmd.env("PATH", path_parts.join(":"));

    let dev_mode = std::env::var("RISC0_DEV_MODE").as_deref() == Ok("1");
    if !dev_mode {
        if let Some(r0vm) = find_r0vm(data_dir, Some(&helper)) {
            cmd.env("RISC0_SERVER_PATH", r0vm);
            cmd.env("RISC0_PROVER", "ipc");
        }
    }

    let out = cmd
        .output()
        .map_err(|e| CliError::Failed(format!("could not start helper binary: {e}")))?;

    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let code = out.status.code();

    if code == Some(EXIT_NOT_SEEN_YET) || stdout.contains("NOT_SEEN_YET ") {
        let hash = extract_not_seen_hash(&stdout)
            .or_else(|| extract_not_seen_hash(&stderr))
            .unwrap_or_default();
        return Err(CliError::NotSeenYet {
            hash: hash.clone(),
            message: if hash.is_empty() {
                "Sent, not in a block yet. Do not send again; check again shortly.".to_owned()
            } else {
                format!(
                    "Sent ({hash}), not in a block yet. Do not send again; check again shortly."
                )
            },
        });
    }

    if !out.status.success() {
        let raw_err = last_nonempty_line(&stderr)
            .or_else(|| last_nonempty_line(&stdout))
            .unwrap_or_else(|| format!("helper exited with status {:?}", code));
        let cleaned = sanitize_error(&raw_err, &password);
        return Err(CliError::Failed(cleaned));
    }

    let line = last_nonempty_line(&stdout).ok_or_else(|| {
        CliError::Failed("helper succeeded but produced no JSON output".to_owned())
    })?;
    serde_json::from_str::<Value>(&line).map_err(|e| {
        CliError::Failed(format!(
            "helper produced unreadable JSON ({e}): {}",
            sanitize_error(&line, &password)
        ))
    })
}

pub fn ensure_wallet(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
) -> Result<CachedAccounts, String> {
    if let Some(cached) = load_cached_accounts(data_dir) {
        if wallet_dir(data_dir).join("storage.json").exists()
            && !cached.public.is_empty()
            && !cached.private.is_empty()
            && !cached.public_initial_key.is_empty()
        {
            return Ok(cached);
        }
    }
    let wdir = wallet_dir(data_dir);
    let args = vec![
        "app".to_owned(),
        "ensure-wallet".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
    ];
    let val = run_helper_json(data_dir, cfg, helper_override, &args)
        .map_err(|e| e.message().to_owned())?;
    let public = val["public"].as_str().unwrap_or_default().trim().to_owned();
    let public_initial_key = val["public_initial_key"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let private = val["private"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    if public.is_empty() || private.is_empty() {
        return Err("helper did not return public and private account IDs".to_owned());
    }
    let accounts = CachedAccounts {
        public,
        public_initial_key,
        private,
    };
    let _ = save_cached_accounts(data_dir, &accounts);
    Ok(accounts)
}

pub fn read_wallet_status(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
) -> Result<Value, String> {
    let wdir = wallet_dir(data_dir);
    let mut args = vec![
        "app".to_owned(),
        "status".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
    ];
    if !cfg.nft_program.trim().is_empty() {
        args.push("--nft-program".to_owned());
        args.push(cfg.nft_program.trim().to_owned());
    }
    if !cfg.collection.trim().is_empty() {
        args.push("--collection".to_owned());
        args.push(cfg.collection.trim().to_owned());
    }
    if !cfg.room_program.trim().is_empty() {
        args.push("--room-program".to_owned());
        args.push(cfg.room_program.trim().to_owned());
    }
    let val = run_helper_json(data_dir, cfg, helper_override, &args)
        .map_err(|e| e.message().to_owned())?;
    if let (Some(p), Some(pr)) = (val["public"].as_str(), val["private"].as_str()) {
        if !p.is_empty() && !pr.is_empty() {
            let init_key = val["public_initial_key"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned();
            let _ = save_cached_accounts(
                data_dir,
                &CachedAccounts {
                    public: p.to_owned(),
                    public_initial_key: init_key,
                    private: pr.to_owned(),
                },
            );
        }
    }
    Ok(val)
}

pub fn shield(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    amount: u128,
) -> Result<Value, CliError> {
    let wdir = wallet_dir(data_dir);
    let args = vec![
        "app".to_owned(),
        "shield".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--amount".to_owned(),
        amount.to_string(),
    ];
    run_helper_json(data_dir, cfg, helper_override, &args)
}

pub fn claim_private(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
) -> Result<Value, CliError> {
    let wdir = wallet_dir(data_dir);
    let mut args = vec![
        "app".to_owned(),
        "claim".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--mint-program".to_owned(),
        cfg.mint_program.trim().to_owned(),
        "--nft-program".to_owned(),
        cfg.nft_program.trim().to_owned(),
    ];
    if !cfg.mint_salt.trim().is_empty() && !cfg.mint_staging.trim().is_empty() {
        args.push("--salt".to_owned());
        args.push(cfg.mint_salt.trim().to_owned());
        args.push("--staging".to_owned());
        args.push(cfg.mint_staging.trim().to_owned());
    } else if !cfg.mint_config.trim().is_empty() {
        args.push("--mint-config".to_owned());
        args.push(cfg.mint_config.trim().to_owned());
    }
    run_helper_json(data_dir, cfg, helper_override, &args)
}

pub fn prove_onchain(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    room_program: &str,
    submission_id: &str,
    ttl_ms: u64,
) -> Result<Value, CliError> {
    let wdir = wallet_dir(data_dir);
    let args = vec![
        "app".to_owned(),
        "prove".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--gate".to_owned(),
        cfg.gate.trim().to_owned(),
        "--gate-image-id".to_owned(),
        cfg.gate_image_id.trim().to_owned(),
        "--nft-program".to_owned(),
        cfg.nft_program.trim().to_owned(),
        "--collection".to_owned(),
        cfg.collection.trim().to_owned(),
        "--room-program".to_owned(),
        room_program.trim().to_owned(),
        "--zone-id".to_owned(),
        cfg.zone_id.trim().to_owned(),
        "--submission-id".to_owned(),
        submission_id.trim().to_owned(),
        "--ttl-ms".to_owned(),
        ttl_ms.to_string(),
    ];
    run_helper_json(data_dir, cfg, helper_override, &args)
}

pub fn enter_room(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    room_program: &str,
    slot_hex: &str,
    message: &str,
) -> Result<Value, CliError> {
    let wdir = wallet_dir(data_dir);
    let args = vec![
        "app".to_owned(),
        "enter".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--room-program".to_owned(),
        room_program.trim().to_owned(),
        "--gate".to_owned(),
        cfg.gate.trim().to_owned(),
        "--slot".to_owned(),
        slot_hex.trim().to_owned(),
        "--message".to_owned(),
        message.to_owned(),
    ];
    run_helper_json(data_dir, cfg, helper_override, &args)
}

pub fn validate_room_message(msg: &str) -> Result<(), String> {
    let len = msg.len();
    if len == 0 {
        return Err("Write a short message before entering the room.".to_owned());
    }
    if len > 140 {
        return Err(format!(
            "Your message is {len} bytes; the maximum is 140 bytes."
        ));
    }
    if msg.chars().any(char::is_control) {
        return Err("Your message cannot contain control characters or line breaks.".to_owned());
    }
    Ok(())
}

/// Decodes a Borsh `RoomMessage::Act { slot: [u8; 32], message: String }` from hex.
/// Wire layout (from `programs/room/core/src/lib.rs` & `vectors/pioneers-vectors.json`):
/// tag `0x00` | slot (32 bytes) | u32 LE string length | UTF-8 bytes.
pub fn decode_room_act_hex(hex_str: &str) -> Result<(String, String), String> {
    let clean = hex_str
        .trim()
        .strip_prefix("0x")
        .or_else(|| hex_str.trim().strip_prefix("0X"))
        .unwrap_or(hex_str.trim());
    let bytes = hex::decode(clean).map_err(|_| "instruction_hex is not valid hex".to_owned())?;
    if bytes.len() < 1 + 32 + 4 || bytes[0] != 0 {
        return Err("instruction_hex is not a Room::Act message".to_owned());
    }
    let slot_hex = hex::encode(&bytes[1..33]);
    let msg_len = u32::from_le_bytes([bytes[33], bytes[34], bytes[35], bytes[36]]) as usize;
    if bytes.len() != 37 + msg_len {
        return Err("Room::Act message length mismatch".to_owned());
    }
    let message = String::from_utf8(bytes[37..].to_vec())
        .map_err(|_| "Room::Act message is not valid UTF-8".to_owned())?;
    validate_room_message(&message)?;
    Ok((slot_hex, message))
}

pub fn extract_not_seen_hash(text: &str) -> Option<String> {
    let idx = text.find("NOT_SEEN_YET ")?;
    let rest = &text[idx + "NOT_SEEN_YET ".len()..];
    let token: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    if token.len() == 64 {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

fn last_nonempty_line(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_owned)
}

fn sanitize_error(text: &str, password: &str) -> String {
    let stripped = text
        .trim()
        .strip_prefix("FAILED:")
        .unwrap_or(text.trim())
        .trim();
    if !password.is_empty() && stripped.contains(password) {
        stripped.replace(password, "[redacted]")
    } else {
        stripped.to_owned()
    }
}

/// Computes how much native LEZ needs to be shielded from public -> private so the private
/// account can cover `needed_private` (and, when public can afford it after keeping
/// `keep_public` for posting in the room, shield enough in ONE move to cover `also_cover`
/// net cost for the subsequent proof too!).
pub fn plan_shield_amount(
    public_balance: u128,
    private_balance: u128,
    needed_private: u128,
    also_cover: u128,
    keep_public: u128,
    shield_fee: u128,
) -> Result<u128, String> {
    if private_balance >= needed_private {
        return Ok(0);
    }
    let min_shield = needed_private.saturating_sub(private_balance);
    // Ideal private target for claim + prove: max(claim_reserve, claim_net + prove_reserve)
    // = ~16.5M so a single 25M faucet drip covers shield (~5.5M) + 16.5M shielded + ~3M public left!
    let ideal_total = if also_cover > 0 {
        needed_private.max(crate::config::DEFAULT_CLAIM_NET_COST.saturating_add(also_cover))
    } else {
        needed_private
    };
    let ideal_shield = ideal_total.saturating_sub(private_balance);

    // If public can afford the full run (ideal_shield + shield_fee + keep_public), shield once!
    if public_balance
        >= ideal_shield
            .saturating_add(shield_fee)
            .saturating_add(keep_public)
    {
        return Ok(ideal_shield);
    }
    // If public has more than min_shield + shield_fee + keep_public, shield as much as fits
    // while keeping `keep_public` for the final room entry!
    let max_keeping_public = public_balance
        .saturating_sub(shield_fee)
        .saturating_sub(keep_public);
    if max_keeping_public >= min_shield {
        return Ok(max_keeping_public.min(ideal_shield));
    }
    // Otherwise shield at least what this step needs (+ shield_fee).
    if public_balance >= min_shield.saturating_add(shield_fee) {
        return Ok(min_shield);
    }
    let short = min_shield
        .saturating_add(shield_fee)
        .saturating_sub(public_balance);
    Err(format!(
        "Not enough test LEZ yet: need {min_shield} more in your private account (plus {shield_fee} move fee); short by {short}. Claim test LEZ from the faucet first."
    ))
}
