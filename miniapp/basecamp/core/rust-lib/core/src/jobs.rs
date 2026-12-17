// SPDX-License-Identifier: MIT OR Apache-2.0
//! Non-blocking background job runner (`start(op, args_json)` / `job(id)`) with persistent
//! `jobs.json` and `not_seen_yet` check-before-resend protection.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::{
    current_platform_key, write_private_atomic, NetworkConfig, PlatformTools, ToolDownloads,
};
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
            other => json!({
                "ok": false,
                "error": format!("Unknown job operation '{other}'. Expected claim, enter, refresh, or install.")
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

pub fn new_job_id(prefix: &str) -> String {
    let mut rnd = [0u8; 6];
    let _ = getrandom::getrandom(&mut rnd);
    format!("{prefix}-{}-{}", now_ms(), hex::encode(rnd))
}
