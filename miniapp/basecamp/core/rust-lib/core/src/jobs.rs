// SPDX-License-Identifier: MIT OR Apache-2.0
//! Non-blocking background job runner (`start(op, args_json)` / `job(id)`) with persistent
//! `jobs.json` and `not_seen_yet` check-before-resend protection.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::art;
use crate::collections::{
    self, CollectionsLocalState, HeldCopyRecord, PendingCreateState, MAX_COLLECTION_COPIES,
};
use crate::config::{
    current_platform_key, parse_account_b58, write_private_atomic, NetworkConfig, PlatformTools,
    ToolDownloads,
};
use crate::faucet;
use crate::prover::{bin_dir, inspect_prover, INSTALLER_SCRIPT};
use crate::rpc;
use crate::wallet::{self, CliError};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: String,
    pub op: String,
    /// `running` | `done` | `failed` | `not_seen_yet`
    pub state: String,
    pub step: String,
    pub words: String,
    pub tx: Option<String>,
    pub block: Option<u64>,
    pub result: Value,
    pub error: Option<String>,
    pub started_ms: u64,
    pub updated_ms: u64,
}

#[derive(Debug, Clone)]
pub struct JobStore {
    data_dir: PathBuf,
    jobs: Arc<Mutex<BTreeMap<String, JobRecord>>>,
}

impl JobStore {
    pub fn load(data_dir: PathBuf) -> Self {
        let path = data_dir.join("jobs.json");
        let mut map: BTreeMap<String, JobRecord> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // Any job left "running" from a crashed/restarted process cannot still be running.
        for rec in map.values_mut() {
            if rec.state == "running" {
                if rec.tx.as_deref().is_some_and(|t| !t.is_empty()) {
                    rec.state = "not_seen_yet".to_owned();
                    rec.words =
                        "The app restarted after sending a transaction. Checking the chain before doing anything else."
                            .to_owned();
                } else {
                    rec.state = "failed".to_owned();
                    rec.error = Some("Stopped when the app closed.".to_owned());
                    rec.words = "Stopped when the app closed.".to_owned();
                }
            }
        }
        Self {
            data_dir,
            jobs: Arc::new(Mutex::new(map)),
        }
    }

    fn persist_locked(&self, map: &BTreeMap<String, JobRecord>) {
        if let Ok(bytes) = serde_json::to_vec_pretty(map) {
            let _ = write_private_atomic(&self.data_dir.join("jobs.json"), &bytes);
        }
    }

    pub fn insert(&self, rec: JobRecord) {
        let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(rec.id.clone(), rec);
        self.persist_locked(&guard);
    }

    pub fn update<F: FnOnce(&mut JobRecord)>(&self, id: &str, f: F) {
        let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(rec) = guard.get_mut(id) {
            f(rec);
            rec.updated_ms = now_ms();
            self.persist_locked(&guard);
        }
    }

