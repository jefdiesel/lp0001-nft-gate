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
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};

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
/// What the app says while an earlier helper run still has the wallet (0.7.1). Since 0.9.1 a
/// run that only reads is ended first ([`end_left_reads`]), so what is left may be sending.
pub const HELPER_BUSY_WORDS: &str =
    "An earlier step of this wallet is still finishing, and it may be sending something, so it isn't stopped. Nothing new was sent. Most steps end within 5 minutes, a private proof within 15. Then try again.";
/// What a step says when Logos Pioneers stopped it for taking too long (0.7.2).
pub const STEP_STOPPED_WORDS: &str =
    "The network didn't answer in time, so Logos Pioneers stopped this step.";
/// What a step says when it was stopped from outside before it finished.
pub const STEP_ENDED_WORDS: &str = "This step was stopped before it finished.";
/// The line the helper writes (stderr) just before it sends a transaction (helper 0.3.1, 0.7.2):
/// a step stopped without it never sent anything.
pub const SENDING_MARK: &str = "SENDING_TX ";
/// The line a helper that writes [`SENDING_MARK`] before every send writes when it starts
/// (0.7.2). Without it (an older helper), a stopped run may have sent something.
pub const SENDS_MARKED_LINE: &str = "SENDS_MARKED 1";
/// Before the hash of a send the sequencer answered with an error: it was not taken.
const SEND_REFUSED_MARK: &str = "SEND_REFUSED ";
/// The line (stderr) a proof's helper run writes just before it sends the proof (helper 0.4.0,
/// core 0.7.0), with its slot, slot account, window and binding as JSON: the app can say "sent,
/// waiting for a block" and read the pass from chain before the helper has finished.
pub const SENDING_PROOF_MARK: &str = "SENDING_PROOF ";
/// The helper's own wait for one sent transaction to show in a block, in milliseconds.
pub const WAIT_MS_ENV: &str = "GATE_CLI_WAIT_MS";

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

/// Wallets with an NFT claim under way (0.10.3), by how many.
fn claims_under_way() -> std::sync::MutexGuard<'static, HashMap<PathBuf, usize>> {
    static CLAIMS: OnceLock<Mutex<HashMap<PathBuf, usize>>> = OnceLock::new();
    CLAIMS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// While held, the background status refresh of this wallet stops and none starts: it reads every
/// block since the last one (17 minutes, 2026-12-30), and a claim needs none of them. What it
/// read is kept: the wallet's file is replaced whole every 100 blocks or so.
pub struct ClaimFirst(PathBuf);

impl ClaimFirst {
    pub fn new(data_dir: &Path) -> Self {
        let dir = wallet_dir(data_dir);
        *claims_under_way().entry(dir.clone()).or_default() += 1;
        Self(dir)
    }
}

impl Drop for ClaimFirst {
    fn drop(&mut self) {
        let mut claims = claims_under_way();
        if let Some(n) = claims.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                claims.remove(&self.0);
            }
        }
    }
}

