// SPDX-License-Identifier: MIT OR Apache-2.0
//! The wallet's last known status (`<data_dir>/status.json`) and the one background helper run
//! that refreshes it.
//!
//! Basecamp runs this module's calls one at a time, and the helper's status run syncs the private
//! wallet over every block since the last sync (minutes after a day away). So `status`,
//! `account_balances` and `granted_nfts` answer from this cache at once and start a refresh in
//! the background; only spawned threads ever wait for the wallet.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{write_private_atomic, NetworkConfig};
use crate::jobs::now_ms;
use crate::prover::find_helper;
use crate::wallet;

/// A new refresh starts no sooner than this after the last one finished, unless a transaction
/// went out since (the app polls status every few seconds; each run unlocks the wallet).
pub const REFRESH_GAP_MS: u64 = 10_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CachedStatus {
    /// When the helper run that read `status` started, after it had the wallet (ms; 0 = never).
    #[serde(default)]
    pub synced_at_ms: u64,
    /// When a transaction from this wallet last finished (ms). A status read before is stale.
    #[serde(default)]
    pub changed_ms: u64,
    /// The helper's `app status` JSON.
    #[serde(default)]
    pub status: Value,
}

impl CachedStatus {
    /// A status was read at least once (otherwise balances and holdings are unknown, not zero).
    pub fn known(&self) -> bool {
        self.synced_at_ms > 0 && self.status.is_object()
    }

    /// Known, and read after this wallet's last transaction.
    pub fn fresh(&self) -> bool {
        self.known() && self.synced_at_ms >= self.changed_ms
    }
}

/// The background refresh of one wallet.
#[derive(Debug, Clone, Default)]
pub struct RefreshState {
    pub running: bool,
    pub started_ms: u64,
    pub finished_ms: u64,
    pub error: Option<String>,
    /// The last run found an earlier helper run still holding the wallet: not an error, but the
    /// next run waits the usual gap instead of starting at once (0.7.1).
    pub helper_busy: bool,
}

fn cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join("status.json")
}

fn file_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn refreshes() -> &'static Mutex<HashMap<PathBuf, RefreshState>> {
    static RUNS: OnceLock<Mutex<HashMap<PathBuf, RefreshState>>> = OnceLock::new();
    RUNS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn load(data_dir: &Path) -> CachedStatus {
    std::fs::read_to_string(cache_path(data_dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn update<F: FnOnce(&mut CachedStatus)>(data_dir: &Path, f: F) {
    let _held = file_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cached = load(data_dir);
    f(&mut cached);
    if let Ok(bytes) = serde_json::to_vec_pretty(&cached) {
        let _ = write_private_atomic(&cache_path(data_dir), &bytes);
    }
}

/// Keeps a status the helper read; `started_ms` is when that run had the wallet.
pub fn save_status(data_dir: &Path, started_ms: u64, status: &Value) {
    update(data_dir, |c| {
        if started_ms >= c.synced_at_ms {
            c.synced_at_ms = started_ms;
            c.status = status.clone();
        }
    });
}

/// A transaction from this wallet just finished: the cached status is stale until the next read.
pub fn mark_changed(data_dir: &Path) {
    let now = now_ms();
    update(data_dir, |c| c.changed_ms = c.changed_ms.max(now));
}

pub fn refresh_state(data_dir: &Path) -> RefreshState {
    refreshes()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(data_dir)
        .cloned()
        .unwrap_or_default()
}

/// Starts one background helper run (make the wallet if there is none, then sync and read its
/// status) unless one is running, another helper run has the wallet (a claim or proof: it reads
/// the status itself), or the last one finished moments ago. Never waits. Returns whether it
/// started one.
pub fn start_refresh(data_dir: &Path, cfg: &NetworkConfig, helper_override: Option<&Path>) -> bool {
    if find_helper(data_dir, helper_override).is_none() {
        return false;
    }
    let stale = !load(data_dir).fresh();
    {
        let mut runs = refreshes().lock().unwrap_or_else(|e| e.into_inner());
        let st = runs.entry(data_dir.to_path_buf()).or_default();
        if st.running {
            return false;
        }
        let since = now_ms().saturating_sub(st.finished_ms);
        let due = st.finished_ms == 0
            || since >= REFRESH_GAP_MS
            || (stale && st.error.is_none() && !st.helper_busy);
        if !due || wallet::wallet_busy(data_dir) || wallet::claim_first(data_dir) {
            return false;
        }
        st.running = true;
        st.started_ms = now_ms();
        st.error = None;
    }
    let dir = data_dir.to_path_buf();
    let cfg = cfg.clone();
    let helper = helper_override.map(Path::to_path_buf);
    std::thread::spawn(move || {
        let res = catch_unwind(AssertUnwindSafe(|| {
            wallet::ensure_wallet(&dir, &cfg, helper.as_deref())?;
            wallet::refresh_wallet_status(&dir, &cfg, helper.as_deref()).map(|_| ())
        }))
        .unwrap_or_else(|_| Err("Internal error while syncing the wallet.".to_owned()));
        let mut runs = refreshes().lock().unwrap_or_else(|e| e.into_inner());
        let st = runs.entry(dir).or_default();
        st.running = false;
        st.finished_ms = now_ms();
        // An earlier helper run still finishing is not a sync error: the next sync reads it.
        let err = res.err();
        st.helper_busy = err.as_deref() == Some(wallet::HELPER_BUSY_WORDS);
        st.error = err.filter(|e| e != wallet::HELPER_BUSY_WORDS);
    });
    true
}