    pub fn get(&self, id: &str) -> Option<JobRecord> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard.get(id).cloned()
    }

    /// Finds the most recent `not_seen_yet` job for `op` that recorded a tx hash.
    pub fn find_not_seen_for_op(&self, op: &str) -> Option<JobRecord> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|j| {
                j.op == op
                    && j.state == "not_seen_yet"
                    && j.tx.as_deref().is_some_and(|t| !t.is_empty())
            })
            .max_by_key(|j| j.updated_ms)
            .cloned()
    }

    pub fn active_job(&self) -> Option<JobRecord> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|j| j.state == "running" || j.state == "not_seen_yet")
            .max_by_key(|j| j.updated_ms)
            .cloned()
    }

    /// Checks a `not_seen_yet` job's original tx hash on the sequencer before anything is re-sent.
    pub fn reconcile_not_seen(&self, id: &str, rpc_url: &str) -> Option<JobRecord> {
        let current = self.get(id)?;
        if current.state != "not_seen_yet" {
            return Some(current);
        }
        let tx = current.tx.as_deref()?;
        if tx.is_empty() {
            return Some(current);
        }
        if let Ok(Some(block_id)) = rpc::check_tx_on_chain(rpc_url, tx) {
            self.update(id, |rec| {
                rec.state = "done".to_owned();
                rec.step = "done".to_owned();
                rec.block = Some(block_id);
                rec.words = format!("Confirmed in block {block_id}.");
                rec.error = None;
            });
            return self.get(id);
        }
        Some(current)
    }

    pub fn start_job(
        &self,
        op: &str,
        args_json: &str,
        cfg: NetworkConfig,
        helper_override: Option<PathBuf>,
    ) -> Value {
        let op = op.trim();
        let args: Value = if args_json.trim().is_empty() {
            json!({})
        } else {
            match serde_json::from_str(args_json) {
                Ok(v) => v,
                Err(e) => {
                    return json!({
                        "ok": false,
                        "error": format!("Invalid job args JSON: {e}")
                    })
                }
            }
        };

        // Check any previous not_seen_yet tx for this op BEFORE starting a new send!
        if matches!(op, "claim" | "enter") {
            if let Some(prev) = self.find_not_seen_for_op(op) {
                if let Some(checked) = self.reconcile_not_seen(&prev.id, &cfg.rpc) {
                    if checked.state == "not_seen_yet" {
                        return json!({
                            "ok": true,
                            "job_id": checked.id,
                            "reused_not_seen_yet": true
                        });
                    }
                }
            }
        }

        match op {
            "claim" => {
                if !cfg.is_deployed() {
                    return json!({
                        "ok": false,
                        "error": "Logos Pioneers is not deployed on this network yet."
                    });
                }
                let prover = inspect_prover(&self.data_dir, &cfg, helper_override.as_deref());
                if !prover.ready {
                    return json!({
                        "ok": false,
                        "prover_missing": true,
                        "helper_outdated": prover.helper_outdated,
                        "error": prover.message
                    });
                }
                let id = new_job_id("claim");
                let now = now_ms();
                self.insert(JobRecord {
                    id: id.clone(),
                    op: "claim".to_owned(),
                    state: "running".to_owned(),
                    step: "checking".to_owned(),
                    words: "Checking your wallet balance…".to_owned(),
                    tx: None,
                    block: None,
                    result: Value::Null,
                    error: None,
                    started_ms: now,
                    updated_ms: now,
                });
                let store = self.clone();
                let id_bg = id.clone();
                std::thread::spawn(move || {
                    run_claim_job(&store, &id_bg, &cfg, helper_override.as_deref());
                });
                json!({ "ok": true, "job_id": id })
            }
            "enter" => {
                if !cfg.is_deployed() {
                    return json!({
                        "ok": false,
                        "error": "Logos Pioneers is not deployed on this network yet."
                    });
                }
                let message = args["message"].as_str().unwrap_or_default().to_owned();
                if let Err(e) = wallet::validate_room_message(&message) {
                    return json!({ "ok": false, "error": e });
                }
                let username = args["username"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase();
                if let Err(e) = wallet::validate_room_username(&username) {
                    return json!({ "ok": false, "error": e });
                }
                let prover = inspect_prover(&self.data_dir, &cfg, helper_override.as_deref());
                if !prover.ready {
                    return json!({
                        "ok": false,
                        "prover_missing": true,
                        "helper_outdated": prover.helper_outdated,
                        "error": prover.message
                    });
                }
                let id = new_job_id("enter");
                let now = now_ms();
                self.insert(JobRecord {
                    id: id.clone(),
                    op: "enter".to_owned(),
                    state: "running".to_owned(),
                    step: "checking".to_owned(),
                    words: "Checking your Pioneer NFT and balance…".to_owned(),
                    tx: None,
                    block: None,
                    result: Value::Null,
                    error: None,
                    started_ms: now,
                    updated_ms: now,
                });
                let store = self.clone();
                let id_bg = id.clone();
                std::thread::spawn(move || {
                    run_enter_job(
                        &store,
                        &id_bg,
                        &cfg,
                        helper_override.as_deref(),
                        &message,
                        &username,
                    );
                });
                json!({ "ok": true, "job_id": id })
            }
            "refresh" => {
                let id = new_job_id("refresh");
                let now = now_ms();
                self.insert(JobRecord {
                    id: id.clone(),
                    op: "refresh".to_owned(),
                    state: "running".to_owned(),
                    step: "refreshing".to_owned(),
                    words: "Checking wallet and room status…".to_owned(),
                    tx: None,
                    block: None,
                    result: Value::Null,
                    error: None,
                    started_ms: now,
                    updated_ms: now,
                });
                let store = self.clone();
                let id_bg = id.clone();
                std::thread::spawn(move || {
                    run_refresh_job(&store, &id_bg, &cfg, helper_override.as_deref());
                });
                json!({ "ok": true, "job_id": id })
            }
            "install" => {
                let tools = resolve_install_tools(&cfg, &args);
                let Some(plat_key) = current_platform_key() else {
                    return json!({
                        "ok": false,
                        "error": "Logos Pioneers proving tools run on Apple silicon Macs and Linux x86_64."
                    });
                };
                let Some(plat) = tools.for_platform(plat_key) else {
                    return json!({
                        "ok": false,
                        "error": "The proving tool download URLs aren't configured for this platform yet."
                    });
                };
                if !plat.is_ready_to_install() {
                    return json!({
                        "ok": false,
                        "error": "The proving tool download URLs or SHA-256 checksums aren't configured for this platform yet."
                    });
                }
                let id = new_job_id("install");
                let now = now_ms();
                self.insert(JobRecord {
                    id: id.clone(),
                    op: "install".to_owned(),
                    state: "running".to_owned(),
                    step: "downloading".to_owned(),
                    words: "Downloading and checking the proving tools…".to_owned(),
                    tx: None,
                    block: None,
                    result: Value::Null,
                    error: None,
                    started_ms: now,
                    updated_ms: now,
                });
                let store = self.clone();
                let id_bg = id.clone();
                std::thread::spawn(move || {
                    run_install_job(&store, &id_bg, &tools);
                });
                json!({ "ok": true, "job_id": id })
            }
            "collection_create" => {
                if !cfg.is_deployed() {
                    return json!({
                        "ok": false,
                        "error": "Logos Pioneers is not deployed on this network yet."
                    });
                }
                let prover = inspect_prover(&self.data_dir, &cfg, helper_override.as_deref());
                if !prover.helper_installed || prover.helper_outdated {
                    return json!({
                        "ok": false,
                        "prover_missing": true,
                        "helper_outdated": prover.helper_outdated,
                        "error": prover.message
                    });
                }
                let resume = args["resume"].as_bool().unwrap_or(false);
                let pending = if resume {
                    match CollectionsLocalState::load(&self.data_dir).pending_create {
                        Some(p) => p,
                        None => {
                            return json!({
                                "ok": false,
                                "error": "No unfinished collection to resume."
                            })
                        }
                    }
                } else {
                    let name = args["name"].as_str().unwrap_or_default().to_owned();
                    if let Err(e) = collections::validate_collection_name(&name) {
                        return json!({ "ok": false, "error": e });
                    }
                    let copies: u64 = args["copies"]
                        .as_u64()
                        .or_else(|| args["copies"].as_str().and_then(|s| s.trim().parse().ok()))
                        .unwrap_or(0);
                    if copies == 0 || u128::from(copies) > MAX_COLLECTION_COPIES {
                        return json!({
                            "ok": false,
                            "error": format!("Copies must be between 1 and {MAX_COLLECTION_COPIES}.")
                        });
                    }
                    let picture_path = args["picture_path"]
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                    let pasted_cid = args["pasted_cid"]
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                    if picture_path.is_empty() && pasted_cid.is_empty() {
                        return json!({
                            "ok": false,
                            "error": "Choose a picture file or paste a cid:// address."
                        });
                    }
                    let norm_path = if !picture_path.is_empty() {
                        match art::decode_local_path(&picture_path) {
                            Ok(p) => p,
                            Err(e) => return json!({ "ok": false, "error": e }),
                        }
                    } else {
                        String::new()
                    };
                    let mut st = CollectionsLocalState::load(&self.data_dir);
                    let p = PendingCreateState {
                        name,
                        copies,
                        picture_path: norm_path,
                        pasted_cid,
                        step: "faucet".to_owned(),
                        faucet_tx: None,
                        cid: None,
                        uri: None,
                        piece_txs: BTreeMap::new(),
                        staging: None,
                        salt: None,
                        config: None,
                        definition: None,
                        master: None,
                        init_tx: None,
                    };
                    st.pending_create = Some(p.clone());
                    if let Err(e) = st.save(&self.data_dir) {
                        return json!({ "ok": false, "error": e });
                    }
                    p
                };
                let id = new_job_id("col-create");
                let now = now_ms();
                let initial_words = match pending.step.as_str() {
                    "upload" => "Storing the picture…",
                    "init" => "Creating the collection…",
                    "list" => "Listing it…",
                    _ => "Asking the faucet…",
                };
                self.insert(JobRecord {
                    id: id.clone(),
                    op: "collection_create".to_owned(),
                    state: "running".to_owned(),
                    step: pending.step.clone(),
                    words: initial_words.to_owned(),
                    tx: None,
                    block: None,
                    result: Value::Null,
                    error: None,
                    started_ms: now,
                    updated_ms: now,
                });
                let store = self.clone();
                let id_bg = id.clone();
                std::thread::spawn(move || {
                    run_collection_create_job(&store, &id_bg, &cfg, helper_override.as_deref());
                });
                json!({ "ok": true, "job_id": id })
            }
            "collection_claim" => {
                if !cfg.is_deployed() {
                    return json!({
                        "ok": false,
                        "error": "Logos Pioneers is not deployed on this network yet."
                    });
                }
                let prover = inspect_prover(&self.data_dir, &cfg, helper_override.as_deref());
                if !prover.helper_installed || prover.helper_outdated {
                    return json!({
                        "ok": false,
                        "prover_missing": true,
                        "helper_outdated": prover.helper_outdated,
                        "error": prover.message
                    });
                }
                let raw_cfg = args["config"].as_str().unwrap_or_default();
                let config_id = match parse_account_b58(raw_cfg) {
                    Ok(c) => c,
                    Err(e) => return json!({ "ok": false, "error": e }),
                };
                // One copy per collection per wallet, also when the room account pays its own fees.
                if let Some(held) = CollectionsLocalState::load(&self.data_dir)
                    .copies
                    .iter()
                    .find(|c| c.config == config_id)
                {
                    return json!({
                        "ok": false,
                        "already_held": true,
                        "copy_number": held.copy_number,
                        "error": ALREADY_HELD_MESSAGE
                    });
                }
                let id = new_job_id("col-claim");
                let now = now_ms();
                self.insert(JobRecord {
                    id: id.clone(),
                    op: "collection_claim".to_owned(),
                    state: "running".to_owned(),
                    step: "faucet".to_owned(),
                    words: "Asking the faucet…".to_owned(),
                    tx: None,
                    block: None,
                    result: json!({ "config": config_id }),
                    error: None,
                    started_ms: now,
                    updated_ms: now,
                });
                let store = self.clone();
                let id_bg = id.clone();
                std::thread::spawn(move || {
                    run_collection_claim_job(
                        &store,
                        &id_bg,
                        &cfg,
                        helper_override.as_deref(),
                        &config_id,
                    );
                });
                json!({ "ok": true, "job_id": id })
            }
            other => json!({
                "ok": false,
                "error": format!(
                    "Unknown job operation '{other}'. Expected claim, enter, refresh, install, collection_create, or collection_claim."
                )
            }),
        }
    }
}