/// Whether an NFT claim wants this wallet now.
pub fn claim_first(data_dir: &Path) -> bool {
    claims_under_way().contains_key(&wallet_dir(data_dir))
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

/// [`run_wallet_tx`], also saying whether the helper announced a send (0.8.3): a failure after
/// one leaves a transaction that may still land.
fn run_wallet_tx_told(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &[String],
) -> (Result<Value, CliError>, bool) {
    if let Err(e) = ensure_helper_up_to_date(data_dir, helper_override) {
        return (Err(e), false);
    }
    let lock = wallet_lock(data_dir);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let opts = RunOpts::default();
    let out = match spawn_helper(data_dir, cfg, helper_override, args, &opts, None) {
        Ok((ran, password)) => {
            let sent = ran.stderr.contains(SENDING_MARK);
            (read_helper_answer(&ran, &password), sent)
        }
        Err(e) => (Err(e), false),
    };
    sync::mark_changed(data_dir);
    out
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
    let opts = RunOpts::default();
    let (ran, password) = spawn_helper(data_dir, cfg, helper_override, args, &opts, None)?;
    *stdout = ran.stdout.clone();
    read_helper_answer(&ran, &password)
}

/// How a helper run is started: a time limit (None: as long as it takes, as for proofs) and
/// extra environment.
#[derive(Debug, Clone, Default)]
struct RunOpts {
    limit: Option<Duration>,
    env: Vec<(&'static str, String)>,
    /// Stopped as soon as an NFT claim wants the wallet: only for a run that sends nothing.
    gives_way: bool,
}

/// What a helper run printed and how it ended.
#[derive(Debug, Clone, Default)]
struct Ran {
    stdout: String,
    stderr: String,
    code: Option<i32>,
    success: bool,
    /// Stopped by Logos Pioneers, at `RunOpts::limit` or to give way.
    stopped: bool,
}

/// Told each transaction's hash just before it goes out ([`SENDING_MARK`]).
type OnSend<'a> = &'a (dyn Fn(&str) + Sync);
/// Told each line the helper writes on stderr, as it is written.
type OnLine<'a> = &'a (dyn Fn(&str) + Sync);

/// How long a run waits for a left read to end once it was told to.
const LEFT_READ_WAIT: Duration = Duration::from_secs(5);

/// The process ids, in `ps -o pid=,args=` lines, of helper runs that only read the status of the
/// wallet in `wdir` (`app status`, which has no code that sends). Every other command, another
/// wallet's run and anything that isn't a helper named `helper` is left out.
fn left_reads(ps: &str, helper: &str, wdir: &str) -> Vec<u32> {
    let read = format!(" app status --wallet-dir {wdir}");
    ps.lines()
        .filter_map(|line| {
            let (pid, args) = line.trim_start().split_once(' ')?;
            let (program, rest) = args.split_once(" --network ")?;
            let (named, after) = rest.split_once(read.as_str())?;
            // `named` is the network and the sequencer, nothing else.
            let plain = named.split_whitespace().count() == 3 && named.contains(" --sequencer ");
            let whole = after.is_empty() || after.starts_with(" --");
            let ours = program.rsplit('/').next() == Some(helper);
            (plain && whole && ours).then(|| pid.parse().ok()).flatten()
        })
        .collect()
}

/// Ends status reads of this wallet that an earlier run of the app left behind (0.9.1). After an
/// update the old module's read can go on for half an hour and holds the wallet all that time.
/// The caller holds [`wallet_lock`], so such a read is never one of this module's own. Ending it
/// loses nothing: it sends nothing, and the wallet's file is replaced whole. A run that sends,
/// or may be sending, is never ended: the helper then waits for it, and says it is busy.
fn end_left_reads(helper: &Path, wdir: &Path) {
    // Free (or never used): nothing was left, and no process list is read.
    let lock = wdir.join(".pioneers-helper.lock");
    match std::fs::File::open(&lock).map(|f| f.try_lock()) {
        Ok(Err(std::fs::TryLockError::WouldBlock)) => {}
        _ => return,
    }
    let Some(name) = helper.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let dir = wdir.display().to_string();
    let left = || {
        let out = Command::new("ps")
            .args(["-axww", "-o", "pid=,args="])
            .stdin(Stdio::null())
            .output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).to_string());
        left_reads(&text.unwrap_or_default(), name, &dir)
    };
    let found = left();
    for pid in &found {
        let _ = Command::new("kill")
            .arg(pid.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let until = Instant::now() + LEFT_READ_WAIT;
    while !found.is_empty() && Instant::now() < until && !left().is_empty() {
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn spawn_helper(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &[String],
    opts: &RunOpts,
    on_line: Option<OnLine<'_>>,
) -> Result<(Ran, String), CliError> {
    let helper = find_helper(data_dir, helper_override).ok_or_else(|| {
        CliError::Failed(
            "The Logos Pioneers tools aren't in place yet. Press Install proving tools.".to_owned(),
        )
    })?;
    let wdir = wallet_dir(data_dir);
    ensure_private_dir(&wdir).map_err(CliError::Failed)?;
    let password = load_or_create_password(data_dir).map_err(CliError::Failed)?;
    end_left_reads(&helper, &wdir);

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
    for (k, v) in &opts.env {
        cmd.env(k, v);
    }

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

    let start_failed = |e: std::io::Error| {
        CliError::Failed(format!("Logos Pioneers could not start its tools ({e})."))
    };
    if let Some(on_line) = on_line {
        let ran = run_watching_lines(cmd, on_line).map_err(start_failed)?;
        return Ok((ran, password));
    }
    if opts.gives_way {
        let ran = run_until(cmd, || claim_first(data_dir)).map_err(start_failed)?;
        return Ok((ran, password));
    }
    let Some(limit) = opts.limit else {
        let out = cmd.output().map_err(start_failed)?;
        let ran = Ran {
            stdout: String::from_utf8_lossy(&out.stdout).to_string(),
            stderr: String::from_utf8_lossy(&out.stderr).to_string(),
            code: out.status.code(),
            success: out.status.success(),
            stopped: false,
        };
        return Ok((ran, password));
    };
    Ok((
        run_within_limit(cmd, limit).map_err(start_failed)?,
        password,
    ))
}

/// Runs `cmd` to its end, passing each line it writes on stderr to `on_line` as it is written.
fn run_watching_lines(mut cmd: Command, on_line: OnLine<'_>) -> std::io::Result<Ran> {
    use std::io::{BufRead, BufReader, Read};
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let mut out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    let (stdout, stderr) = std::thread::scope(|s| {
        let errs = s.spawn(move || {
            let mut text = String::new();
            let Some(pipe) = err_pipe else { return text };
            let mut lines = BufReader::new(pipe);
            let mut raw = Vec::new();
            while matches!(lines.read_until(b'\n', &mut raw), Ok(n) if n > 0) {
                let line = String::from_utf8_lossy(&raw).to_string();
                on_line(line.trim());
                text.push_str(&line);
                raw.clear();
            }
            text
        });
        let mut out = Vec::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.read_to_end(&mut out);
        }
        (
            String::from_utf8_lossy(&out).to_string(),
            errs.join().unwrap_or_default(),
        )
    });
    let status = child.wait()?;
    Ok(Ran {
        stdout,
        stderr,
        code: status.code(),
        success: status.success(),
        stopped: false,
    })
}

/// Reads one pipe on its own thread, passing on each piece as it comes.
fn drain(pipe: Option<impl std::io::Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    if let Some(mut p) = pipe {
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match p.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
    }
    rx
}

/// What a pipe passed on, until it closed or `until`.
fn collect(rx: &mpsc::Receiver<Vec<u8>>, until: Instant) -> String {
    let mut out = Vec::new();
    loop {
        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(piece) => out.extend_from_slice(&piece),
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Runs `cmd` and stops it once it has run `limit` (0.7.2). Its output is read on threads, so a
/// full pipe never blocks it; a pipe still held open after it ended is not waited for long.
fn run_within_limit(cmd: Command, limit: Duration) -> std::io::Result<Ran> {
    let deadline = Instant::now() + limit;
    run_until(cmd, || Instant::now() >= deadline)
}

/// Runs `cmd` and stops it once `stop` says so (see [`run_within_limit`]).
fn run_until(mut cmd: Command, stop: impl Fn() -> bool) -> std::io::Result<Ran> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let out_rx = drain(child.stdout.take());
    let err_rx = drain(child.stderr.take());
    let mut stopped = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if stop() => {
                stopped = true;
                let _ = child.kill();
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => {
                let _ = child.kill();
                break child.wait().ok();
            }
        }
    };
    // A pipe something else still holds open (a child it left behind) is not waited for long.
    let until = Instant::now() + Duration::from_secs(2);
    Ok(Ran {
        stdout: collect(&out_rx, until),
        stderr: collect(&err_rx, until),
        code: status.and_then(|s| s.code()),
        success: !stopped && status.is_some_and(|s| s.success()),
        stopped,
    })
}

/// Turns a finished helper run into its JSON answer or a plain failure.
fn read_helper_answer(ran: &Ran, password: &str) -> Result<Value, CliError> {
    let stdout = &ran.stdout;
    let stderr = &ran.stderr;
    let code = ran.code;
    if ran.stopped {
        return Err(CliError::Failed(STEP_STOPPED_WORDS.to_owned()));
    }

    if code == Some(EXIT_NOT_SEEN_YET) || stdout.contains("NOT_SEEN_YET ") {
        let hash = extract_not_seen_hash(stdout)
            .or_else(|| extract_not_seen_hash(stderr))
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

    if !ran.success && (code == Some(EXIT_WALLET_BUSY) || stderr.contains(WALLET_BUSY_MARK)) {
        return Err(CliError::Failed(HELPER_BUSY_WORDS.to_owned()));
    }

    if !ran.success {
        // Killed from outside (no exit code): its last line may be anything it was printing.
        if code.is_none() {
            return Err(CliError::Failed(STEP_ENDED_WORDS.to_owned()));
        }
        let raw_err = last_nonempty_line_but_marks(stderr)
            .unwrap_or_else(|| "This step stopped with an error.".to_owned());
        let cleaned = sanitize_error(&raw_err, password);
        return Err(CliError::Failed(cleaned));
    }

    let line = last_nonempty_line(stdout).ok_or_else(|| {
        CliError::Failed("The last step gave no answer Logos Pioneers can read.".to_owned())
    })?;
    serde_json::from_str::<Value>(&line)
        .map_err(|_| CliError::Failed("The last step's answer couldn't be read.".to_owned()))
}

/// How a paid step with a time limit ended (0.7.2): its answer, whether Logos Pioneers stopped
/// it, whether it had started sending a transaction ([`SENDING_MARK`]), and whether the helper
/// marks its sends at all ([`SENDS_MARKED_LINE`]; when not, `sent: false` proves nothing).
#[derive(Debug, Clone)]
pub struct StepOutcome {
    pub result: Result<Value, CliError>,
    pub stopped: bool,
    pub sent: bool,
    pub marks_sends: bool,
}

impl StepOutcome {
    /// Whether a transaction may have gone out: a send was announced, or the helper doesn't
    /// announce them.
    pub fn may_have_sent(&self) -> bool {
        self.sent || !self.marks_sends
    }
}

/// This wallet's lock, waited for until `deadline` at most (None: another run still has it).
fn lock_until(lock: &Mutex<()>, deadline: Instant) -> Option<std::sync::MutexGuard<'_, ()>> {
    loop {
        match lock.try_lock() {
            Ok(held) => return Some(held),
            Err(TryLockError::Poisoned(p)) => return Some(p.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() >= deadline => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// What is left until `deadline`, never zero (a helper run is then stopped at once).
fn left_until(deadline: Instant) -> Duration {
    deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(1))
}

/// Runs a helper command that sends transactions, stopped at `limit` (the wait for the wallet
/// included, 0.7.2), with the helper's own inclusion wait set to `tx_wait` (so a slow block is
/// reported with its hash first).
fn run_wallet_step(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &[String],
    limit: Duration,
    tx_wait: Duration,
) -> StepOutcome {
    if let Err(e) = ensure_helper_up_to_date(data_dir, helper_override) {
        return StepOutcome {
            result: Err(e),
            stopped: false,
            sent: false,
            marks_sends: true,
        };
    }
    let deadline = Instant::now() + limit;
    let lock = wallet_lock(data_dir);
    // Another run (a status read on a silent network, say) still has the wallet at the limit:
    // nothing was started, so nothing was sent.
    let Some(_held) = lock_until(&lock, deadline) else {
        return StepOutcome {
            result: Err(CliError::Failed(HELPER_BUSY_WORDS.to_owned())),
            stopped: false,
            sent: false,
            marks_sends: true,
        };
    };
    let opts = RunOpts {
        limit: Some(left_until(deadline)),
        env: vec![(WAIT_MS_ENV, tx_wait.as_millis().to_string())],
        gives_way: false,
    };
    let out = match spawn_helper(data_dir, cfg, helper_override, args, &opts, None) {
        Ok((ran, password)) => StepOutcome {
            result: read_helper_answer(&ran, &password),
            stopped: ran.stopped,
            sent: ran.stderr.contains(SENDING_MARK),
            marks_sends: ran.stderr.lines().any(|l| l.trim() == SENDS_MARKED_LINE),
        },
        // It never started: nothing was sent.
        Err(e) => StepOutcome {
            result: Err(e),
            stopped: false,
            sent: false,
            marks_sends: true,
        },
    };
    sync::mark_changed(data_dir);
    out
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
    read_status(data_dir, cfg, helper_override, false)
}

/// [`read_wallet_status`] for the background refresh: it gives way to an NFT claim
/// ([`ClaimFirst`]) and then fails with [`HELPER_BUSY_WORDS`]. It sends nothing.
pub fn refresh_wallet_status(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
) -> Result<Value, String> {
    read_status(data_dir, cfg, helper_override, true)
}

fn read_status(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    gives_way: bool,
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
    let opts = RunOpts {
        gives_way,
        ..RunOpts::default()
    };
    let answer = spawn_helper(data_dir, cfg, helper_override, &args, &opts, None).and_then(
        |(ran, password)| {
            if ran.stopped {
                return Err(CliError::Failed(HELPER_BUSY_WORDS.to_owned()));
            }
            read_helper_answer(&ran, &password)
        },
    );
    let val = answer.map_err(|e| e.message().to_owned())?;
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

/// What an app asked to be proven off chain (0.7.0), each value exactly as it sent it.
#[derive(Debug, Clone)]
pub struct OffchainAsk {
    /// The app's module name: the proof is bound to it.
    pub app: String,
    pub purpose: String,
    /// 64 lower-case hex characters.
    pub nonce: String,
    pub collection: String,
    pub ttl_ms: u64,
}

/// An app's off-chain proof through the helper (`app prove --offchain`, helper 0.4.0), also
/// returning the slot, window and binding of a proof that was sent but not seen in a block yet.
/// The app's values go as single `--name=value` arguments and the purpose as the hex of its
/// UTF-8 bytes, so nothing can trim it or read it as another option.
///
/// `on_sent(hash, proof)` is told as the proof goes out, while the helper still waits for its
/// block (core 0.7.0): `proof` is the helper's [`SENDING_PROOF_MARK`] line. A send without that
/// line before it (an older helper) is not told.
pub fn prove_offchain_sent(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    ask: &OffchainAsk,
    on_sent: &(dyn Fn(&str, &Value) + Sync),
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
        ask.collection.trim().to_owned(),
        "--zone-id".to_owned(),
        cfg.zone_id.trim().to_owned(),
        "--ttl-ms".to_owned(),
        ask.ttl_ms.to_string(),
        "--offchain".to_owned(),
        format!("--caller-identity={}", ask.app),
        format!("--purpose-hex={}", hex::encode(ask.purpose.as_bytes())),
        format!("--app-nonce={}", ask.nonce),
    ];
    let proof: Mutex<Option<Value>> = Mutex::new(None);
    let watch = |line: &str| {
        if let Some(json) = line.strip_prefix(SENDING_PROOF_MARK) {
            let v = serde_json::from_str::<Value>(json.trim())
                .ok()
                .filter(Value::is_object);
            *proof.lock().unwrap_or_else(|e| e.into_inner()) = v;
        } else if let Some(hash) = line.strip_prefix(SENDING_MARK) {
            let p = proof.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(p) = p {
                on_sent(hash.trim(), &p);
            }
        }
    };
    if let Err(e) = ensure_helper_up_to_date(data_dir, helper_override) {
        return (Err(e), None);
    }
    let lock = wallet_lock(data_dir);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let opts = RunOpts::default();
    let res = spawn_helper(data_dir, cfg, helper_override, &args, &opts, Some(&watch));
    sync::mark_changed(data_dir);
    let (ran, password) = match res {
        Ok(v) => v,
        Err(e) => return (Err(e), None),
    };
    let sent = ran
        .stdout
        .lines()
        .find_map(|line| line.trim().strip_prefix("SENT_PROOF "))
        .and_then(|json| serde_json::from_str(json).ok());
    (read_helper_answer(&ran, &password), sent)
}

#[allow(clippy::too_many_arguments)]
pub fn enter_room(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    room_program: &str,
    slot_hex: &str,
    message: &str,
    username: &str,
    on_send: OnSend<'_>,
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
    ensure_helper_up_to_date(data_dir, helper_override)?;
    let lock = wallet_lock(data_dir);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let opts = RunOpts::default();
    let watch = |line: &str| {
        if let Some(hash) = line.strip_prefix(SENDING_MARK) {
            on_send(hash.trim());
        }
    };
    let res = spawn_helper(data_dir, cfg, helper_override, &args, &opts, Some(&watch)).and_then(
        |(ran, password)| read_helper_answer(&ran, &password).map_err(|e| lost_after_send(&ran, e)),
    );
    sync::mark_changed(data_dir);
    res
}

/// What a person reads when the network refused the room entry before taking it.
fn refused_words(raw: &str) -> String {
    let again = "Trying again makes and pays for a new proof.";
    if raw.to_ascii_lowercase().contains("mempool is full") {
        return format!(
            "The network is too busy and didn't take your room entry, so it wasn't posted. Wait a few minutes, then try again. {again}"
        );
    }
    format!(
        "The network didn't take your room entry, so it wasn't posted. {again} (Reason given: {})",
        raw.trim()
    )
}

/// A one-send helper's failure, once it had announced that send: only the sequencer's own refusal
/// or a revert is a failure. After anything else (stopped, connection lost, no answer) the
/// transaction may still land, so it is "sent" and must not be paid for again.
fn lost_after_send(ran: &Ran, err: CliError) -> CliError {
    let CliError::Failed(words) = &err else {
        return err;
    };
    let after = |mark: &str| {
        ran.stderr
            .lines()
            .rev()
            .find_map(|l| l.trim().strip_prefix(mark))
            .map(|h| h.trim().to_owned())
    };
    let Some(hash) = after(SENDING_MARK).filter(|h| !h.is_empty()) else {
        return err;
    };
    if words.contains("but REVERTED") {
        return err;
    }
    if after(SEND_REFUSED_MARK).as_ref() == Some(&hash) {
        return CliError::Failed(refused_words(words));
    }
    CliError::NotSeenYet {
        message: format!("Sent ({hash}), but no answer came back. It may still land."),
        hash,
    }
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
/// 0.3.1, Finisher NFTs). `progress_file` lets a retry send only what is missing. Stopped at
/// `limit` (0.7.2).
/// Logos Pioneers 0.8.2 (helper 0.3.3): the sends declare pinned fees and are not simulated
/// with RISC Zero's r0vm (`--no-simulate`), so a game claim needs no proving tools. With
/// `then_open_holding` the helper also checks, before the first piece, that the account holds
/// the reserve of the holding that is opened next.
#[allow(clippy::too_many_arguments)]
pub fn chunk_upload_replay(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    file: &Path,
    progress_file: &Path,
    then_open_holding: bool,
    limit: Duration,
    tx_wait: Duration,
) -> StepOutcome {
    let wdir = wallet_dir(data_dir);
    let mut args = vec![
        "app".to_owned(),
        "chunk-upload".to_owned(),
        "--wallet-dir".to_owned(),
        wdir.display().to_string(),
        "--file".to_owned(),
        file.display().to_string(),
        "--replay".to_owned(),
        "--no-simulate".to_owned(),
    ];
    if then_open_holding {
        args.push("--then-open-holding".to_owned());
    }
    if let Some(prog) = cfg.chunk_programs.first().filter(|s| !s.trim().is_empty()) {
        args.push("--chunk-program".to_owned());
        args.push(prog.trim().to_owned());
    }
    args.push("--progress-file".to_owned());
    args.push(progress_file.display().to_string());
    run_wallet_step(data_dir, cfg, helper_override, &args, limit, tx_wait)
}

/// Opens `holding` (a public account of this wallet) as an empty NFT holding of `definition`,
/// paid by the room account (helper 0.3.1). An open holding is left as it is (`opened: false`).
/// Stopped at `limit` (0.7.2). Pinned fees, not simulated (`--no-simulate`, helper 0.3.3).
#[allow(clippy::too_many_arguments)]
pub fn holding_open(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    definition: &str,
    holding: &str,
    limit: Duration,
    tx_wait: Duration,
) -> StepOutcome {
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
        "--no-simulate".to_owned(),
    ];
    run_wallet_step(data_dir, cfg, helper_override, &args, limit, tx_wait)
}

/// Claims the copy of `m` (its collection, prompt and saved holding) with helper 0.5.0.
pub fn prompt_claim(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    m: &crate::mints::PromptMint,
    limit: Duration,
    tx_wait: Duration,
) -> StepOutcome {
    let args = vec![
        "app".to_owned(),
        "prompt-claim".to_owned(),
        "--wallet-dir".to_owned(),
        wallet_dir(data_dir).display().to_string(),
        "--mint-program".to_owned(),
        m.mint_program.clone(),
        "--nft-program".to_owned(),
        cfg.nft_program.trim().to_owned(),
        "--mint-config".to_owned(),
        m.config.clone(),
        "--holding".to_owned(),
        m.holding.clone(),
        // One argument: a prompt may start with '-', which would read as another option.
        format!("--prompt={}", m.prompt),
    ];
    run_wallet_step(data_dir, cfg, helper_override, &args, limit, tx_wait)
}

/// Claims a copy of the random collection of `m` into its saved holding with helper 0.7.0.
pub fn draw_claim(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    m: &crate::drawn::DrawnMint,
    limit: Duration,
    tx_wait: Duration,
) -> StepOutcome {
    let args = [
        "app",
        "draw-claim",
        "--wallet-dir",
        &wallet_dir(data_dir).display().to_string(),
        "--mint-program",
        &m.mint_program,
        "--nft-program",
        cfg.nft_program.trim(),
        "--mint-config",
        &m.config,
        "--holding",
        &m.holding,
    ]
    .map(str::to_owned);
    run_wallet_step(data_dir, cfg, helper_override, &args, limit, tx_wait)
}

/// Sends the NFT of `s` from its account to `s.to` with helper 0.6.0.
pub fn nft_send(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    s: &crate::sends::NftSend,
    limit: Duration,
    tx_wait: Duration,
) -> StepOutcome {
    let args = [
        "app",
        "nft-send",
        "--wallet-dir",
        &wallet_dir(data_dir).display().to_string(),
        "--nft-program",
        cfg.nft_program.trim(),
        "--definition",
        &s.copy.definition,
        "--from",
        &s.copy.holding,
        "--to",
        &s.to,
    ]
    .map(str::to_owned);
    run_wallet_step(data_dir, cfg, helper_override, &args, limit, tx_wait)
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
) -> (Result<Value, CliError>, bool) {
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
    run_wallet_tx_told(data_dir, cfg, helper_override, &args)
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
    let args = new_account_args(data_dir, cfg, for_mint);
    let val = run_helper_json(data_dir, cfg, helper_override, &args)?;
    new_account_from(&val)
}

/// The helper's arguments for a new public account (one list for both callers).
fn new_account_args(data_dir: &Path, cfg: &NetworkConfig, for_mint: Option<&str>) -> Vec<String> {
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
    args
}

/// The new account in the helper's answer.
fn new_account_from(val: &Value) -> Result<String, CliError> {
    val["account"]
        .as_str()
        .map(|a| a.trim().trim_start_matches("Public/").to_owned())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| CliError::Failed("The helper did not return a new account.".to_owned()))
}

/// [`new_public_account`] within `limit` in all, the wait for the wallet included (a Finisher
/// holding, 0.7.2): the helper is stopped then. It sends nothing.
pub fn new_public_account_within(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    limit: Duration,
) -> Result<String, CliError> {
    ensure_helper_up_to_date(data_dir, helper_override)?;
    let deadline = Instant::now() + limit;
    let args = new_account_args(data_dir, cfg, None);
    let lock = wallet_lock(data_dir);
    let Some(_held) = lock_until(&lock, deadline) else {
        return Err(CliError::Failed(HELPER_BUSY_WORDS.to_owned()));
    };
    let opts = RunOpts {
        limit: Some(left_until(deadline)),
        env: Vec::new(),
        gives_way: false,
    };
    let (ran, password) = spawn_helper(data_dir, cfg, helper_override, &args, &opts, None)?;
    new_account_from(&read_helper_answer(&ran, &password)?)
}

/// (its answer, whether a send was announced.) Claims one copy of `mint_config` under `mint_program`. `record_copy` is set for a mint v2
/// collection (the claim also writes the copy's number on chain; needs helper 0.3.0).
pub fn collection_claim(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    mint_program: &str,
    record_copy: bool,
    mint_config: &str,
    holding: Option<&str>,
) -> (Result<Value, CliError>, bool) {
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
    run_wallet_tx_told(data_dir, cfg, helper_override, &args)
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

/// [`last_nonempty_line`], leaving out the helper's [`SENDING_MARK`] and [`SENDS_MARKED_LINE`]
/// lines.
fn last_nonempty_line_but_marks(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .map(str::trim)
        .find(|l| {
            !l.is_empty()
                && !l.starts_with(SENDING_MARK.trim_end())
                && !l.starts_with(SEND_REFUSED_MARK.trim_end())
                && !l.starts_with(SENDING_PROOF_MARK.trim_end())
                && *l != SENDS_MARKED_LINE
        })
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

#[cfg(all(test, unix))]
mod step_limit_tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(script).stdin(Stdio::null());
        c
    }

    #[test]
    fn a_step_past_its_limit_is_stopped_with_what_it_printed() {
        let t0 = Instant::now();
        let ran = run_within_limit(
            sh("echo 'SENDING_TX abc' >&2; echo partial; exec sleep 30"),
            Duration::from_millis(300),
        )
        .unwrap();
        assert!(ran.stopped && !ran.success, "{ran:?}");
        assert!(ran.stderr.contains(SENDING_MARK), "{ran:?}");
        assert!(ran.stdout.contains("partial"), "{ran:?}");
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
        let err = read_helper_answer(&ran, "pw").unwrap_err();
        assert_eq!(err.message(), STEP_STOPPED_WORDS);
    }

    /// 2026-12-30: a claim waited 17 minutes for the background refresh to read a day of blocks.
    #[cfg(unix)]
    #[test]
    fn the_background_refresh_gives_way_to_a_claim() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pio-gives-way-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let helper = dir.join("slow-helper");
        std::fs::write(
            &helper,
            "#!/bin/sh\ntouch \"$LEE_WALLET_HOME_DIR/started\"\nexec sleep 60\n",
        )
        .unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cfg = NetworkConfig::default();
        let (d, c, h) = (dir.clone(), cfg.clone(), helper.clone());
        let run = std::thread::spawn(move || refresh_wallet_status(&d, &c, Some(&h)));
        let t0 = Instant::now();
        while !wallet_dir(&dir).join("started").exists() {
            assert!(
                t0.elapsed() < Duration::from_secs(10),
                "the refresh never started"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(wallet_busy(&dir));
        let t0 = Instant::now();
        let first = ClaimFirst::new(&dir);
        let second = ClaimFirst::new(&dir);
        assert_eq!(run.join().unwrap().unwrap_err(), HELPER_BUSY_WORDS);
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
        assert!(!wallet_busy(&dir));
        drop(first);
        assert!(claim_first(&dir));
        assert!(
            !sync::start_refresh(&dir, &cfg, Some(&helper)),
            "no refresh starts during a claim"
        );
        drop(second);
        assert!(!claim_first(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_quick_step_keeps_its_answer_and_a_held_pipe_does_not_hang() {
        let ran = run_within_limit(sh("echo '{\"ok\":true}'"), Duration::from_secs(5)).unwrap();
        assert!(ran.success && !ran.stopped, "{ran:?}");
        assert_eq!(read_helper_answer(&ran, "pw").unwrap()["ok"], true);
        // A child left running with the pipes open: the step still ends.
        let t0 = Instant::now();
        let ran = run_within_limit(
            sh("sleep 4 & echo '{\"ok\":1}'; exit 0"),
            Duration::from_secs(10),
        )
        .unwrap();
        assert!(!ran.stopped && ran.success, "{ran:?}");
        assert!(ran.stdout.contains("{\"ok\":1}"), "{ran:?}");
        assert!(
            t0.elapsed() < Duration::from_millis(3500),
            "{:?}",
            t0.elapsed()
        );
    }

    #[test]
    fn failures_read_as_plain_words() {
        let killed = Ran {
            code: None,
            ..Default::default()
        };
        assert_eq!(
            read_helper_answer(&killed, "pw").unwrap_err().message(),
            STEP_ENDED_WORDS
        );
        let silent = Ran {
            code: Some(1),
            stderr: "SENDS_MARKED 1\nSENDING_TX abc\n".to_owned(),
            ..Default::default()
        };
        let w = read_helper_answer(&silent, "pw").unwrap_err();
        assert!(
            !w.message().contains("SENDING_TX") && !w.message().contains("status"),
            "{w:?}"
        );
        let empty = Ran {
            code: Some(0),
            success: true,
            ..Default::default()
        };
        assert!(!read_helper_answer(&empty, "pw")
            .unwrap_err()
            .message()
            .contains("helper"));
    }

    #[cfg(unix)]
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A stand-in helper that takes the wallet's lock as the real one does. With `hold` in the
    /// wallet folder it keeps it; a second run that finds it held says so and exits with 4.
    #[cfg(unix)]
    fn locking_helper(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let helper = dir.join("pioneers");
        std::fs::write(
            &helper,
            r#"#!/usr/bin/perl
if (($ARGV[0] // "") eq "--version") { print "pioneers-cli 99.0.0\n"; exit 0 }
my $d = $ENV{LEE_WALLET_HOME_DIR};
print STDERR "SENDS_MARKED 1\n";
open(my $f, ">>", "$d/.pioneers-helper.lock") or die;
flock($f, 6) or do { print STDERR "WALLET_BUSY: another run has it\n"; exit 4 };
if (-e "$d/hold") { open(my $h, ">", "$d/held"); close $h; sleep 60; exit 1 }
print "{\"tx\":\"aabb\",\"block\":40}\n";
"#,
        )
        .unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        helper
    }

    /// Starts `helper` as an app that was updated or closed left it, holding the wallet.
    #[cfg(unix)]
    fn left_run(dir: &Path, helper: &Path, cmd: &[&str]) -> std::process::Child {
        let wdir = wallet_dir(dir);
        std::fs::create_dir_all(&wdir).unwrap();
        std::fs::write(wdir.join("hold"), "1").unwrap();
        let child = Command::new(helper)
            .args([
                "--network",
                "lez-testnet",
                "--sequencer",
                "http://127.0.0.1:9",
                "app",
            ])
            .args(cmd)
            .arg("--wallet-dir")
            .arg(&wdir)
            .args(["--nft-program", "x"])
            .env("LEE_WALLET_HOME_DIR", &wdir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let t0 = Instant::now();
        while !wdir.join("held").exists() {
            assert!(t0.elapsed() < Duration::from_secs(10), "it never held");
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::remove_file(wdir.join("hold")).unwrap();
        child
    }

    #[cfg(unix)]
    fn step(dir: &Path, helper: &Path) -> StepOutcome {
        let args = ["app", "nft-send"].map(str::to_owned);
        let limit = Duration::from_secs(30);
        run_wallet_step(
            dir,
            &NetworkConfig::default(),
            Some(helper),
            &args,
            limit,
            limit,
        )
    }

    /// A status read the module before an update left behind no longer holds the wallet.
    #[cfg(unix)]
    #[test]
    fn a_read_left_by_an_earlier_version_is_ended_and_the_step_goes_on() {
        let dir = temp_dir("left-read");
        let helper = locking_helper(&dir);
        let mut left = left_run(&dir, &helper, &["status"]);
        let t0 = Instant::now();
        let out = step(&dir, &helper);
        assert_eq!(out.result.unwrap()["tx"], "aabb");
        assert!(t0.elapsed() < Duration::from_secs(8), "{:?}", t0.elapsed());
        assert!(!left.wait().unwrap().success());
    }

    /// A run that sends is never ended, whether or not it has sent yet; once it is gone, killed
    /// halfway included, the next step has the wallet.
    #[cfg(unix)]
    #[test]
    fn a_left_run_that_may_be_sending_is_never_ended() {
        let dir = temp_dir("left-send");
        let helper = locking_helper(&dir);
        let mut left = left_run(&dir, &helper, &["nft-send"]);
        let out = step(&dir, &helper);
        assert_eq!(out.result.unwrap_err().message(), HELPER_BUSY_WORDS);
        assert!(!out.sent && out.marks_sends);
        assert!(left.try_wait().unwrap().is_none(), "the send was ended");
        left.kill().unwrap();
        left.wait().unwrap();
        assert_eq!(step(&dir, &helper).result.unwrap()["tx"], "aabb");
    }

    #[test]
    fn only_a_status_read_of_this_wallet_counts_as_left() {
        let pre = "/u/bin/pioneers --network lez-testnet --sequencer https://s.example app";
        let w = "/u/my data/wallet";
        let ps = format!(
            "  11 {pre} status --wallet-dir {w} --nft-program x\n\
             12 /bin/sh {pre} status --wallet-dir {w}\n\
             13 {pre} nft-send --wallet-dir {w} --from a --to b\n\
             14 {pre} status --wallet-dir {w}2 --nft-program x\n\
             15 {pre} status --wallet-dir /other/wallet\n\
             16 {pre} claim --note app status --wallet-dir {w}\n\
             17 grep {w} app status --wallet-dir {w}\n\
             18 /u/bin/other --network n --sequencer s app status --wallet-dir {w}\n\
             nonsense\n"
        );
        assert_eq!(left_reads(&ps, "pioneers", w), [11, 12]);
    }
}
