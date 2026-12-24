// SPDX-License-Identifier: MIT OR Apache-2.0
//! Built-in LEZ wallet storage management and `pioneers` helper CLI runner.
//!
//! Security boundary:
//! - Wallet lives in `<data_dir>/wallet` (mode `0700`).
//! - Random 32-byte hex password lives in `<data_dir>/wallet.pass` (mode `0600`) — a known testnet
//!   limit documented in the report.
//! - Password is passed to the helper binary via `LEE_WALLET_PASSWORD` env var (never argv).
//! - NO function here returns keys, the password, or recovery words.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::config::{ensure_private_dir, write_private_atomic, NetworkConfig};
use crate::jobs::now_ms;
use crate::lns;
use crate::prover::{bin_dir, find_helper, find_r0vm, is_helper_outdated, HELPER_OUTDATED_MESSAGE};
use crate::rpc;
use crate::sync;

pub const DOMAIN_ROOM_USERNAME: &[u8] = b"lp-pioneers/username/v1";
pub const MAX_USERNAME_BYTES: usize = 32;

pub const EXIT_NOT_SEEN_YET: i32 = 3;
/// The helper's exit code when another helper run still holds the wallet folder's lock (helper
/// 0.3.1 on): an earlier run, for example one left from before the app was closed, is still
/// finishing. Its stderr line starts with [`WALLET_BUSY_MARK`].
pub const EXIT_WALLET_BUSY: i32 = 4;
pub const WALLET_BUSY_MARK: &str = "WALLET_BUSY";
/// What the app says while an earlier helper run still has the wallet (0.7.1).
pub const HELPER_BUSY_WORDS: &str =
    "The last step is still finishing in the background. Wait a minute, then try again.";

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

/// The wallet's public and private account IDs from `accounts.json` (written when the wallet is
/// made), without running the helper.
pub fn known_accounts(data_dir: &Path) -> Option<CachedAccounts> {
    load_cached_accounts(data_dir).filter(|a| !a.public.is_empty() && !a.private.is_empty())
}

/// One helper run at a time per wallet: every run opens the wallet storage and may write it, so
/// two at once could write older state over newer.
fn wallet_lock(data_dir: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    locks.entry(wallet_dir(data_dir)).or_default().clone()
}

/// Whether a helper run has this wallet right now.
pub fn wallet_busy(data_dir: &Path) -> bool {
    matches!(
        wallet_lock(data_dir).try_lock(),
        Err(TryLockError::WouldBlock)
    )
}

fn ensure_helper_up_to_date(
    data_dir: &Path,
    helper_override: Option<&Path>,
) -> Result<(), CliError> {
    if is_helper_outdated(data_dir, helper_override) {
        return Err(CliError::Failed(HELPER_OUTDATED_MESSAGE.to_owned()));
    }
    Ok(())
}

/// Runs the `pioneers` helper binary with `args` once it has the wallet (see `wallet_lock`): only
/// call it from a spawned thread or for a wallet no other run can hold.
pub fn run_helper_json(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &[String],
) -> Result<Value, CliError> {
    ensure_helper_up_to_date(data_dir, helper_override)?;
    let lock = wallet_lock(data_dir);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    run_helper_unlocked(data_dir, cfg, helper_override, args)
}

/// Runs a helper command that sends a transaction, then marks the cached status stale.
fn run_wallet_tx(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &[String],
) -> Result<Value, CliError> {
    run_wallet_tx_output(data_dir, cfg, helper_override, args, &mut String::new())
}

/// [`run_wallet_tx`], also putting what the helper printed into `stdout`.
fn run_wallet_tx_output(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &[String],
    stdout: &mut String,
) -> Result<Value, CliError> {
    ensure_helper_up_to_date(data_dir, helper_override)?;
    let lock = wallet_lock(data_dir);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let res = run_helper_output(data_dir, cfg, helper_override, args, stdout);
    sync::mark_changed(data_dir);
    res
}

/// Runs the `pioneers` helper binary with `args`, passing the wallet password in env (never argv)
/// and wiring `RISC0_SERVER_PATH` + `RISC0_PROVER=ipc` when outside dev mode. The caller holds
/// the wallet lock.
fn run_helper_unlocked(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &[String],
) -> Result<Value, CliError> {
    run_helper_output(data_dir, cfg, helper_override, args, &mut String::new())
}