fn run_claim_job(store: &JobStore, id: &str, cfg: &NetworkConfig, helper_override: Option<&Path>) {
    let status = match wallet::read_wallet_status(&store.data_dir, cfg, helper_override) {
        Ok(s) => s,
        Err(e) => {
            store.update(id, |j| {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(e.clone());
                j.words = e;
            });
            return;
        }
    };

    if status["holds_nft"].as_bool() == Some(true) {
        store.update(id, |j| {
            j.state = "done".to_owned();
            j.step = "done".to_owned();
            j.words = "You hold a Logos Pioneers NFT, in your private account.".to_owned();
            j.result = json!({ "already_held": true, "holds_nft": true });
        });
        return;
    }

    let pub_bal: u128 = status["public_balance"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let priv_bal: u128 = status["private_balance"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let pending_priv: u128 = status["pending_private_native"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let effective_priv = priv_bal.saturating_add(pending_priv);

    let shield_amount = match wallet::plan_shield_amount(
        pub_bal,
        effective_priv,
        cfg.claim_fee_reserve,
        cfg.prove_fee_reserve,
        cfg.enter_fee_reserve,
        cfg.shield_fee_reserve,
    ) {
        Ok(a) => a,
        Err(e) => {
            store.update(id, |j| {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(e.clone());
                j.words = e;
            });
            return;
        }
    };

    let mut shield_res = Value::Null;
    if shield_amount > 0 {
        store.update(id, |j| {
            j.step = "shielding".to_owned();
            j.words = "Moving LEZ to your private account…".to_owned();
        });
        match wallet::shield(&store.data_dir, cfg, helper_override, shield_amount) {
            Ok(v) => {
                shield_res = v;
            }
            Err(CliError::NotSeenYet { hash, message }) => {
                store.update(id, |j| {
                    j.state = "not_seen_yet".to_owned();
                    j.step = "waiting".to_owned();
                    j.tx = (!hash.is_empty()).then_some(hash);
                    j.words = message;
                    j.error = None;
                });
                return;
            }
            Err(CliError::Failed(e)) => {
                store.update(id, |j| {
                    j.state = "failed".to_owned();
                    j.step = "failed".to_owned();
                    j.error = Some(e.clone());
                    j.words = e;
                });
                return;
            }
        }
    }

    store.update(id, |j| {
        j.step = "proving".to_owned();
        j.words = "Proving your claim on this computer (about 8 minutes)… sending… waiting for the block…".to_owned();
    });
    match wallet::claim_private(&store.data_dir, cfg, helper_override) {
        Ok(v) => {
            let tx = v["tx"].as_str().map(str::to_owned);
            let block = v["block"].as_u64();
            store.update(id, |j| {
                j.state = "done".to_owned();
                j.step = "done".to_owned();
                j.tx = tx;
                j.block = block;
                j.words = "You hold a Logos Pioneers NFT, in your private account.".to_owned();
                j.result = json!({
                    "claim": v,
                    "shield": shield_res,
                    "holds_nft": true
                });
                j.error = None;
            });
        }
        Err(CliError::NotSeenYet { hash, message }) => {
            store.update(id, |j| {
                j.state = "not_seen_yet".to_owned();
                j.step = "waiting".to_owned();
                j.tx = (!hash.is_empty()).then_some(hash);
                j.words = message;
                j.error = None;
            });
        }
        Err(CliError::Failed(e)) => {
            store.update(id, |j| {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(e.clone());
                j.words = e;
            });
        }
    }
}

fn run_enter_job(
    store: &JobStore,
    id: &str,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    message: &str,
    username: &str,
) {
    let status = match wallet::read_wallet_status(&store.data_dir, cfg, helper_override) {
        Ok(s) => s,
        Err(e) => {
            store.update(id, |j| {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(e.clone());
                j.words = e;
            });
            return;
        }
    };

    if let Some(num) = status["room"]["entry_number"].as_u64() {
        store.update(id, |j| {
            j.state = "done".to_owned();
            j.step = "done".to_owned();
            j.words = format!("You're #{num} in the room.");
            j.result = json!({ "entry_number": num, "already_entered": true });
        });
        return;
    }

    if status["holds_nft"].as_bool() != Some(true) {
        let msg = "Claim your Logos Pioneers NFT before entering the room.".to_owned();
        store.update(id, |j| {
            j.state = "failed".to_owned();
            j.step = "failed".to_owned();
            j.error = Some(msg.clone());
            j.words = msg;
        });
        return;
    }

    let pub_bal: u128 = status["public_balance"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let priv_bal: u128 = status["private_balance"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let pending_priv: u128 = status["pending_private_native"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let effective_priv = priv_bal.saturating_add(pending_priv);

    // Shield additional funds if effective private balance (settled + pending native refunds) is below prove reserve.
    let shield_amount = match wallet::plan_shield_amount(
        pub_bal,
        effective_priv,
        cfg.prove_fee_reserve,
        0,
        cfg.enter_fee_reserve,
        cfg.shield_fee_reserve,
    ) {
        Ok(a) => a,
        Err(e) => {
            store.update(id, |j| {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(e.clone());
                j.words = e;
            });
            return;
        }
    };
    if shield_amount > 0 {
        store.update(id, |j| {
            j.step = "shielding".to_owned();
            j.words = "Moving LEZ to your private account for the proof…".to_owned();
        });
        match wallet::shield(&store.data_dir, cfg, helper_override, shield_amount) {
            Ok(_) => {}
            Err(CliError::NotSeenYet { hash, message }) => {
                store.update(id, |j| {
                    j.state = "not_seen_yet".to_owned();
                    j.step = "waiting".to_owned();
                    j.tx = (!hash.is_empty()).then_some(hash);
                    j.words = message;
                    j.error = None;
                });
                return;
            }
            Err(CliError::Failed(e)) => {
                store.update(id, |j| {
                    j.state = "failed".to_owned();
                    j.step = "failed".to_owned();
                    j.error = Some(e.clone());
                    j.words = e;
                });
                return;
            }
        }
    }

    store.update(id, |j| {
        j.step = "proving".to_owned();
        j.words =
            "Proving that you hold a Pioneer, without showing which account (about 8 minutes)…"
                .to_owned();
    });
    let prove_res = match wallet::prove_onchain(
        &store.data_dir,
        cfg,
        helper_override,
        &cfg.room_program,
        &cfg.submission_id,
        3_600_000,
    ) {
        Ok(v) => v,
        Err(CliError::NotSeenYet { hash, message }) => {
            store.update(id, |j| {
                j.state = "not_seen_yet".to_owned();
                j.step = "waiting".to_owned();
                j.tx = (!hash.is_empty()).then_some(hash);
                j.words = message;
                j.error = None;
            });
            return;
        }
        Err(CliError::Failed(e)) => {
            store.update(id, |j| {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(e.clone());
                j.words = e;
            });
            return;
        }
    };

    let slot_hex = prove_res["slot"].as_str().unwrap_or_default().to_owned();
    store.update(id, |j| {
        j.step = "entering".to_owned();
        j.tx = prove_res["tx"].as_str().map(str::to_owned);
        j.words = "Sending your room entry and waiting for the block…".to_owned();
    });

    match wallet::enter_room(
        &store.data_dir,
        cfg,
        helper_override,
        &cfg.room_program,
        &slot_hex,
        message,
        username,
    ) {
        Ok(enter_res) => {
            let number = enter_res["number"].as_u64().unwrap_or(0);
            let tx = enter_res["tx"].as_str().map(str::to_owned);
            let block = enter_res["block"].as_u64();
            store.update(id, |j| {
                j.state = "done".to_owned();
                j.step = "done".to_owned();
                j.tx = tx;
                j.block = block;
                j.words = format!("You're #{number} in the room.");
                j.result = json!({
                    "entry_number": number,
                    "slot": slot_hex,
                    "message": message,
                    "username": username,
                    "prove": prove_res,
                    "enter": enter_res
                });
                j.error = None;
            });
        }
        Err(CliError::NotSeenYet { hash, message }) => {
            store.update(id, |j| {
                j.state = "not_seen_yet".to_owned();
                j.step = "waiting".to_owned();
                j.tx = (!hash.is_empty()).then_some(hash);
                j.words = message;
                j.error = None;
            });
        }
        Err(CliError::Failed(e)) => {
            store.update(id, |j| {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(e.clone());
                j.words = e;
            });
        }
    }
}

fn run_refresh_job(
    store: &JobStore,
    id: &str,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
) {
    // Reconcile any pending not_seen_yet jobs first.
    let nsy_ids: Vec<String> = {
        let guard = store.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|j| j.state == "not_seen_yet")
            .map(|j| j.id.clone())
            .collect()
    };
    for nid in nsy_ids {
        let _ = store.reconcile_not_seen(&nid, &cfg.rpc);
    }

    match wallet::read_wallet_status(&store.data_dir, cfg, helper_override) {
        Ok(v) => {
            store.update(id, |j| {
                j.state = "done".to_owned();
                j.step = "done".to_owned();
                j.words = "Updated.".to_owned();
                j.result = v;
                j.error = None;
            });
        }
        Err(e) => {
            store.update(id, |j| {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(e.clone());
                j.words = e;
            });
        }
    }
}

fn resolve_platform_tools(base: &PlatformTools, ov: Option<&Value>) -> PlatformTools {
    let pick = |key: &str, fallback: &str| -> String {
        ov.and_then(|o| o.get(key))
            .and_then(|v| v.as_str())
            .unwrap_or(fallback)
            .trim()
            .to_owned()
    };
    PlatformTools {
        helper_url: pick("helper_url", &base.helper_url),
        helper_sha256: pick("helper_sha256", &base.helper_sha256),
        prover_url: pick("prover_url", &base.prover_url),
        prover_sha256: pick("prover_sha256", &base.prover_sha256),
    }
}

fn resolve_install_tools(cfg: &NetworkConfig, args: &Value) -> ToolDownloads {
    let tools_obj = args.get("tools");
    ToolDownloads {
        darwin_arm64: resolve_platform_tools(
            &cfg.tools.darwin_arm64,
            tools_obj.and_then(|t| t.get("darwin-arm64")),
        ),
        linux_x86_64: resolve_platform_tools(
            &cfg.tools.linux_x86_64,
            tools_obj.and_then(|t| t.get("linux-x86_64")),
        ),
    }
}

fn run_install_job(store: &JobStore, id: &str, tools: &ToolDownloads) {
    let target_bin = bin_dir(&store.data_dir);
    if let Err(e) = std::fs::create_dir_all(&target_bin) {
        let msg = format!("Could not create {}: {e}", target_bin.display());
        store.update(id, |j| {
            j.state = "failed".to_owned();
            j.step = "failed".to_owned();
            j.error = Some(msg.clone());
            j.words = msg;
        });
        return;
    }
    let script_path = store.data_dir.join(format!(".install-{id}.sh"));
    if let Err(e) = write_private_atomic(&script_path, INSTALLER_SCRIPT.as_bytes()) {
        store.update(id, |j| {
            j.state = "failed".to_owned();
            j.step = "failed".to_owned();
            j.error = Some(e.clone());
            j.words = e;
        });
        return;
    }

    let mut cmd = Command::new("/bin/sh");
    cmd.arg(&script_path)
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", target_bin.display()),
        )
        .env("PIONEERS_INSTALL_DIR", &target_bin)
        .env(
            "PIONEERS_HELPER_URL_DARWIN_ARM64",
            &tools.darwin_arm64.helper_url,
        )
        .env(
            "PIONEERS_HELPER_SHA256_DARWIN_ARM64",
            &tools.darwin_arm64.helper_sha256,
        )
        .env(
            "PIONEERS_PROVER_URL_DARWIN_ARM64",
            &tools.darwin_arm64.prover_url,
        )
        .env(
            "PIONEERS_PROVER_SHA256_DARWIN_ARM64",
            &tools.darwin_arm64.prover_sha256,
        )
        .env(
            "PIONEERS_HELPER_URL_LINUX_X86_64",
            &tools.linux_x86_64.helper_url,
        )
        .env(
            "PIONEERS_HELPER_SHA256_LINUX_X86_64",
            &tools.linux_x86_64.helper_sha256,
        )
        .env(
            "PIONEERS_PROVER_URL_LINUX_X86_64",
            &tools.linux_x86_64.prover_url,
        )
        .env(
            "PIONEERS_PROVER_SHA256_LINUX_X86_64",
            &tools.linux_x86_64.prover_sha256,
        )
        .stdin(Stdio::null());
    for var in [
        "HOME",
        "TMPDIR",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
    ] {
        if let Some(v) = std::env::var_os(var) {
            cmd.env(var, v);
        }
    }

    let result = cmd.output();
    let _ = std::fs::remove_file(&script_path);
    match result {
        Ok(out) if out.status.success() => {
            store.update(id, |j| {
                j.state = "done".to_owned();
                j.step = "done".to_owned();
                j.words = "Proving tools installed.".to_owned();
                j.result = json!({
                    "bin_dir": target_bin.display().to_string(),
                    "log": String::from_utf8_lossy(&out.stdout).trim()
                });
                j.error = None;
            });
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            let msg = if err.is_empty() {
                "Installer stopped before finishing.".to_owned()
            } else {
                err
            };
            store.update(id, |j| {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(msg.clone());
                j.words = msg;
            });
        }
        Err(e) => {
            let msg = format!("Could not run installer: {e}");
            store.update(id, |j| {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(msg.clone());
                j.words = msg;
            });
        }
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn wait_for_tx_or_balance(rpc_url: &str, tx_hash: &str, actor: &str, min_balance: u128) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    while std::time::Instant::now() < deadline {
        if !tx_hash.is_empty() {
            let found = rpc::check_tx_on_chain(rpc_url, tx_hash)
                .ok()
                .flatten()
                .is_some();
            if found {
                return true;
            }
        }
        if min_balance > 0 {
            let arrived = collections::read_native_balance(rpc_url, actor)
                .ok()
                .is_some_and(|b| b >= min_balance);
            if arrived {
                return true;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1200));
    }
    false
}

fn fail_job(store: &JobStore, id: &str, msg: String, extra: Value) {
    store.update(id, |j| {
        j.state = "failed".to_owned();
        j.step = "failed".to_owned();
        j.error = Some(msg.clone());
        j.words = msg;
        if !extra.is_null() {
            j.result = extra;
        }
    });
}

pub const DEFAULT_COLLECTION_CREATE_AMOUNT: u128 = 15_000_000;
pub const DEFAULT_COLLECTION_CLAIM_AMOUNT: u128 = 5_000_000;
pub const FAUCET_BUSY_RETRY_DELAY: Duration = Duration::from_secs(15);
pub const FAUCET_BUSY_MAX_WAIT: Duration = Duration::from_secs(4 * 60);
pub const FAUCET_BUSY_WORDS: &str = "The faucet is busy; asking again…";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FaucetFundOutcome {
    /// Room account already held at least `required_amount`; skipped faucet call.
    SkippedAlreadyFunded { balance: u128 },
    /// Faucet paid `amount` in transaction `tx`.
    Paid {
        tx: String,
        amount: u128,
        balance_before: u128,
    },
    /// Faucet refused with 409/429, but the room account already holds at least `required_amount`.
    ProceededAfterRefusal { status: u64, balance: u128 },
    /// Faucet refused or timed out busy and room account does not cover `required_amount`.
    Failed { error: String, response: Value },
}

fn faucet_error_text(resp: &Value, default_error: &str) -> String {
    resp.get("error")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_error)
        .to_owned()
}

/// Retries a faucet call every `retry_delay` up to `max_wait` whenever the faucet reports busy
/// (`503`, `"busy": true`, or error text containing `"busy sending"`). Every other status returns
/// immediately.
pub fn call_faucet_with_busy_retry<F, O, S>(
    retry_delay: Duration,
    max_wait: Duration,
    mut call_faucet: F,
    mut on_busy: O,
    mut sleep_fn: S,
) -> Value
where
    F: FnMut() -> Value,
    O: FnMut(),
    S: FnMut(Duration),
{
    let mut waited = Duration::ZERO;
    loop {
        let resp = call_faucet();
        if !faucet::is_busy_response(&resp) {
            return resp;
        }
        let next_waited = waited.saturating_add(retry_delay);
        if next_waited > max_wait {
            return resp;
        }
        on_busy();
        sleep_fn(retry_delay);
        waited = next_waited;
    }
}

/// Ensures the room account has funds for a collection create or claim:
/// 1. Reads the current public balance; if `>= required_amount`, skips the faucet.
/// 2. Calls the faucet, retrying every `retry_delay` up to `max_wait` on busy responses.
/// 3. On `409` or `429`, re-checks the balance and proceeds if `>= required_amount`.
/// 4. Otherwise fails with the faucet's own message.
#[allow(clippy::too_many_arguments)]
pub fn ensure_collection_funds<B, F, O, S>(
    required_amount: u128,
    retry_delay: Duration,
    max_wait: Duration,
    default_error: &str,
    mut read_balance: B,
    call_faucet: F,
    on_busy: O,
    sleep_fn: S,
) -> FaucetFundOutcome
where
    B: FnMut() -> u128,
    F: FnMut() -> Value,
    O: FnMut(),
    S: FnMut(Duration),
{
    let bal_before = read_balance();
    if required_amount > 0 && bal_before >= required_amount {
        return FaucetFundOutcome::SkippedAlreadyFunded {
            balance: bal_before,
        };
    }

    let resp = call_faucet_with_busy_retry(retry_delay, max_wait, call_faucet, on_busy, sleep_fn);
    if resp["ok"].as_bool() == Some(true) {
        let tx = resp["tx"].as_str().unwrap_or_default().to_owned();
        let amount = resp["amount"]
            .as_str()
            .and_then(|s| s.parse::<u128>().ok())
            .unwrap_or(0);
        return FaucetFundOutcome::Paid {
            tx,
            amount,
            balance_before: bal_before,
        };
    }

    let status = resp["status"].as_u64().unwrap_or(0);
    if (status == 409 || status == 429) && required_amount > 0 {
        let bal_now = read_balance();
        if bal_now >= required_amount {
            return FaucetFundOutcome::ProceededAfterRefusal {
                status,
                balance: bal_now,
            };
        }
    }

    FaucetFundOutcome::Failed {
        error: faucet_error_text(&resp, default_error),
        response: resp,
    }
}

fn fetch_listing_amounts(faucet_url: &str) -> (u128, u128) {
    let listing = faucet::get_collections(faucet_url);
    let create_amt = listing
        .get("create_amount")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u128>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(DEFAULT_COLLECTION_CREATE_AMOUNT);
    let claim_amt = listing
        .get("claim_amount")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u128>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(DEFAULT_COLLECTION_CLAIM_AMOUNT);
    (create_amt, claim_amt)
}

fn run_collection_create_job(
    store: &JobStore,
    id: &str,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
) {
    let accounts = match wallet::ensure_wallet(&store.data_dir, cfg, helper_override) {
        Ok(a) => a,
        Err(e) => {
            fail_job(store, id, e, Value::Null);
            return;
        }
    };
    let room_actor = accounts.public;
    let mut local = CollectionsLocalState::load(&store.data_dir);
    let Some(mut pending) = local.pending_create.clone() else {
        fail_job(
            store,
            id,
            "No pending collection creation state found.".to_owned(),
            Value::Null,
        );
        return;
    };

    // Validate pasted cid:// on chain BEFORE asking the faucet (never waste faucet funds).
    if !pending.pasted_cid.is_empty() && pending.uri.is_none() {
        store.update(id, |j| {
            j.step = "checking_cid".to_owned();
            j.words = "Checking the picture on chain…".to_owned();
        });
        match art::verify_pasted_cid_on_chain(cfg, &pending.pasted_cid) {
            Ok(v) => {
                pending.cid = v["cid"].as_str().map(str::to_owned);
                pending.uri = v["uri"].as_str().map(str::to_owned);
                local.pending_create = Some(pending.clone());
                let _ = local.save(&store.data_dir);
            }
            Err(e) => {
                local.pending_create = None;
                let _ = local.save(&store.data_dir);
                fail_job(store, id, e, Value::Null);
                return;
            }
        }
    }

    // Validate local picture file BEFORE asking the faucet (fail fast before spending).
    if pending.uri.is_none() && !pending.picture_path.is_empty() {
        if let Err(e) = wallet::prepare_picture_helper(
            &store.data_dir,
            cfg,
            helper_override,
            &pending.picture_path,
        ) {
            local.pending_create = None;
            let _ = local.save(&store.data_dir);
            fail_job(store, id, e.message().to_owned(), Value::Null);
            return;
        }
    }

    // Step 1: Faucet payout for creation (skipped if room account already has create_amount).
    if pending.faucet_tx.is_none() {
        let (create_amount, _) = fetch_listing_amounts(&cfg.faucet_url);
        let outcome = ensure_collection_funds(
            create_amount,
            FAUCET_BUSY_RETRY_DELAY,
            FAUCET_BUSY_MAX_WAIT,
            "The faucet refused this creation request.",
            || collections::read_native_balance(&cfg.rpc, &room_actor).unwrap_or(0),
            || {
                store.update(id, |j| {
                    j.step = "faucet".to_owned();
                    j.words = "Asking the faucet…".to_owned();
                });
                faucet::post_create(&cfg.faucet_url, &room_actor)
            },
            || {
                store.update(id, |j| {
                    j.step = "faucet".to_owned();
                    j.words = FAUCET_BUSY_WORDS.to_owned();
                });
            },
            std::thread::sleep,
        );
        match outcome {
            FaucetFundOutcome::SkippedAlreadyFunded { .. }
            | FaucetFundOutcome::ProceededAfterRefusal { .. } => {
                pending.faucet_tx = Some("already_funded".to_owned());
                pending.step = if pending.uri.is_some() {
                    "init".to_owned()
                } else {
                    "upload".to_owned()
                };
                local.pending_create = Some(pending.clone());
                let _ = local.save(&store.data_dir);
            }
            FaucetFundOutcome::Paid {
                tx: f_tx,
                amount: f_amt,
                balance_before: bal_before,
            } => {
                pending.faucet_tx = Some(f_tx.clone());
                pending.step = if pending.uri.is_some() {
                    "init".to_owned()
                } else {
                    "upload".to_owned()
                };
                local.pending_create = Some(pending.clone());
                let _ = local.save(&store.data_dir);

                store.update(id, |j| {
                    j.step = "waiting".to_owned();
                    j.words = "Waiting for the test LEZ…".to_owned();
                    j.tx = Some(f_tx.clone());
                });
                let _ = wait_for_tx_or_balance(
                    &cfg.rpc,
                    &f_tx,
                    &room_actor,
                    bal_before.saturating_add(f_amt),
                );
            }
            FaucetFundOutcome::Failed { error, response } => {
                local.pending_create = None;
                let _ = local.save(&store.data_dir);
                fail_job(store, id, error, response);
                return;
            }
        }
    }

    // Step 2: Store picture on ChunkTech v2 (skipped if pasted cid:// or already uploaded).
    if pending.uri.is_none() {
        store.update(id, |j| {
            j.step = "upload".to_owned();
            j.words = "Storing the picture…".to_owned();
        });
        let existing_json = if pending.piece_txs.is_empty() {
            None
        } else {
            serde_json::to_string(&pending.piece_txs).ok()
        };
        match wallet::chunk_upload(
            &store.data_dir,
            cfg,
            helper_override,
            &pending.picture_path,
            existing_json.as_deref(),
        ) {
            Ok(up) => {
                pending.cid = up["cid"].as_str().map(str::to_owned);
                pending.uri = up["uri"].as_str().map(str::to_owned);
                if let Some(arr) = up["piece_txs"].as_array() {
                    for (idx, v) in arr.iter().enumerate() {
                        if let Some(h) = v.as_str() {
                            pending.piece_txs.insert(idx as u32, h.to_owned());
                        }
                    }
                }
                pending.step = "init".to_owned();
                local.pending_create = Some(pending.clone());
                let _ = local.save(&store.data_dir);
            }
            Err(CliError::NotSeenYet { hash, message }) => {
                store.update(id, |j| {
                    j.state = "not_seen_yet".to_owned();
                    j.step = "upload".to_owned();
                    j.tx = (!hash.is_empty()).then_some(hash);
                    j.words = message;
                });
                return;
            }
            Err(e) => {
                fail_job(store, id, e.message().to_owned(), Value::Null);
                return;
            }
        }
    }

    let uri = pending.uri.clone().unwrap_or_default();

    // Step 3: Mint Init for the new collection (skipped if already initialized).
    if pending.config.is_none() {
        store.update(id, |j| {
            j.step = "init".to_owned();
            j.words = "Creating the collection…".to_owned();
        });
        match wallet::collection_init(
            &store.data_dir,
            cfg,
            helper_override,
            &pending.name,
            pending.copies,
            &uri,
            pending.staging.as_deref(),
            pending.salt.as_deref(),
        ) {
            Ok(init) => {
                pending.config = init["config"].as_str().map(str::to_owned);
                pending.definition = init["definition"].as_str().map(str::to_owned);
                pending.master = init["master"].as_str().map(str::to_owned);
                pending.staging = init["staging"].as_str().map(str::to_owned);
                pending.salt = init["salt"].as_str().map(str::to_owned);
                pending.init_tx = init["tx"].as_str().map(str::to_owned);
                pending.step = "list".to_owned();
                local.pending_create = Some(pending.clone());
                let _ = local.save(&store.data_dir);
            }
            Err(CliError::NotSeenYet { hash, message }) => {
                store.update(id, |j| {
                    j.state = "not_seen_yet".to_owned();
                    j.step = "init".to_owned();
                    j.tx = (!hash.is_empty()).then_some(hash);
                    j.words = message;
                });
                return;
            }
            Err(e) => {
                fail_job(store, id, e.message().to_owned(), Value::Null);
                return;
            }
        }
    }

    let config_id = pending.config.clone().unwrap_or_default();

    // Step 4: List collection on the faucet (retrying if the faucet is busy sending).
    store.update(id, |j| {
        j.step = "list".to_owned();
        j.words = "Listing it…".to_owned();
        j.tx = pending.init_tx.clone();
    });
    let list_res = call_faucet_with_busy_retry(
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        || faucet::post_list_collection(&cfg.faucet_url, &config_id),
        || {
            store.update(id, |j| {
                j.step = "list".to_owned();
                j.words = FAUCET_BUSY_WORDS.to_owned();
            });
        },
        std::thread::sleep,
    );
    let already_listed = list_res["status"].as_u64() == Some(409);
    if list_res["ok"].as_bool() != Some(true) && !already_listed {
        let err = list_res["error"]
            .as_str()
            .unwrap_or("Could not list the collection right now. Try resuming shortly.")
            .to_owned();
        fail_job(store, id, err, list_res);
        return;
    }

    local.pending_create = None;
    let _ = local.save(&store.data_dir);

    store.update(id, |j| {
        j.state = "done".to_owned();
        j.step = "done".to_owned();
        j.tx = pending.init_tx.clone();
        j.words = format!("{} is now listed.", pending.name);
        j.result = json!({
            "config": config_id,
            "definition": pending.definition,
            "master": pending.master,
            "name": pending.name,
            "uri": uri,
            "copies": pending.copies,
            "tx": pending.init_tx,
            "listed": true
        });
        j.error = None;
    });
}

pub const ALREADY_HELD_MESSAGE: &str = "You already hold a copy of this collection.";

fn run_collection_claim_job(
    store: &JobStore,
    id: &str,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    config_id: &str,
) {
    let accounts = match wallet::ensure_wallet(&store.data_dir, cfg, helper_override) {
        Ok(a) => a,
        Err(e) => {
            fail_job(store, id, e, Value::Null);
            return;
        }
    };
    let room_actor = accounts.public;

    // Verify collection on chain first to know its name, URI, and definition.
    let verified = match collections::verify_collection_with(cfg, config_id, "", |acct, prog| {
        collections::read_actor_state(&cfg.rpc, acct, prog)
    }) {
        Ok(v) => v,
        Err(e) => {
            fail_job(store, id, e, Value::Null);
            return;
        }
    };
    if verified.sold_out {
        fail_job(
            store,
            id,
            "All copies are taken.".to_owned(),
            json!({ "status": 410, "config": config_id }),
        );
        return;
    }

    // Step 1 & 2: Ensure claim fees (skip faucet if room account already has claim_amount).
    let (_, claim_amount) = fetch_listing_amounts(&cfg.faucet_url);
    let outcome = ensure_collection_funds(
        claim_amount,
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        "The faucet refused this claim.",
        || collections::read_native_balance(&cfg.rpc, &room_actor).unwrap_or(0),
        || {
            store.update(id, |j| {
                j.step = "faucet".to_owned();
                j.words = "Asking the faucet…".to_owned();
            });
            faucet::post_claim(&cfg.faucet_url, &room_actor, config_id)
        },
        || {
            store.update(id, |j| {
                j.step = "faucet".to_owned();
                j.words = FAUCET_BUSY_WORDS.to_owned();
            });
        },
        std::thread::sleep,
    );
    match outcome {
        FaucetFundOutcome::SkippedAlreadyFunded { .. }
        | FaucetFundOutcome::ProceededAfterRefusal { .. } => {}
        FaucetFundOutcome::Paid {
            tx: f_tx,
            amount: f_amt,
            balance_before: bal_before,
        } => {
            store.update(id, |j| {
                j.step = "waiting".to_owned();
                j.words = "Waiting for the test LEZ…".to_owned();
                j.tx = Some(f_tx.clone());
            });
            let _ = wait_for_tx_or_balance(
                &cfg.rpc,
                &f_tx,
                &room_actor,
                bal_before.saturating_add(f_amt),
            );
        }
        FaucetFundOutcome::Failed { error, response } => {
            fail_job(store, id, error, response);
            return;
        }
    }

    // Step 3: Claim into a fresh unused public account.
    store.update(id, |j| {
        j.step = "claiming".to_owned();
        j.words = "Claiming…".to_owned();
    });
    match wallet::collection_claim(&store.data_dir, cfg, helper_override, config_id, None) {
        Ok(res) => {
            let holding = res["holding"].as_str().unwrap_or_default().to_owned();
            let copy_number = res["copy_number"].as_u64().unwrap_or(1);
            let tx = res["tx"].as_str().unwrap_or_default().to_owned();
            let block = res["block"].as_u64().unwrap_or(0);

            let mut local = CollectionsLocalState::load(&store.data_dir);
            local.record_copy(HeldCopyRecord {
                config: config_id.to_owned(),
                definition: verified.definition.clone(),
                name: verified.name.clone(),
                uri: verified.uri.clone(),
                holding: holding.clone(),
                copy_number,
                tx: tx.clone(),
                block,
            });
            let _ = local.save(&store.data_dir);

            let done_words = format!("You hold copy #{copy_number} of {}.", verified.name);
            store.update(id, |j| {
                j.state = "done".to_owned();
                j.step = "done".to_owned();
                j.tx = Some(tx.clone());
                j.block = Some(block);
                j.words = done_words;
                j.result = json!({
                    "config": config_id,
                    "definition": verified.definition,
                    "name": verified.name,
                    "uri": verified.uri,
                    "holding": holding,
                    "copy_number": copy_number,
                    "tx": tx,
                    "block": block
                });
                j.error = None;
            });
        }
        Err(CliError::NotSeenYet { hash, message }) => {
            store.update(id, |j| {
                j.state = "not_seen_yet".to_owned();
                j.step = "claiming".to_owned();
                j.tx = (!hash.is_empty()).then_some(hash);
                j.words = message;
            });
        }
        Err(e) => {
            fail_job(store, id, e.message().to_owned(), Value::Null);
        }
    }
}

pub fn new_job_id(prefix: &str) -> String {
    let mut rnd = [0u8; 6];
    let _ = getrandom::getrandom(&mut rnd);
    format!("{prefix}-{}-{}", now_ms(), hex::encode(rnd))
}