/// [`run_helper_unlocked`], also putting what the helper printed into `stdout`.
fn run_helper_output(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &[String],
    stdout: &mut String,
) -> Result<Value, CliError> {
    let helper = find_helper(data_dir, helper_override).ok_or_else(|| {
        CliError::Failed(
            "The Logos Pioneers helper isn't in place yet. Press Install proving tools.".to_owned(),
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
        if let Some(r0vm) = find_r0vm(data_dir, cfg, Some(&helper)) {
            cmd.env("RISC0_SERVER_PATH", r0vm);
            cmd.env("RISC0_PROVER", "ipc");
        }
    }

    let out = cmd
        .output()
        .map_err(|e| CliError::Failed(format!("could not start helper binary: {e}")))?;

    *stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let code = out.status.code();

    if code == Some(EXIT_NOT_SEEN_YET) || stdout.contains("NOT_SEEN_YET ") {
        let hash = extract_not_seen_hash(stdout)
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

    if !out.status.success()
        && (code == Some(EXIT_WALLET_BUSY) || stderr.contains(WALLET_BUSY_MARK))
    {
        return Err(CliError::Failed(HELPER_BUSY_WORDS.to_owned()));
    }

    if !out.status.success() {
        let raw_err = last_nonempty_line(&stderr)
            .or_else(|| last_nonempty_line(stdout))
            .unwrap_or_else(|| format!("helper exited with status {:?}", code));
        let cleaned = sanitize_error(&raw_err, &password);
        return Err(CliError::Failed(cleaned));
    }

    let line = last_nonempty_line(stdout).ok_or_else(|| {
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
    if let Some(cached) = complete_cached_accounts(data_dir) {
        return Ok(cached);
    }
    let lock = wallet_lock(data_dir);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    make_wallet_unlocked(data_dir, cfg, helper_override)
}

/// The accounts for a module call that must not wait: `accounts.json`, or else the helper's
/// `ensure-wallet` (quick: a new wallet starts at the chain tip) if no other run has the wallet.
pub fn accounts_now(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
) -> Result<CachedAccounts, String> {
    if let Some(known) = known_accounts(data_dir) {
        return Ok(known);
    }
    let lock = wallet_lock(data_dir);
    let _held = match lock.try_lock() {
        Ok(held) => held,
        Err(TryLockError::Poisoned(p)) => p.into_inner(),
        Err(TryLockError::WouldBlock) => {
            return Err("Your wallet is still being set up; try again in a moment.".to_owned())
        }
    };
    make_wallet_unlocked(data_dir, cfg, helper_override)
}

fn complete_cached_accounts(data_dir: &Path) -> Option<CachedAccounts> {
    let cached = load_cached_accounts(data_dir)?;
    (wallet_dir(data_dir).join("storage.json").exists()
        && !cached.public.is_empty()
        && !cached.private.is_empty()
        && !cached.public_initial_key.is_empty())
    .then_some(cached)
}

/// Makes the wallet (or fills in `accounts.json`) with the helper; the caller holds the lock.
fn make_wallet_unlocked(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
) -> Result<CachedAccounts, String> {
    let wdir = wallet_dir(data_dir);
    let args = vec![
        "app".to_owned(),
        "ensure-wallet".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
    ];
    let val = run_helper_unlocked(data_dir, cfg, helper_override, &args)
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
    let lock = wallet_lock(data_dir);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let started_ms = now_ms();
    let val = run_helper_unlocked(data_dir, cfg, helper_override, &args)
        .map_err(|e| e.message().to_owned())?;
    sync::save_status(data_dir, started_ms, &val);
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
    run_wallet_tx(data_dir, cfg, helper_override, &args)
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
    run_wallet_tx(data_dir, cfg, helper_override, &args)
}

pub fn prove_onchain(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    room_program: &str,
    submission_id: &str,
    ttl_ms: u64,
) -> Result<Value, CliError> {
    prove_onchain_sent(
        data_dir,
        cfg,
        helper_override,
        room_program,
        submission_id,
        ttl_ms,
    )
    .0
}

/// [`prove_onchain`], also returning the slot and time window of a proof that was sent but not
/// seen in a block yet (None from a helper that doesn't print them).
pub fn prove_onchain_sent(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    room_program: &str,
    submission_id: &str,
    ttl_ms: u64,
) -> (Result<Value, CliError>, Option<Value>) {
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
    let mut stdout = String::new();
    let res = run_wallet_tx_output(data_dir, cfg, helper_override, &args, &mut stdout);
    let sent = stdout
        .lines()
        .find_map(|line| line.trim().strip_prefix("SENT_PROOF "))
        .and_then(|json| serde_json::from_str(json).ok());
    (res, sent)
}

pub fn enter_room(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    room_program: &str,
    slot_hex: &str,
    message: &str,
    username: &str,
) -> Result<Value, CliError> {
    let wdir = wallet_dir(data_dir);
    let mut args = vec![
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
        // One argument: a note may start with '-', which would read as another option.
        format!("--message={message}"),
    ];
    if !username.is_empty() {
        args.push("--username".to_owned());
        args.push(username.to_owned());
    }
    run_wallet_tx(data_dir, cfg, helper_override, &args)
}

pub fn prepare_picture_helper(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    file: &str,
) -> Result<Value, CliError> {
    let args = vec![
        "app".to_owned(),
        "prepare-picture".to_owned(),
        "--file".to_owned(),
        file.to_owned(),
    ];
    // `app prepare-picture` only reads the picture file and never opens the wallet, so it must not
    // wait for the wallet lock: this runs on the module thread, and a sync, proof or stuck send can
    // hold that lock for minutes, freezing every module call (and "Could not read that picture.").
    ensure_helper_up_to_date(data_dir, helper_override)?;
    run_helper_unlocked(data_dir, cfg, helper_override, &args)
}

pub fn chunk_upload(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    file: &str,
    existing_pieces_json: Option<&str>,
    art_list: bool,
    progress_file: Option<&Path>,
) -> Result<Value, CliError> {
    let wdir = wallet_dir(data_dir);
    let mut args = vec![
        "app".to_owned(),
        "chunk-upload".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--file".to_owned(),
        file.to_owned(),
    ];
    // A per-copy picture list (text), not a picture: needs helper 0.3.0.
    if art_list {
        args.push("--art-list".to_owned());
    }
    if let Some(prog) = cfg.chunk_programs.first().filter(|s| !s.trim().is_empty()) {
        args.push("--chunk-program".to_owned());
        args.push(prog.trim().to_owned());
    }
    if let Some(pieces) = existing_pieces_json.filter(|s| !s.trim().is_empty()) {
        args.push("--existing-pieces-json".to_owned());
        args.push(pieces.to_owned());
    }
    // The upload's progress (helper 0.3.0): a rerun checks on chain what was sent but not seen,
    // so a piece or manifest that landed late is never paid for twice.
    if let Some(p) = progress_file {
        args.push("--progress-file".to_owned());
        args.push(p.display().to_string());
    }
    run_wallet_tx(data_dir, cfg, helper_override, &args)
}

/// Stores a game run record (`lns-game-replay/1`) on ChunkTech from the room account (helper
/// 0.3.1, Finisher NFTs). `progress_file` lets a retry send only what is missing.
pub fn chunk_upload_replay(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    file: &Path,
    progress_file: &Path,
) -> Result<Value, CliError> {
    let wdir = wallet_dir(data_dir);
    let mut args = vec![
        "app".to_owned(),
        "chunk-upload".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--file".to_owned(),
        file.display().to_string(),
        "--replay".to_owned(),
    ];
    if let Some(prog) = cfg.chunk_programs.first().filter(|s| !s.trim().is_empty()) {
        args.push("--chunk-program".to_owned());
        args.push(prog.trim().to_owned());
    }
    args.push("--progress-file".to_owned());
    args.push(progress_file.display().to_string());
    run_wallet_tx(data_dir, cfg, helper_override, &args)
}

/// Opens `holding` (a public account of this wallet) as an empty NFT holding of `definition`,
/// paid by the room account (helper 0.3.1). An open holding is left as it is (`opened: false`).
pub fn holding_open(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    definition: &str,
    holding: &str,
) -> Result<Value, CliError> {
    let wdir = wallet_dir(data_dir);
    let args = vec![
        "app".to_owned(),
        "holding-open".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--nft-program".to_owned(),
        cfg.nft_program.trim().to_owned(),
        "--definition".to_owned(),
        definition.trim().to_owned(),
        "--holding".to_owned(),
        holding.trim().to_owned(),
    ];
    run_wallet_tx(data_dir, cfg, helper_override, &args)
}

#[allow(clippy::too_many_arguments)]
pub fn collection_init(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    mint_program: &str,
    name: &str,
    copies: u64,
    uri: &str,
    staging: Option<&str>,
    salt: Option<&str>,
) -> Result<Value, CliError> {
    let wdir = wallet_dir(data_dir);
    let mut args = vec![
        "app".to_owned(),
        "collection-init".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--mint-program".to_owned(),
        mint_program.trim().to_owned(),
        "--nft-program".to_owned(),
        cfg.nft_program.trim().to_owned(),
        // One argument: a name may start with '-', which would read as another option.
        format!("--name={name}"),
        "--copies".to_owned(),
        copies.to_string(),
        "--uri".to_owned(),
        uri.to_owned(),
    ];
    if let Some(st) = staging.filter(|s| !s.trim().is_empty()) {
        args.push("--staging".to_owned());
        args.push(st.trim().to_owned());
    }
    if let Some(s) = salt.filter(|s| !s.trim().is_empty()) {
        args.push("--salt".to_owned());
        args.push(s.trim().to_owned());
    }
    run_wallet_tx(data_dir, cfg, helper_override, &args)
}

/// Makes a fresh public account in the built-in wallet, checked unused on chain, and returns its
/// ID. `for_mint` (a mint program ID) also checks it is unused by that mint program (a
/// collection's staging account).
pub fn new_public_account(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    for_mint: Option<&str>,
) -> Result<String, CliError> {
    let wdir = wallet_dir(data_dir);
    let mut args = vec![
        "app".to_owned(),
        "new-public-account".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--nft-program".to_owned(),
        cfg.nft_program.trim().to_owned(),
    ];
    if let Some(mint) = for_mint.map(str::trim).filter(|m| !m.is_empty()) {
        args.push("--mint-program".to_owned());
        args.push(mint.to_owned());
    }
    let val = run_helper_json(data_dir, cfg, helper_override, &args)?;
    val["account"]
        .as_str()
        .map(|a| a.trim().trim_start_matches("Public/").to_owned())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| CliError::Failed("The helper did not return a new account.".to_owned()))
}

/// Claims one copy of `mint_config` under `mint_program`. `record_copy` is set for a mint v2
/// collection (the claim also writes the copy's number on chain; needs helper 0.3.0).
pub fn collection_claim(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    mint_program: &str,
    record_copy: bool,
    mint_config: &str,
    holding: Option<&str>,
) -> Result<Value, CliError> {
    let wdir = wallet_dir(data_dir);
    let mut args = vec![
        "app".to_owned(),
        "collection-claim".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--mint-program".to_owned(),
        mint_program.trim().to_owned(),
        "--nft-program".to_owned(),
        cfg.nft_program.trim().to_owned(),
        "--mint-config".to_owned(),
        mint_config.trim().to_owned(),
    ];
    if let Some(h) = holding.filter(|s| !s.trim().is_empty()) {
        args.push("--holding".to_owned());
        args.push(h.trim().to_owned());
    }
    if record_copy {
        args.push("--record-copy".to_owned());
    }
    run_wallet_tx(data_dir, cfg, helper_override, &args)
}

pub fn validate_room_message(msg: &str) -> Result<(), String> {
    let len = msg.len();
    if len > 140 {
        return Err(format!(
            "Your note is {len} bytes; the maximum is 140 bytes."
        ));
    }
    if msg.chars().any(char::is_control) {
        return Err("Your note cannot contain control characters or line breaks.".to_owned());
    }
    Ok(())
}

/// Validates a non-empty room username against LNS label rules:
/// 1..=32 bytes of `a-z`, `0-9`, `-`; not starting or ending with `-`; never containing `--`.
pub fn validate_username_label(name: &str) -> Result<(), String> {
    let bytes = name.as_bytes();
    if bytes.is_empty() {
        return Err("Username must be 1 to 32 characters.".to_owned());
    }
    if bytes.len() > MAX_USERNAME_BYTES {
        return Err("Username must be 1 to 32 characters.".to_owned());
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
    {
        return Err("Use only lowercase letters (a-z), numbers (0-9), and hyphens (-).".to_owned());
    }
    if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
        return Err("Username cannot start or end with a hyphen.".to_owned());
    }
    if bytes.windows(2).any(|w| w == b"--") {
        return Err("Username cannot contain two hyphens in a row (--).".to_owned());
    }
    Ok(())
}

/// Validates an optional room username (`""` = none, otherwise LNS label rules).
pub fn validate_room_username(username: &str) -> Result<(), String> {
    if username.is_empty() {
        return Ok(());
    }
    validate_username_label(username)
}

/// Derives `username_marker_pda(room_program, username)` as base58.
pub fn username_marker_pda_b58(room_program: &str, username: &str) -> Result<String, String> {
    let prog = lns::parse_public_account(room_program)?;
    let mut h = Sha256::new();
    h.update(DOMAIN_ROOM_USERNAME);
    h.update(username.as_bytes());
    let digest = h.finalize();
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&digest);
    let pda = lns::pda(&prog, &seed);
    Ok(lns::account_text(&pda))
}

/// Reads the room `UsernameMarker { version: u8, number: u64, actor: [u8; 32] }` via `getAccountView`.
/// Returns `Ok(Some((number, actor_b58)))` when taken, `Ok(None)` when free, or `Err` on RPC error.
pub fn read_username_marker(
    rpc_url: &str,
    room_program: &str,
    username: &str,
) -> Result<Option<(u64, String)>, String> {
    let rp = room_program.trim();
    if rp.is_empty() || rpc_url.trim().is_empty() {
        return Ok(None);
    }
    let marker_pda = username_marker_pda_b58(rp, username)?;
    let params = json!([{
        "account_id": marker_pda,
        "program_account_id": rp
    }]);
    let res = rpc::raw_rpc_call(rpc_url.trim(), "getAccountView", params)?;
    if res.is_null() {
        return Ok(None);
    }
    let data = &res["data"];
    let arr = data["actor_states"][rp]
        .as_array()
        .or_else(|| data["shards"][rp].as_array());
    let Some(values) = arr else {
        return Ok(None);
    };
    if values.is_empty() {
        return Ok(None);
    }
    let bytes: Vec<u8> = values
        .iter()
        .map(|v| {
            v.as_u64()
                .and_then(|b| u8::try_from(b).ok())
                .ok_or_else(|| "malformed account state from sequencer".to_owned())
        })
        .collect::<Result<Vec<u8>, String>>()?;
    if bytes.len() != 41 || bytes[0] != 1 {
        return Err("malformed username marker on chain".to_owned());
    }
    let number = u64::from_le_bytes(bytes[1..9].try_into().expect("8 bytes"));
    let actor: [u8; 32] = bytes[9..41].try_into().expect("32 bytes");
    Ok(Some((number, lns::account_text(&actor))))
}

/// Decodes a Borsh `RoomMessage::Act { slot: [u8; 32], message: String, username: String }` from hex.
/// Wire layout (from `programs/room/core/src/lib.rs` & `vectors/pioneers-vectors.json`):
/// tag `0x00` | slot (32 bytes) | u32 LE msg len | msg UTF-8 | u32 LE user len | user UTF-8.
pub fn decode_room_act_hex(hex_str: &str) -> Result<(String, String, String), String> {
    let clean = hex_str
        .trim()
        .strip_prefix("0x")
        .or_else(|| hex_str.trim().strip_prefix("0X"))
        .unwrap_or(hex_str.trim());
    let bytes = hex::decode(clean).map_err(|_| "instruction_hex is not valid hex".to_owned())?;
    if bytes.len() < 1 + 32 + 4 + 4 || bytes[0] != 0 {
        return Err("instruction_hex is not a Room::Act message".to_owned());
    }
    let slot_hex = hex::encode(&bytes[1..33]);
    let msg_len = u32::from_le_bytes([bytes[33], bytes[34], bytes[35], bytes[36]]) as usize;
    let user_off = 37usize
        .checked_add(msg_len)
        .ok_or_else(|| "Room::Act message length overflow".to_owned())?;
    if user_off + 4 > bytes.len() {
        return Err("Room::Act message length mismatch".to_owned());
    }
    let message = String::from_utf8(bytes[37..user_off].to_vec())
        .map_err(|_| "Room::Act message is not valid UTF-8".to_owned())?;
    validate_room_message(&message)?;
    let user_len = u32::from_le_bytes([
        bytes[user_off],
        bytes[user_off + 1],
        bytes[user_off + 2],
        bytes[user_off + 3],
    ]) as usize;
    let end = user_off
        .checked_add(4)
        .and_then(|v| v.checked_add(user_len))
        .ok_or_else(|| "Room::Act username length overflow".to_owned())?;
    if bytes.len() != end {
        return Err("Room::Act username length mismatch".to_owned());
    }
    let username = String::from_utf8(bytes[user_off + 4..end].to_vec())
        .map_err(|_| "Room::Act username is not valid UTF-8".to_owned())?;
    validate_room_username(&username)?;
    Ok((slot_hex, message, username))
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
