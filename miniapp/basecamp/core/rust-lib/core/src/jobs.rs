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
use crate::prover::{
    adopt_shared_r0vm, bin_dir, find_helper, helper_supports_per_copy, inspect_prover,
    install_bundled_helper, prover_home, r0vm_version_ok, shared_prover_dir, shared_r0vm_path,
    SharedProver, INSTALLER_SCRIPT, NO_BUNDLED_HELPER, PER_COPY_HELPER_MESSAGE,
};
use crate::rpc;
use crate::wallet::{self, CliError};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// How long each paid Finisher step may run (0.7.2).
    limits: StepLimits,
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
                // A game claim cut off while its holding was being opened (0.8.3).
                if rec.op == "finisher_claim" {
                    if let Some(game) = rec.result["game_id"].as_str() {
                        if load_claim(&data_dir, game)
                            .is_some_and(|c| c.holding_maybe_sent && !c.holding_open)
                        {
                            save_claim(&data_dir, game, |c| {
                                c.message = HOLDING_CUT_WORDS.to_owned();
                            });
                        }
                    }
                }
                if rec.op == "nft_send" {
                    // Saved before anything went out (0.9.0): no record, nothing sent.
                    let holding = rec.result["holding"].as_str().unwrap_or_default();
                    let (state, words, _) = crate::sends::saved_job_state(&data_dir, holding);
                    rec.state = state.to_owned();
                    rec.words = if state == "failed" {
                        crate::sends::STOPPED.to_owned()
                    } else {
                        words
                    };
                    rec.error = (state == "failed").then(|| rec.words.clone());
                } else if rec.tx.as_deref().is_some_and(|t| !t.is_empty()) {
                    rec.state = "not_seen_yet".to_owned();
                    rec.words =
                        "The app restarted after sending a transaction. Checking the chain before doing anything else."
                            .to_owned();
                } else if claim_marked(rec) {
                    // Its send was due (0.8.3): held like an unseen one until the chain shows
                    // how it ended, or `NOT_SEEN_CLAIM_HOLD` is over.
                    rec.state = "not_seen_yet".to_owned();
                    rec.words = crate::mints::MAYBE_SENT.to_owned();
                } else {
                    // A collection claim saves its holding before it sends, so a claim that was
                    // waiting for its block can still land: the next Claim (and the Collections
                    // tab) checks that holding on chain first and reuses it (0.7.1).
                    let words = if rec.op == "collection_claim"
                        && rec.result["holding"]
                            .as_str()
                            .is_some_and(|h| !h.is_empty())
                    {
                        CLAIM_STOPPED_WORDS
                    } else {
                        "Stopped when the app closed."
                    };
                    rec.state = "failed".to_owned();
                    rec.error = Some(words.to_owned());
                    rec.words = words.to_owned();
                }
            }
        }
        Self {
            data_dir,
            jobs: Arc::new(Mutex::new(map)),
            limits: StepLimits::default(),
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

    /// A `collection_create` or `collection_claim` job that is still running, if any.
    pub fn running_collection_job(&self) -> Option<JobRecord> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|j| {
                j.state == "running"
                    && matches!(j.op.as_str(), "collection_create" | "collection_claim")
            })
            .max_by_key(|j| j.updated_ms)
            .cloned()
    }

    /// Whether "Install proving tools" (or the app's quiet helper update) is running now.
    pub fn install_running(&self) -> bool {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .any(|j| j.op == "install" && j.state == "running")
    }

    pub fn active_job(&self) -> Option<JobRecord> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|j| j.state == "running" || j.state == "not_seen_yet")
            .max_by_key(|j| j.updated_ms)
            .cloned()
    }

    /// The newest `not_seen_yet` claim of collection `config` that recorded a tx hash, or that its
    /// send was due (0.8.3).
    pub fn find_not_seen_claim(&self, config: &str) -> Option<JobRecord> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|j| {
                j.op == "collection_claim"
                    && j.state == "not_seen_yet"
                    && (j.tx.as_deref().is_some_and(|t| !t.is_empty()) || claim_marked(j))
                    && j.result["config"].as_str() == Some(config)
            })
            .max_by_key(|j| j.updated_ms)
            .cloned()
    }

    /// The collections with a claim that was sent and isn't seen on chain yet, which a new Claim
    /// would only follow: [`find_not_seen_claim`](Self::find_not_seen_claim)'s claim, while
    /// [`unseen_claim_gate`] still holds it. `{config, job_id}` each. Following one (reading its
    /// job) sends nothing and needs no proving tools, so the app offers it without them (0.8.0).
    /// Read only: nothing is checked on the sequencer, closed or recorded here.
    pub fn sent_claims_with<F>(&self, nft_program: &str, now: u64, mut view: F) -> Vec<Value>
    where
        F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
    {
        let configs: std::collections::BTreeSet<String> = {
            let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .values()
                .filter(|j| j.op == "collection_claim" && j.state == "not_seen_yet")
                .filter_map(|j| j.result["config"].as_str())
                .filter(|c| !c.trim().is_empty())
                .map(str::to_owned)
                .collect()
        };
        let mut out = Vec::new();
        for config in configs {
            let Some(job) = self.find_not_seen_claim(&config) else {
                continue;
            };
            if unseen_claim_gate(&job, now, nft_program, &mut view) == UnseenClaim::Hold {
                out.push(json!({ "config": config, "job_id": job.id }));
            }
        }
        out
    }

    /// Earlier claims of collection `config` (any state, `except` left out) that saved their
    /// holding before sending: newest first, one per holding.
    pub fn claim_attempts(&self, config: &str, except: &str) -> Vec<JobRecord> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let mut found: Vec<JobRecord> = guard
            .values()
            .filter(|j| {
                j.op == "collection_claim"
                    && j.id != except
                    && j.result["config"].as_str() == Some(config)
                    && j.result["holding"].as_str().is_some_and(|h| !h.is_empty())
            })
            .cloned()
            .collect();
        found.sort_by_key(|j| std::cmp::Reverse(j.updated_ms));
        let mut seen = std::collections::BTreeSet::new();
        found.retain(|j| seen.insert(j.result["holding"].as_str().unwrap_or_default().to_owned()));
        found
    }

    /// The accounts this wallet's collection claims made or used (0.9.0).
    pub fn claim_holdings(&self) -> Vec<String> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|j| j.op == "collection_claim")
            .filter_map(|j| j.result["holding"].as_str())
            .filter(|h| !h.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// Closes every `not_seen_yet` job of `op` with a plain sentence (a newer attempt that checks
    /// the chain first takes over, or the person discarded what it was for).
    pub fn close_not_seen(&self, op: &str, words: &str) {
        let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        let mut changed = false;
        for rec in guard.values_mut() {
            if rec.op == op && rec.state == "not_seen_yet" {
                rec.state = "failed".to_owned();
                rec.step = "closed".to_owned();
                rec.error = Some(words.to_owned());
                rec.words = words.to_owned();
                rec.updated_ms = now;
                changed = true;
            }
        }
        if changed {
            self.persist_locked(&guard);
        }
    }

    /// Marks every claim job that used `holding` done: its copy is in "Your copies" now.
    fn close_claims_into(&self, holding: &str, words: &str) {
        let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        for rec in guard.values_mut() {
            if rec.op == "collection_claim"
                && rec.state != "done"
                && rec.state != "running"
                && rec.result["holding"].as_str() == Some(holding)
            {
                rec.state = "done".to_owned();
                rec.step = "done".to_owned();
                rec.error = None;
                rec.words = words.to_owned();
                rec.updated_ms = now;
            }
        }
        self.persist_locked(&guard);
    }

    /// Looks on chain for collection claims that landed after the app stopped following them
    /// (the app closed while a claim waited for its block, or a read after the send failed) and
    /// records each one found in "Your copies". Only claims of the last
    /// `LATE_CLAIM_LOOKBACK`, and only collections not recorded yet; a failed read is skipped
    /// (asked again next time). Returns how many copies were recorded.
    pub fn recover_landed_claims_with<F>(&self, nft_program: &str, mut view: F) -> usize
    where
        F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
    {
        if nft_program.trim().is_empty() {
            return 0;
        }
        let held: std::collections::BTreeSet<String> = CollectionsLocalState::load(&self.data_dir)
            .copies
            .into_iter()
            .map(|c| c.config)
            .collect();
        let since = now_ms()
            .saturating_sub(u64::try_from(LATE_CLAIM_LOOKBACK.as_millis()).unwrap_or(u64::MAX));
        let configs: std::collections::BTreeSet<String> = {
            let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .values()
                .filter(|j| {
                    j.op == "collection_claim"
                        && j.state != "done"
                        && j.state != "running"
                        && j.updated_ms >= since
                        && j.result["holding"].as_str().is_some_and(|h| !h.is_empty())
                })
                .filter_map(|j| j.result["config"].as_str().map(str::to_owned))
                .filter(|c| !held.contains(c))
                .collect()
        };
        let mut recorded = 0;
        for config in configs {
            for attempt in self.claim_attempts(&config, "") {
                // A running claim records its own copy.
                if attempt.updated_ms < since || attempt.state == "running" {
                    continue;
                }
                let holding = attempt.result["holding"].as_str().unwrap_or_default();
                let definition = attempt.result["definition"].as_str().unwrap_or_default();
                if matches!(
                    collections::check_claim_holding_with(
                        nft_program,
                        holding,
                        definition,
                        &mut view
                    ),
                    Ok(collections::HoldingCheck::OwnsCopy)
                ) {
                    if self.record_found_copy(&attempt, &mut view).is_some() {
                        recorded += 1;
                    }
                    break;
                }
            }
        }
        recorded
    }

    /// Records the copy an earlier claim attempt `attempt` put in its holding (found on chain),
    /// with its mint v2 copy number when it has one, and closes the claims into that holding
    /// (a running one is left to its own thread).
    fn record_found_copy<F>(&self, attempt: &JobRecord, view: F) -> Option<HeldCopyRecord>
    where
        F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
    {
        let tx = attempt.tx.clone().unwrap_or_default();
        let mut copy = late_claim_record(attempt, &tx, attempt.block.unwrap_or(0))?;
        fill_copy_number_with(&mut copy, view);
        let words = held_copy_words(&copy);
        let rec = copy.clone();
        let _ = CollectionsLocalState::update(&self.data_dir, |st| st.record_copy(rec));
        self.close_claims_into(&copy.holding, &words);
        Some(copy)
    }

    /// Settles a collection claim that was cut off around its send and has no hash (0.8.3), by its
    /// holding: the copy is there (recorded), or it can't come any more or was waited for long
    /// enough (failed, so the next Claim is a new one into the same holding), or still unknown.
    fn settle_marked_claim(&self, job: JobRecord, cfg: &NetworkConfig) -> Option<JobRecord> {
        let holding = job.result["holding"].as_str().unwrap_or_default();
        let definition = job.result["definition"].as_str().unwrap_or_default();
        let age = now_ms().saturating_sub(job.result["sending_ms"].as_u64().unwrap_or(0));
        // The holding signs its claim, so past this nonce the claim has ended. Read before the
        // holding, and only after a minute: a node that is behind may show only half.
        let ended = age >= 60_000
            && job.result["holding_nonce"].as_u64().is_some_and(|before| {
                crate::mints::nonce_of(cfg, holding).is_some_and(|now| now > before)
            });
        let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
        match collections::check_claim_holding_with(&cfg.nft_program, holding, definition, view) {
            Ok(collections::HoldingCheck::OwnsCopy) => {
                let _ = self.record_found_copy(&job, view);
            }
            Ok(_) if ended || age >= duration_ms(NOT_SEEN_CLAIM_HOLD) => {
                self.update(&job.id, |rec| {
                    rec.state = "failed".to_owned();
                    rec.step = "failed".to_owned();
                    rec.error = Some(CLAIM_NOT_LANDED_WORDS.to_owned());
                    rec.words = CLAIM_NOT_LANDED_WORDS.to_owned();
                });
            }
            _ => {}
        }
        self.get(&job.id)
    }

    /// Checks a `not_seen_yet` job's original tx hash on the sequencer before anything is re-sent.
    pub fn reconcile_not_seen(&self, id: &str, cfg: &NetworkConfig) -> Option<JobRecord> {
        let rpc_url = cfg.rpc.as_str();
        let current = self.get(id)?;
        if current.state != "not_seen_yet" {
            return Some(current);
        }
        if current.op == "nft_send" {
            // Its end is read from the account the NFT leaves (0.9.0), not from its hash: LEZ puts
            // failed transactions in blocks too.
            let holding = current.result["holding"].as_str().unwrap_or_default();
            let (state, words, sent) = crate::sends::job_state(&self.data_dir, cfg, holding);
            if state != "not_seen_yet" {
                self.update(id, |rec| {
                    rec.state = state.to_owned();
                    rec.step = state.to_owned();
                    rec.error = (state == "failed").then(|| words.clone());
                    rec.words = words;
                    if let Some(s) = sent {
                        rec.block = (s.block > 0).then_some(s.block);
                    }
                });
            }
            return self.get(id);
        }
        if claim_marked(&current) && current.tx.as_deref().unwrap_or_default().is_empty() {
            return self.settle_marked_claim(current, cfg);
        }
        let tx = current.tx.as_deref()?;
        if tx.is_empty() {
            return Some(current);
        }
        if let Ok(Some(block_id)) = rpc::check_tx_on_chain(rpc_url, tx) {
            let view = |a: &str, p: &str| collections::read_actor_state(rpc_url, a, p);
            let late_copy = (current.op == "collection_claim")
                .then(|| late_claim_record(&current, tx, block_id))
                .flatten();
            if let Some(copy) = &late_copy {
                // LEZ puts failed transactions in blocks too, and the unseen hash may be the
                // helper's transfer to the holding rather than the claim: only a copy in the
                // holding counts (0.7.1).
                match collections::check_claim_holding_with(
                    &cfg.nft_program,
                    &copy.holding,
                    &copy.definition,
                    view,
                ) {
                    Ok(collections::HoldingCheck::OwnsCopy) => {}
                    Ok(_) => {
                        let words = format!(
                            "The claim of {} was in block {block_id} but no copy reached your account (the last copies may have been taken). Claiming again uses the same account, so it can never make a second copy.",
                            copy.name
                        );
                        self.update(id, |rec| {
                            rec.state = "failed".to_owned();
                            rec.step = "failed".to_owned();
                            rec.block = Some(block_id);
                            rec.error = Some(words.clone());
                            rec.words = words;
                        });
                        return self.get(id);
                    }
                    // Can't read the holding now: ask again on the next check.
                    Err(_) => return Some(current),
                }
            }
            let late_copy = late_copy.map(|mut copy| {
                // Mint v2 wrote the copy's number on chain in the same transaction.
                fill_copy_number_with(&mut copy, view);
                copy
            });
            if let Some(copy) = &late_copy {
                let _ = CollectionsLocalState::update(&self.data_dir, |st| {
                    st.record_copy(copy.clone())
                });
            }
            let words = match (&late_copy, current.op.as_str()) {
                (Some(copy), _) => held_copy_words(copy),
                (None, "collection_create") => format!(
                    "Sent in block {block_id}. Press Resume to finish; it checks the chain first."
                ),
                _ => format!("Confirmed in block {block_id}."),
            };
            self.update(id, |rec| {
                rec.state = "done".to_owned();
                rec.step = "done".to_owned();
                rec.block = Some(block_id);
                rec.words = words;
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

        // A collection step that is still running must finish first: a QML timeout can re-enable a
        // button while the job runs, and a second create or claim would pay and send twice.
        if matches!(op, "collection_create" | "collection_claim") {
            if let Some(running) = self.running_collection_job() {
                return json!({
                    "ok": false,
                    "busy_job": running.id,
                    "busy_op": running.op,
                    "error": COLLECTION_BUSY_MESSAGE
                });
            }
        }

        // Check any previous not_seen_yet tx for this op BEFORE starting a new send!
        // Collection steps have their own checks (0.7.1): a create's Resume reads the chain
        // first (each upload's progress file, then the config its saved staging and salt fix),
        // and a claim waits only on an unseen claim of the same collection (below), so one
        // dropped transaction no longer blocks every later create or claim.
        if matches!(op, "claim" | "enter") {
            if let Some(prev) = self.find_not_seen_for_op(op) {
                if let Some(checked) = self.reconcile_not_seen(&prev.id, &cfg) {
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
                spawn_job(self, &id, move |store, id| {
                    run_claim_job(store, id, &cfg, helper_override.as_deref());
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
                spawn_job(self, &id, move |store, id| {
                    run_enter_job(
                        store,
                        id,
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
                spawn_job(self, &id, move |store, id| {
                    run_refresh_job(store, id, &cfg, helper_override.as_deref());
                });
                json!({ "ok": true, "job_id": id })
            }
            "install" => {
                // 0.7.0: the helper comes inside the package (`bundled_helper`: its path and
                // SHA-256, sent by the app); only the shared prover is downloaded.
                // `helper_only`: put the bundled helper in place and download nothing (the app
                // does this quietly each time it opens).
                let tools = resolve_install_tools(&cfg);
                let Some(plat_key) = current_platform_key() else {
                    return json!({
                        "ok": false,
                        "error": "Logos Pioneers proving tools run on Apple silicon Macs and Linux x86_64."
                    });
                };
                let Some(plat) = tools.for_platform(plat_key).cloned() else {
                    return json!({
                        "ok": false,
                        "error": "The proving tool download URLs aren't configured for this platform yet."
                    });
                };
                let bundled = match parse_bundled_helper(&args) {
                    Ok(b) => b,
                    Err(e) => return json!({ "ok": false, "error": e }),
                };
                let helper_only = args["helper_only"].as_bool() == Some(true);
                if helper_only && bundled.is_none() {
                    return json!({ "ok": false, "error": NO_BUNDLED_HELPER });
                }
                let home = prover_home(&cfg);
                if !helper_only {
                    if !plat.is_prover_ready_to_install() {
                        return json!({
                            "ok": false,
                            "error": "The prover download URL or SHA-256 checksum isn't configured for this platform yet."
                        });
                    }
                    if home.is_none() {
                        return json!({
                            "ok": false,
                            "error": "Couldn't find your home folder, where the shared prover goes."
                        });
                    }
                }
                let id = new_job_id("install");
                let now = now_ms();
                self.insert(JobRecord {
                    id: id.clone(),
                    op: "install".to_owned(),
                    state: "running".to_owned(),
                    step: "checking".to_owned(),
                    words: "Checking the proving tools…".to_owned(),
                    tx: None,
                    block: None,
                    result: Value::Null,
                    error: None,
                    started_ms: now,
                    updated_ms: now,
                });
                let plan = InstallPlan {
                    plat,
                    bundled,
                    helper_only,
                    home,
                    helper_override,
                };
                spawn_job(self, &id, move |store, id| {
                    run_install_job(store, id, &plan)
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
                // Storing pictures and creating the collection are public sends, simulated with
                // RISC Zero's prover first (0.8.0): without it they are refused here, before the
                // faucet is asked or anything is saved or sent (skipped in RISC0_DEV_MODE=1).
                let prover_ok = || has_prover(&self.data_dir, &cfg, helper_override.as_deref());
                let pending = if resume {
                    match CollectionsLocalState::load(&self.data_dir).pending_create {
                        // Once it is on chain only listing it is left: no send, no prover needed.
                        Some(p) if create_sends_left(&p) && !prover_ok() => {
                            return prover_refusal(if create_paid_any(&p) {
                                RESUME_PROVER_PAID_WORDS
                            } else {
                                RESUME_PROVER_WORDS
                            });
                        }
                        Some(p) => p,
                        None => {
                            return json!({
                                "ok": false,
                                "error": "No unfinished collection to resume."
                            })
                        }
                    }
                } else {
                    // One create at a time: a new one would lose what the unfinished one paid for.
                    if CollectionsLocalState::load(&self.data_dir)
                        .pending_create
                        .is_some()
                    {
                        return json!({
                            "ok": false,
                            "pending_create": true,
                            "error": collections::PENDING_CREATE_MESSAGE
                        });
                    }
                    if !prover_ok() {
                        return prover_refusal(CREATE_PROVER_WORDS);
                    }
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
                    let per_copy_ready = !cfg.mint_program_v2.trim().is_empty()
                        && helper_supports_per_copy(&self.data_dir, helper_override.as_deref());
                    // One picture per copy: `pictures` lists the files in copy order.
                    let mut pictures = Vec::new();
                    if let Some(arr) = args["pictures"].as_array().filter(|a| !a.is_empty()) {
                        if cfg.mint_program_v2.trim().is_empty() {
                            return json!({
                                "ok": false,
                                "error": "One picture per copy isn't available on this network yet."
                            });
                        }
                        if !per_copy_ready {
                            return json!({ "ok": false, "error": PER_COPY_HELPER_MESSAGE });
                        }
                        if arr.len() as u64 != copies {
                            return json!({
                                "ok": false,
                                "error": format!(
                                    "You chose {} pictures for {copies} copies. Choose one picture per copy.",
                                    arr.len()
                                )
                            });
                        }
                        if arr.len() > crate::artlist::MAX_ART_LIST_ENTRIES {
                            return json!({
                                "ok": false,
                                "error": format!(
                                    "One picture per copy works for up to {} copies.",
                                    crate::artlist::MAX_ART_LIST_ENTRIES
                                )
                            });
                        }
                        for v in arr {
                            match v.as_str().map(art::decode_local_path) {
                                Some(Ok(p)) => pictures.push(p),
                                Some(Err(e)) => return json!({ "ok": false, "error": e }),
                                None => {
                                    return json!({
                                        "ok": false,
                                        "error": "Each picture must be a file path."
                                    })
                                }
                            }
                        }
                    }
                    if pictures.is_empty() && picture_path.is_empty() && pasted_cid.is_empty() {
                        return json!({
                            "ok": false,
                            "error": "Choose a picture file or paste a cid:// address."
                        });
                    }
                    // New collections go on mint v2 when it is set and the helper can use it;
                    // otherwise on the network's mint, exactly as before 0.7.0.
                    let mint = if per_copy_ready {
                        cfg.mint_program_v2.trim().to_owned()
                    } else {
                        cfg.mint_program.trim().to_owned()
                    };
                    let norm_path = if pictures.is_empty() && !picture_path.is_empty() {
                        match art::decode_local_path(&picture_path) {
                            Ok(p) => p,
                            Err(e) => return json!({ "ok": false, "error": e }),
                        }
                    } else {
                        String::new()
                    };
                    let per_copy = !pictures.is_empty();
                    let p = PendingCreateState {
                        name,
                        copies,
                        picture_path: norm_path,
                        pasted_cid: if per_copy { String::new() } else { pasted_cid },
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
                        funds_target: None,
                        mint_program: Some(mint),
                        pictures,
                        picture_uris: BTreeMap::new(),
                        ..PendingCreateState::default()
                    };
                    match CollectionsLocalState::start_pending_create(&self.data_dir, p.clone()) {
                        Ok(true) => {}
                        Ok(false) => {
                            return json!({
                                "ok": false,
                                "pending_create": true,
                                "error": collections::PENDING_CREATE_MESSAGE
                            })
                        }
                        Err(e) => return json!({ "ok": false, "error": e }),
                    }
                    p
                };
                // An unseen send of an earlier attempt is checked once more, then left to this
                // one, which reads the chain before it sends anything.
                if let Some(prev) = self.find_not_seen_for_op("collection_create") {
                    let _ = self.reconcile_not_seen(&prev.id, &cfg);
                }
                self.close_not_seen("collection_create", CREATE_TAKEN_OVER_WORDS);
                let id = new_job_id("col-create");
                let now = now_ms();
                let initial_words = match pending.step.as_str() {
                    "upload" if !pending.pictures.is_empty() => "Storing the pictures…",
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
                spawn_job(self, &id, move |store, id| {
                    run_collection_create_job(store, id, &cfg, helper_override.as_deref());
                });
                json!({ "ok": true, "job_id": id })
            }
            "prompt_claim" => {
                let running = {
                    let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
                    guard
                        .values()
                        .find(|j| j.op == "prompt_claim" && j.state == "running")
                        .cloned()
                };
                if let Some(running) = running {
                    // The same request asked twice joins its own claim.
                    return if running.result["asked"] == args {
                        json!({ "ok": true, "job_id": running.id })
                    } else {
                        json!({ "ok": false, "busy_job": running.id, "error": crate::mints::BUSY })
                    };
                }
                let random = crate::drawn::is_asked(&cfg, &args);
                let helper = helper_override.as_deref();
                if random && !crate::prover::helper_supports_draws(&self.data_dir, helper) {
                    return json!({ "ok": false, "error": crate::drawn::HELPER });
                }
                if !random && !crate::prover::helper_supports_prompts(&self.data_dir, helper) {
                    return json!({ "ok": false, "error": crate::mints::HELPER });
                }
                let id = new_job_id("mint");
                let now = now_ms();
                self.insert(JobRecord {
                    id: id.clone(),
                    op: "prompt_claim".to_owned(),
                    state: "running".to_owned(),
                    step: "checking".to_owned(),
                    words: if random {
                        "Checking the collection…".to_owned()
                    } else {
                        "Checking that these words are free…".to_owned()
                    },
                    tx: None,
                    block: None,
                    result: json!({ "asked": args }),
                    error: None,
                    started_ms: now,
                    updated_ms: now,
                });
                spawn_job(self, &id, move |store, id| {
                    let say = |step: &str, words: &str| set_step(store, id, step, words);
                    let helper = helper_override.as_deref();
                    let _first = wallet::ClaimFirst::new(&store.data_dir);
                    if random {
                        let (ok, words, answer, m) =
                            crate::drawn::claim(store, &cfg, helper, &args, say);
                        if !ok {
                            fail_job(store, id, words, json!({ "asked": args, "answer": answer }));
                            return;
                        }
                        store.update(id, |j| {
                            j.state = "done".to_owned();
                            j.step = "done".to_owned();
                            j.words = words;
                            j.tx = (!m.tx.is_empty()).then(|| m.tx.clone());
                            j.block = (m.block > 0).then_some(m.block);
                            j.result["answer"] = answer;
                        });
                        return;
                    }
                    match crate::mints::claim(store, &cfg, helper, &args, say) {
                        Ok((m, state)) => store.update(id, |j| {
                            j.state = "done".to_owned();
                            j.step = "done".to_owned();
                            j.words = crate::mints::done_words(&m, state);
                            j.tx = (!m.tx.is_empty()).then(|| m.tx.clone());
                            j.block = (m.block > 0).then_some(m.block);
                            j.result["answer"] = crate::mints::done_answer(&m, state);
                        }),
                        Err((words, answer)) => {
                            let asked = args.clone();
                            fail_job(
                                store,
                                id,
                                words,
                                json!({ "asked": asked, "answer": answer }),
                            );
                        }
                    }
                });
                json!({ "ok": true, "job_id": id })
            }
            "nft_send" => {
                let running = {
                    let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
                    guard
                        .values()
                        .find(|j| j.op == "nft_send" && j.state == "running")
                        .cloned()
                };
                if let Some(running) = running {
                    // The same send asked twice joins the running one.
                    return if running.result["holding"] == args["holding"]
                        && running.result["to"] == args["to"]
                    {
                        json!({ "ok": true, "job_id": running.id })
                    } else {
                        json!({ "ok": false, "busy_job": running.id, "error": crate::sends::BUSY })
                    };
                }
                if !crate::prover::helper_supports_send(&self.data_dir, helper_override.as_deref())
                {
                    return json!({ "ok": false, "error": crate::sends::HELPER });
                }
                let id = new_job_id("send");
                let now = now_ms();
                self.insert(JobRecord {
                    id: id.clone(),
                    op: "nft_send".to_owned(),
                    state: "running".to_owned(),
                    step: "checking".to_owned(),
                    words: "Checking the account…".to_owned(),
                    tx: None,
                    block: None,
                    result: json!({ "holding": args["holding"], "to": args["to"] }),
                    error: None,
                    started_ms: now,
                    updated_ms: now,
                });
                spawn_job(self, &id, move |store, id| {
                    let say = |step: &str, words: &str| set_step(store, id, step, words);
                    let _first = wallet::ClaimFirst::new(&store.data_dir);
                    match crate::sends::send(store, &cfg, helper_override.as_deref(), &args, say) {
                        Ok(s) => store.update(id, |j| {
                            let (state, words, _) =
                                crate::sends::saved_job_state(&store.data_dir, &s.copy.holding);
                            j.state = state.to_owned();
                            j.step = state.to_owned();
                            j.words = words;
                            j.tx = (!s.tx.is_empty()).then(|| s.tx.clone());
                            j.block = (s.block > 0).then_some(s.block);
                        }),
                        Err((code, words)) => {
                            let result = json!({
                                "holding": args["holding"], "to": args["to"], "code": code
                            });
                            fail_job(store, id, words, result);
                        }
                    }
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
                // The claim is a public send, simulated with RISC Zero's prover first (0.8.0):
                // refused without it, before an unseen claim is taken over, the faucet is asked
                // or a holding is made (skipped in RISC0_DEV_MODE=1). Following an unseen claim,
                // or finding it landed, sends nothing and needs no prover.
                let prover_ok = || has_prover(&self.data_dir, &cfg, helper_override.as_deref());
                let raw_cfg = args["config"].as_str().unwrap_or_default();
                let config_id = match parse_account_b58(raw_cfg) {
                    Ok(c) => c,
                    Err(e) => return json!({ "ok": false, "error": e }),
                };
                // An unseen claim of this collection is checked on chain first. It holds back a
                // new claim until `NOT_SEEN_CLAIM_HOLD` has passed and its saved holding reads
                // empty; the new claim then reuses that holding (run_collection_claim_job), so
                // the program refuses a second copy even if the old claim lands after all.
                if let Some(prev) = self.find_not_seen_claim(&config_id) {
                    let checked = self.reconcile_not_seen(&prev.id, &cfg).unwrap_or(prev);
                    if checked.state == "not_seen_yet" {
                        let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
                        match unseen_claim_gate(&checked, now_ms(), &cfg.nft_program, view) {
                            UnseenClaim::Hold => {
                                return json!({
                                    "ok": true,
                                    "job_id": checked.id,
                                    "reused_not_seen_yet": true
                                });
                            }
                            // Recorded now; the check below answers "you already hold it".
                            UnseenClaim::Landed => {
                                let _ = self.record_found_copy(&checked, view);
                            }
                            UnseenClaim::Release => {
                                if !prover_ok() {
                                    return prover_refusal(CLAIM_PROVER_WORDS);
                                }
                                self.update(&checked.id, |rec| {
                                    rec.state = "failed".to_owned();
                                    rec.step = "closed".to_owned();
                                    rec.error = Some(CLAIM_TAKEN_OVER_WORDS.to_owned());
                                    rec.words = CLAIM_TAKEN_OVER_WORDS.to_owned();
                                })
                            }
                        }
                    }
                }
                // The copy of this collection is being sent, or was (0.9.0): a new claim waits for
                // the first, and the second needs a yes of its own (`again`).
                let (being_sent, sent_before) =
                    crate::sends::claim_after_send(&self.data_dir, &cfg, &config_id);
                if being_sent {
                    return json!({ "ok": false, "error": crate::sends::CLAIM_WAITS });
                }
                let again = args["again"].as_str() == Some("true") || args["again"] == json!(true);
                let ask_again =
                    |words: String| json!({ "ok": false, "sent_before": true, "error": words });
                // One copy per collection per wallet, also when the room account pays its own fees.
                // The local record is checked on chain (0.7.1): a record of a claim that reverted
                // must not refuse every later claim, and a chain that can't be read never lets a
                // second paid claim through.
                if let Some(held) = CollectionsLocalState::load(&self.data_dir)
                    .copies
                    .iter()
                    .find(|c| c.config == config_id)
                    .cloned()
                {
                    let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
                    match recorded_copy_on_chain_with(&cfg.nft_program, &held, view) {
                        HeldOnChain::Held => {
                            return json!({
                                "ok": false,
                                "already_held": true,
                                "copy_number": held.copy_number,
                                "error": ALREADY_HELD_MESSAGE
                            });
                        }
                        HeldOnChain::Unknown(_) => {
                            return json!({ "ok": false, "error": HELD_CHECK_FAILED });
                        }
                        HeldOnChain::Gone if sent_before.is_some() && !again => {
                            return ask_again(sent_before.unwrap_or_default());
                        }
                        // Not on chain: the record is dropped and the claim goes ahead.
                        HeldOnChain::Gone if !prover_ok() => {
                            return prover_refusal(CLAIM_PROVER_WORDS);
                        }
                        HeldOnChain::Gone => {
                            let _ = CollectionsLocalState::update(&self.data_dir, |st| {
                                st.copies.retain(|c| {
                                    !(c.config == held.config && c.holding == held.holding)
                                });
                            });
                        }
                    }
                } else if let Some(words) = sent_before.filter(|_| !again) {
                    return ask_again(words);
                }
                if !prover_ok() {
                    return prover_refusal(CLAIM_PROVER_WORDS);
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
                spawn_job(self, &id, move |store, id| {
                    run_collection_claim_job(
                        store,
                        id,
                        &cfg,
                        helper_override.as_deref(),
                        &config_id,
                    );
                });
                json!({ "ok": true, "job_id": id })
            }
            "finisher_claim" => start_finisher_claim(self, &args, cfg, helper_override),
            other => json!({
                "ok": false,
                "error": format!(
                    "Unknown job operation '{other}'. Expected claim, enter, refresh, install, collection_create, collection_claim, nft_send, or finisher_claim."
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

/// What a finished room entry says. 0: entered, but the entry could not be read back yet.
pub(crate) fn room_words(number: u64) -> String {
    if number == 0 {
        "You're in the room.".to_owned()
    } else {
        format!("You're #{number} in the room.")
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
            j.words = room_words(num);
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
        &|_| {},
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
                j.words = room_words(number);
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
        let _ = store.reconcile_not_seen(&nid, cfg);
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

/// The prover download comes from this module's own network config only. An install request
/// can't point it at another file (before 0.7.1 a `tools` argument could replace the URL and
/// checksum, and the file went into the shared folder Names Wallet uses too).
fn resolve_install_tools(cfg: &NetworkConfig) -> ToolDownloads {
    cfg.tools.clone()
}

/// What an `install` job does (see `start_job`'s `install`).
pub struct InstallPlan {
    pub plat: PlatformTools,
    /// The helper inside the app package: its path and expected SHA-256.
    pub bundled: Option<(PathBuf, String)>,
    pub helper_only: bool,
    pub home: Option<PathBuf>,
    pub helper_override: Option<PathBuf>,
}

/// `bundled_helper: {path, sha256}` from the app, if it sent one.
fn parse_bundled_helper(args: &Value) -> Result<Option<(PathBuf, String)>, String> {
    let b = &args["bundled_helper"];
    if b.is_null() {
        return Ok(None);
    }
    let path = b["path"].as_str().unwrap_or_default().trim();
    let sha = b["sha256"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if path.is_empty() {
        return Err(NO_BUNDLED_HELPER.to_owned());
    }
    if !crate::config::is_valid_sha256(&sha) {
        return Err(
            "The helper inside this package has no valid checksum. Install the Logos Pioneers package again."
                .to_owned(),
        );
    }
    Ok(Some((PathBuf::from(path), sha)))
}

fn run_install_job(store: &JobStore, id: &str, plan: &InstallPlan) {
    let data_dir = store.data_dir.clone();
    let mut helper_result = Value::Null;
    if let Some((path, sha)) = &plan.bundled {
        store.update(id, |j| {
            j.step = "helper".to_owned();
            j.words = "Putting the Logos Pioneers helper in place…".to_owned();
        });
        match install_bundled_helper(&data_dir, path, sha) {
            Ok(v) => helper_result = v,
            Err(e) => {
                fail_job(store, id, e, Value::Null);
                return;
            }
        }
    }

    let mut prover_result = Value::Null;
    if !plan.helper_only {
        let Some(home) = plan.home.as_deref() else {
            fail_job(
                store,
                id,
                "Couldn't find your home folder, where the shared prover goes.".to_owned(),
                Value::Null,
            );
            return;
        };
        store.update(id, |j| {
            j.step = "prover".to_owned();
            j.words = "Checking the shared prover…".to_owned();
        });
        let helper = find_helper(&data_dir, plan.helper_override.as_deref());
        let how = match adopt_shared_r0vm(home, &data_dir, helper.as_deref()) {
            Ok(SharedProver::Kept) => "kept".to_owned(),
            Ok(SharedProver::Linked(to)) => format!("linked to {}", to.display()),
            Ok(SharedProver::Copied(from)) => format!("copied from {}", from.display()),
            Ok(SharedProver::NeedsDownload) => {
                store.update(id, |j| {
                    j.step = "downloading".to_owned();
                    j.words = "Downloading RISC Zero's prover (about 70 MB)…".to_owned();
                });
                if let Err(e) = run_prover_download(store, &shared_prover_dir(home), &plan.plat) {
                    fail_job(store, id, e, Value::Null);
                    return;
                }
                "downloaded".to_owned()
            }
            Err(e) => {
                fail_job(store, id, e, Value::Null);
                return;
            }
        };
        let shared = shared_r0vm_path(home);
        if !r0vm_version_ok(&shared) {
            fail_job(
                store,
                id,
                format!(
                    "The shared prover at {} didn't answer as r0vm 3.1.0 after installing.",
                    shared.display()
                ),
                Value::Null,
            );
            return;
        }
        prover_result = json!({ "path": shared.display().to_string(), "how": how });
    }

    if find_helper(&data_dir, plan.helper_override.as_deref()).is_none() {
        fail_job(
            store,
            id,
            NO_BUNDLED_HELPER.to_owned(),
            json!({ "prover": prover_result }),
        );
        return;
    }
    let updated =
        helper_result["installed"].as_bool() == Some(true) && helper_result["previous"].is_string();
    store.update(id, |j| {
        j.state = "done".to_owned();
        j.step = "done".to_owned();
        j.words = if plan.helper_only {
            "The helper is in place.".to_owned()
        } else if updated {
            "Proving tools updated.".to_owned()
        } else {
            "Proving tools installed.".to_owned()
        };
        j.result = json!({
            "bin_dir": bin_dir(&data_dir).display().to_string(),
            "helper": helper_result,
            "prover": prover_result
        });
        j.error = None;
    });
}

/// Downloads RISC Zero's `r0vm` archive into the shared folder with the embedded installer (the
/// helper URLs are left empty: the helper comes inside the package).
fn run_prover_download(store: &JobStore, dir: &Path, plat: &PlatformTools) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let script_path = store
        .data_dir
        .join(format!(".install-{}.sh", new_job_id("prover")));
    write_private_atomic(&script_path, INSTALLER_SCRIPT.as_bytes())?;
    let (url_key, sha_key) = match current_platform_key() {
        Some("darwin-arm64") => (
            "PIONEERS_PROVER_URL_DARWIN_ARM64",
            "PIONEERS_PROVER_SHA256_DARWIN_ARM64",
        ),
        _ => (
            "PIONEERS_PROVER_URL_LINUX_X86_64",
            "PIONEERS_PROVER_SHA256_LINUX_X86_64",
        ),
    };
    let mut cmd = Command::new("/bin/sh");
    cmd.arg(&script_path)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("PIONEERS_INSTALL_DIR", dir)
        .env(url_key, &plat.prover_url)
        .env(sha_key, &plat.prover_sha256)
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
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            Err(if err.is_empty() {
                "The prover installer stopped before finishing.".to_owned()
            } else {
                err
            })
        }
        Err(e) => Err(format!("Could not run the prover installer: {e}")),
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// How long a collection step waits for the faucet's test LEZ to show in the room account.
pub const FAUCET_FUNDS_WAIT: Duration = Duration::from_secs(180);
pub const FUNDS_NOT_ARRIVED_CREATE: &str =
    "The test LEZ hasn't arrived yet. Press Resume in a minute.";
pub const FUNDS_NOT_ARRIVED_CLAIM: &str =
    "The test LEZ for this claim hasn't arrived yet. Claim again in a minute.";
/// How long a claim the faucet refused with 409 ("already paid") waits for that payout.
pub const CLAIM_REFUSED_WAIT: Duration = Duration::from_secs(30);

/// A claim the faucet won't pay for again (409) while the account holds too little for it.
pub fn claim_already_paid_words(balance: Option<u128>, need: u128) -> String {
    match balance {
        Some(b) if b < need => format!(
            "The faucet already paid this account for this collection, so it won't pay again. Your Pioneers account holds {} and a claim needs up to {}. Add {} more, then claim again.",
            lez_words(b),
            lez_words(need),
            lez_words(need - b)
        ),
        _ => FUNDS_NOT_ARRIVED_CLAIM.to_owned(),
    }
}

pub const COLLECTION_BUSY_MESSAGE: &str =
    "Another collection step is still running. Wait for it to finish.";

/// Waits until `actor` holds at least `min_balance`. Only the balance counts: LEZ includes failed
/// transactions in blocks, so "the faucet tx is in a block" does not mean the funds arrived.
pub fn wait_for_balance_with<B, S>(
    min_balance: u128,
    limit: Duration,
    step: Duration,
    mut read_balance: B,
    mut sleep_fn: S,
) -> bool
where
    B: FnMut() -> Option<u128>,
    S: FnMut(Duration),
{
    let mut waited = Duration::ZERO;
    loop {
        if read_balance().is_some_and(|b| b >= min_balance) {
            return true;
        }
        if waited >= limit {
            return false;
        }
        sleep_fn(step);
        waited += step;
    }
}

fn wait_for_balance(rpc_url: &str, actor: &str, min_balance: u128) -> bool {
    wait_for_balance_with(
        min_balance,
        FAUCET_FUNDS_WAIT,
        Duration::from_millis(3000),
        || collections::read_native_balance(rpc_url, actor).ok(),
        std::thread::sleep,
    )
}

/// The "Your copies" record for a collection claim whose tx landed after the job stopped
/// waiting (`not_seen_yet`). The job saved the collection and holding before it sent.
pub(crate) fn late_claim_record(job: &JobRecord, tx: &str, block: u64) -> Option<HeldCopyRecord> {
    let r = &job.result;
    let config = r["config"].as_str()?.to_owned();
    let holding = r["holding"].as_str().filter(|h| !h.is_empty())?.to_owned();
    Some(HeldCopyRecord {
        config,
        definition: r["definition"].as_str().unwrap_or_default().to_owned(),
        name: r["name"].as_str().unwrap_or_default().to_owned(),
        uri: r["uri"].as_str().unwrap_or_default().to_owned(),
        holding,
        copy_number: 0,
        tx: tx.to_owned(),
        block,
        mint_program: r["mint_program"].as_str().unwrap_or_default().to_owned(),
        records_copies: r["records_copies"].as_bool().unwrap_or(false),
        ..Default::default()
    })
}

/// A claim interrupted when the app closed, after it saved its holding (it may have sent).
pub const CLAIM_STOPPED_WORDS: &str =
    "Stopped when the app closed. Claiming again checks the chain for this claim first and never makes a second copy.";
/// A claim cut off around its send that never reached the chain (0.8.3).
pub const CLAIM_NOT_LANDED_WORDS: &str = "The claim didn't go through. Press Claim to try again.";
/// Whether a collection claim saved that its send was due, before it (0.8.3).
fn claim_marked(job: &JobRecord) -> bool {
    job.op == "collection_claim" && job.result["sending_ms"].as_u64().is_some_and(|t| t > 0)
}
/// The collection itself may have gone out in an earlier attempt that was cut off (0.8.3).
pub const CREATE_MAYBE_SENT_WORDS: &str = "This collection may still be on its way. Give it a few minutes. If it doesn't show up, press Resume again.";
/// How long that is said for before Resume just goes on.
const CREATE_MAYBE_SENT_HOLD: Duration = Duration::from_secs(10 * 60);
/// An unseen create send that a newer attempt (Resume or a new create) or Discard took over.
pub const CREATE_TAKEN_OVER_WORDS: &str =
    "Not seen on chain. The next attempt checks the chain before it sends anything.";
/// An unseen claim that a new claim of the same collection took over, into the same holding.
pub const CLAIM_TAKEN_OVER_WORDS: &str =
    "Not seen on chain. A new claim took over, into the same account, so there can't be a second copy.";
/// The earlier attempt's holding could not be read.
pub const CLAIM_CHECK_FAILED: &str =
    "Couldn't check the chain for your earlier claim of this collection, so nothing was sent. Claim again in a minute.";

// ── Collections and the proving tools (0.8.0) ────────────────────────────────
// The helper simulates each public send with RISC Zero's prover (r0vm 3.1.0) before it goes out,
// so storing pictures, creating a collection and claiming a copy all need it. Without it every
// send failed with words that didn't name the tools (0.7.2's known limit).

/// A new collection is refused at once: the proving tools aren't in place; nothing was asked of
/// the faucet, saved or sent.
pub const CREATE_PROVER_WORDS: &str = "Logos Pioneers' proving tools aren't installed, so the collection can't be added. Nothing was paid or sent. Install them, then press Add collection in Logos Pioneers → Collections.";
/// Resume of an unfinished collection that paid for nothing yet, refused the same way.
pub const RESUME_PROVER_WORDS: &str = "Logos Pioneers' proving tools aren't installed, so the collection can't be added. Nothing was paid or sent. Install them, then press Resume in Logos Pioneers → Collections.";
/// Resume of an unfinished collection that may have paid for something (its test LEZ, a picture,
/// the picture list or the collection itself), refused the same way: all of it is kept.
pub const RESUME_PROVER_PAID_WORDS: &str = "Logos Pioneers' proving tools aren't installed, so the collection can't be finished. Install them, then press Resume in Logos Pioneers → Collections: what was paid is kept, so nothing is paid twice.";
/// A picture, the picture list or the collection could not be sent because the helper's prover
/// is missing or another version (a backstop: the start checks first). The create is kept.
pub const CREATE_SEND_PROVER_WORDS: &str = "Logos Pioneers' proving tools are missing or out of date, so the collection can't be finished. Install them, then press Resume in Logos Pioneers → Collections: what was paid is kept, so nothing is paid twice.";
/// A claim is refused at once: nothing was asked of the faucet or sent.
pub const CLAIM_PROVER_WORDS: &str = "Logos Pioneers' proving tools aren't installed, so the copy can't be claimed. Nothing was sent. Install them, then press Claim in Logos Pioneers → Collections.";
/// The claim could not be sent for the same reason (a backstop). Its holding is kept, so the next
/// claim checks it first.
pub const CLAIM_SEND_PROVER_WORDS: &str = "Logos Pioneers' proving tools are missing or out of date, so the copy can't be claimed. Install them, then press Claim in Logos Pioneers → Collections: it checks the chain for this claim first and never makes a second copy.";

/// Whether an unfinished collection still sends something itself: until it is on chain (its
/// config is known) Resume may store pictures and create it; after that only the faucet lists it.
pub fn create_sends_left(p: &PendingCreateState) -> bool {
    p.config
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .is_empty()
}

/// Whether an unfinished collection may have paid for anything: the faucet was asked, or it got
/// past asking (a picture, the picture list or the collection may have been sent). When unsure,
/// yes.
pub fn create_paid_any(p: &PendingCreateState) -> bool {
    create_may_be_paid(p)
        || p.step.trim() != "faucet"
        || !p.piece_txs.is_empty()
        || !p.picture_uris.is_empty()
        || p.init_tx.is_some()
}

/// A start refused because the proving tools aren't in place (nothing was saved or sent).
fn prover_refusal(words: &str) -> Value {
    json!({
        "ok": false,
        "prover_missing": true,
        "helper_outdated": false,
        "error": words
    })
}

/// Ends a collection job whose helper send failed for want of the proving tools. Its result keeps
/// what the job saved (a claim's holding, so the next claim reuses it and can't pay twice) and
/// gains `prover_missing`, so the app reads the tools' state again.
fn fail_job_prover(store: &JobStore, id: &str, words: &str) {
    store.update(id, |j| {
        j.state = "failed".to_owned();
        j.step = "failed".to_owned();
        j.error = Some(words.to_owned());
        j.words = words.to_owned();
        if !j.result.is_object() {
            j.result = json!({});
        }
        j.result["prover_missing"] = json!(true);
    });
}

/// How long a claim that was sent but not seen yet holds back a new claim of the same
/// collection (the app's own wait gives up after the same time).
pub const NOT_SEEN_CLAIM_HOLD: Duration = Duration::from_secs(15 * 60);
/// The same for an unseen claim saved without its holding (core 0.4.2 and older).
pub const NOT_SEEN_CLAIM_HOLD_NO_HOLDING: Duration = Duration::from_secs(24 * 60 * 60);
/// How far back `collections_state` looks for claims that may have landed late.
pub const LATE_CLAIM_LOOKBACK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

fn duration_ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// What to do with a `not_seen_yet` claim when a new claim of its collection is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnseenClaim {
    /// Keep waiting on it: return it instead of starting a new claim.
    Hold,
    /// Its holding has the copy: record it.
    Landed,
    /// Let a new claim start (it reuses the saved holding).
    Release,
}

/// An unseen claim holds back a new one until `NOT_SEEN_CLAIM_HOLD` has passed since it went
/// unseen AND its saved holding reads empty on chain; a holding with the copy means it landed.
/// A failed read or a holding with anything else keeps holding. One saved without a holding
/// (core 0.4.2 and older) waits `NOT_SEEN_CLAIM_HOLD_NO_HOLDING`.
pub fn unseen_claim_gate<F>(job: &JobRecord, now: u64, nft_program: &str, view: F) -> UnseenClaim
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let age = now.saturating_sub(job.updated_ms);
    let Some(holding) = job.result["holding"].as_str().filter(|h| !h.is_empty()) else {
        return if age >= duration_ms(NOT_SEEN_CLAIM_HOLD_NO_HOLDING) {
            UnseenClaim::Release
        } else {
            UnseenClaim::Hold
        };
    };
    let definition = job.result["definition"].as_str().unwrap_or_default();
    match collections::check_claim_holding_with(nft_program, holding, definition, view) {
        Ok(collections::HoldingCheck::OwnsCopy) => UnseenClaim::Landed,
        Ok(collections::HoldingCheck::Empty) if age >= duration_ms(NOT_SEEN_CLAIM_HOLD) => {
            UnseenClaim::Release
        }
        _ => UnseenClaim::Hold,
    }
}

/// What earlier claims of a collection left on chain.
#[derive(Debug, Clone, PartialEq)]
pub enum EarlierClaim {
    /// No earlier claim saved a holding.
    None,
    /// None landed; the newest empty holding, for the new claim to reuse.
    Reuse(String),
    /// This attempt's holding has the copy.
    Landed(JobRecord),
    /// A holding could not be read (nothing is sent then).
    Unreadable(String),
}

/// Checks the holdings of `attempts` (newest first, as `claim_attempts` gives them) for a copy
/// of `definition`. A holding that holds something else is never reused.
pub fn earlier_claim_outcome<F>(
    attempts: &[JobRecord],
    nft_program: &str,
    definition: &str,
    mut view: F,
) -> EarlierClaim
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let mut reuse = None;
    for attempt in attempts {
        let holding = attempt.result["holding"].as_str().unwrap_or_default();
        if holding.is_empty() {
            continue;
        }
        match collections::check_claim_holding_with(nft_program, holding, definition, &mut view) {
            Ok(collections::HoldingCheck::OwnsCopy) => {
                return EarlierClaim::Landed(attempt.clone())
            }
            Ok(collections::HoldingCheck::Empty) => {
                if reuse.is_none() {
                    reuse = Some(holding.to_owned());
                }
            }
            Ok(collections::HoldingCheck::Other) => {}
            Err(e) => return EarlierClaim::Unreadable(e),
        }
    }
    reuse.map_or(EarlierClaim::None, EarlierClaim::Reuse)
}

/// Mint v2 wrote the copy's number on chain in the claim's own transaction: read it if missing.
fn fill_copy_number_with<F>(copy: &mut HeldCopyRecord, view: F)
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    if copy.records_copies && copy.copy_number == 0 && !copy.mint_program.is_empty() {
        if let Some(n) = collections::read_copy_number_with(
            &copy.mint_program,
            &copy.config,
            &copy.holding,
            view,
        ) {
            copy.copy_number = n;
        }
    }
}

/// "You hold copy #3 of Orbit." (or "a copy" when the number isn't known).
pub fn held_copy_words(copy: &HeldCopyRecord) -> String {
    if copy.copy_number > 0 {
        format!("You hold copy #{} of {}.", copy.copy_number, copy.name)
    } else {
        format!("You hold a copy of {}.", copy.name)
    }
}

/// A create's saved amount (a decimal string), if any.
fn saved_amount(v: &Option<String>) -> Option<u128> {
    v.as_deref().and_then(|t| t.trim().parse::<u128>().ok())
}

/// Whether the faucet may already have paid for this create: its payout is saved, or an ask was
/// sent whose answer was lost (0.7.1).
pub fn create_may_be_paid(p: &crate::collections::PendingCreateState) -> bool {
    p.faucet_tx.is_some() || p.faucet_request.is_some()
}

/// Added when a create that may already be paid for stops before storing anything.
pub const CREATE_KEPT_WORDS: &str = "The test LEZ for this collection was already asked for, so it is kept: fix this and press Resume, or Discard it.";

/// The faucet's answer to a create ask was lost (no connection, a timeout, or an unreadable
/// reply): it may have paid, so the create is kept and Resume waits for the balance first.
pub const FAUCET_ANSWER_LOST: &str = "Could not get an answer from the faucet. Press Resume in a minute: it first checks whether the test LEZ arrived before it asks again.";

/// The faucet's collections listing (its prices) could not be read.
pub const FAUCET_LISTING_UNREADABLE: &str = "Could not reach the faucet to read its prices. Nothing was paid or sent. Press Resume in a minute.";

/// `faucet_tx` once Resume saw an ask's lost payout arrive (its tx hash is not known).
pub const FAUCET_TX_UNCONFIRMED: &str = "arrived_unconfirmed";

/// How many times a create reads the faucet's listing before it gives up, and the wait between.
pub const LISTING_TRIES: u32 = 3;
pub const LISTING_RETRY_DELAY: Duration = Duration::from_secs(3);

/// Ends a create job before anything was stored. A create the faucet may already have paid for
/// is kept so Resume can use that payout; one nobody paid for is cleared, as before (0.7.1).
fn fail_create_early(
    store: &JobStore,
    id: &str,
    pending: &crate::collections::PendingCreateState,
    words: String,
) {
    let words = if create_may_be_paid(pending) {
        format!("{words} {CREATE_KEPT_WORDS}")
    } else {
        let _ = CollectionsLocalState::set_pending_create(&store.data_dir, None);
        words
    };
    fail_job(store, id, words, Value::Null);
}

/// The create's prices from the faucet's listing, read up to `tries` times. None when no read
/// succeeded: an unreadable listing must not be taken for an old faucet's flat price (0.7.1).
pub fn create_pricing_with<F, S>(
    mut fetch: F,
    tries: u32,
    delay: Duration,
    mut sleep: S,
) -> Option<CreatePricing>
where
    F: FnMut() -> Value,
    S: FnMut(Duration),
{
    for attempt in 0..tries.max(1) {
        let listing = fetch();
        if listing["ok"].as_bool() == Some(true) {
            return Some(CreatePricing::from_listing(&listing));
        }
        if listing["bad_url"].as_bool() == Some(true) {
            return None;
        }
        if attempt + 1 < tries {
            sleep(delay);
        }
    }
    None
}

/// Whether a create's faucet payout has shown up in `balance`: it reached the payout's target
/// or what the create needs, or rose at all above the balance before the ask. The exact target
/// alone was missed when a fee was spent from the account in between (0.7.1).
pub fn create_funds_arrived(
    balance: u128,
    target: Option<u128>,
    need: Option<u128>,
    floor: Option<u128>,
) -> bool {
    target.is_some_and(|t| balance >= t)
        || need.is_some_and(|n| n > 0 && balance >= n)
        || floor.is_some_and(|f| balance > f)
}

/// Waits until `arrived(balance)`; returns whether it did and the last balance read.
pub fn wait_for_funds_with<A, B, S>(
    arrived: A,
    limit: Duration,
    step: Duration,
    mut read_balance: B,
    mut sleep_fn: S,
) -> (bool, Option<u128>)
where
    A: Fn(u128) -> bool,
    B: FnMut() -> Option<u128>,
    S: FnMut(Duration),
{
    let mut waited = Duration::ZERO;
    let mut last = None;
    loop {
        if let Some(b) = read_balance() {
            last = Some(b);
            if arrived(b) {
                return (true, last);
            }
        }
        if waited >= limit {
            return (false, last);
        }
        sleep_fn(step);
        waited += step;
    }
}

/// A create's payout has not shown up yet, with what the account holds and what it waits for.
pub fn funds_not_arrived_create_words(balance: Option<u128>, wanted: u128) -> String {
    match balance {
        Some(b) if wanted > b => format!(
            "The test LEZ hasn't arrived yet: your Pioneers account holds {} of the {} this needs. Press Resume in a minute.",
            lez_words(b),
            lez_words(wanted)
        ),
        _ => FUNDS_NOT_ARRIVED_CREATE.to_owned(),
    }
}

/// What a job says when its thread stopped on an internal error (a panic) (0.7.1).
pub const JOB_PANIC_WORDS: &str =
    "Something went wrong inside the app and this step stopped. Wait a minute, then try again.";

/// Runs a job's work on its own thread through [`run_job_guarded`].
fn spawn_job<F>(store: &JobStore, id: &str, work: F)
where
    F: FnOnce(&JobStore, &str) + Send + 'static,
{
    let store = store.clone();
    let id = id.to_owned();
    std::thread::spawn(move || run_job_guarded(&store, &id, work));
}

/// Runs a job's work and catches a panic in it: the job then ends `failed` with a plain line
/// instead of staying `running` (which blocked every later collection step until a restart).
/// A saved `pending_create` and any saved holding stay as they are, so Resume and Try again
/// still check the chain first (0.7.1).
pub(crate) fn run_job_guarded<F: FnOnce(&JobStore, &str)>(store: &JobStore, id: &str, work: F) {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(store, id)));
    if res.is_err() {
        store.update(id, |j| {
            if j.state == "running" {
                j.state = "failed".to_owned();
                j.step = "failed".to_owned();
                j.error = Some(JOB_PANIC_WORDS.to_owned());
                j.words = JOB_PANIC_WORDS.to_owned();
            }
        });
    }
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

/// Default per-byte create pricing, matching the faucet's defaults (tools/faucet).
pub const DEFAULT_CREATE_OVERHEAD: u128 = 6_000_000;
pub const DEFAULT_CREATE_PER_BYTE: u128 = 21;

/// What the faucet pays to create a collection: a flat amount, and (faucets from 0.6.3 on) an
/// amount that grows with the picture's stored size, since storing costs about 20 units a byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreatePricing {
    pub flat: u128,
    pub overhead: u128,
    pub per_byte: u128,
    pub max_stored: u64,
    /// The faucet offers per-byte pricing and reads `stored_bytes`.
    pub per_byte_offered: bool,
    /// Faucets from 0.7.0 on: what each picture of a one-picture-per-copy collection adds (its
    /// manifest and piece sends), besides its stored bytes. None: per-copy pictures not offered.
    pub per_picture: Option<u128>,
    /// How many pictures of a per-copy collection the faucet pays for; the creator pays the rest.
    pub max_paid_pictures: u64,
}

/// The faucet pays for up to this many pictures of a per-copy collection (decided 2026-12-21:
/// "faucet covers up to 100 items. more than that the user has to pay").
pub const DEFAULT_CREATE_MAX_PAID_PICTURES: u64 = 100;

/// What a one-picture-per-copy create costs and who pays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerCopyCost {
    pub pictures: u64,
    /// Pictures the faucet pays for: min(pictures, max_paid_pictures).
    pub paid_pictures: u64,
    /// Stored bytes the faucet pays for: those pictures plus the picture list.
    pub faucet_stored: u64,
    /// The faucet's payout.
    pub faucet_need: u128,
    /// What the creator's own account pays: pictures past `paid_pictures`.
    pub creator_share: u128,
}

impl CreatePricing {
    pub fn from_listing(listing: &Value) -> Self {
        let num = |k: &str| {
            listing
                .get(k)
                .and_then(Value::as_str)
                .and_then(|s| s.trim().parse::<u128>().ok())
        };
        let flat = num("create_amount")
            .filter(|&v| v > 0)
            .unwrap_or(DEFAULT_COLLECTION_CREATE_AMOUNT);
        match (
            num("create_overhead"),
            num("create_per_byte"),
            num("create_max_stored_bytes"),
        ) {
            (Some(overhead), Some(per_byte), Some(max)) if max > 0 => Self {
                flat,
                overhead,
                per_byte,
                max_stored: u64::try_from(max).unwrap_or(u64::MAX),
                per_byte_offered: true,
                per_picture: num("create_per_picture"),
                max_paid_pictures: num("create_max_paid_pictures")
                    .and_then(|v| u64::try_from(v).ok())
                    .unwrap_or(DEFAULT_CREATE_MAX_PAID_PICTURES),
            },
            _ => Self {
                flat,
                overhead: DEFAULT_CREATE_OVERHEAD,
                per_byte: DEFAULT_CREATE_PER_BYTE,
                max_stored: art::COLLECTION_LEGACY_STORED_BYTES,
                per_byte_offered: false,
                per_picture: None,
                max_paid_pictures: DEFAULT_CREATE_MAX_PAID_PICTURES,
            },
        }
    }

    /// Who pays for a per-copy collection whose pictures store `stored` bytes each (copy
    /// order). None when the faucet doesn't price per-copy pictures.
    pub fn per_copy_cost(&self, stored: &[u64]) -> Option<PerCopyCost> {
        let per_picture = self.per_picture?;
        let pictures = stored.len() as u64;
        let paid_pictures = pictures.min(self.max_paid_pictures);
        let paid_idx = usize::try_from(paid_pictures).unwrap_or(usize::MAX);
        let faucet_stored = stored
            .iter()
            .take(paid_idx)
            .fold(0u64, |a, &b| a.saturating_add(b))
            .saturating_add(crate::artlist::estimated_list_bytes(stored.len()));
        let faucet_need = self.flat.max(
            self.overhead
                .saturating_add(per_picture.saturating_mul(u128::from(paid_pictures)))
                .saturating_add(self.per_byte.saturating_mul(u128::from(faucet_stored))),
        );
        let creator_share = stored.iter().skip(paid_idx).fold(0u128, |a, &b| {
            a.saturating_add(per_picture)
                .saturating_add(self.per_byte.saturating_mul(u128::from(b)))
        });
        Some(PerCopyCost {
            pictures,
            paid_pictures,
            faucet_stored,
            faucet_need,
            creator_share,
        })
    }

    /// LEZ the room account needs to store a picture of `stored` bytes and create the collection.
    pub fn need(&self, stored: u64) -> u128 {
        self.flat.max(
            self.overhead
                .saturating_add(self.per_byte.saturating_mul(u128::from(stored))),
        )
    }

    /// Whether the faucet pays enough for a picture of `stored` bytes.
    pub fn faucet_covers(&self, stored: u64) -> bool {
        stored <= self.max_stored && (self.per_byte_offered || self.need(stored) <= self.flat)
    }
}

/// `15,000,000 LEZ`, as the app shows balances.
pub fn lez_words(amount: u128) -> String {
    let digits = amount.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 4);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.push_str(" LEZ");
    out
}

/// Refuses a per-copy create the creator's account can't pay for, before anything is spent.
/// `balance`: the room account now; the faucet adds `cost.faucet_need` unless the balance
/// already covers everything.
pub fn per_copy_shortfall(cost: &PerCopyCost, balance: u128) -> Option<String> {
    let total = cost.faucet_need.saturating_add(cost.creator_share);
    if cost.creator_share == 0 || balance >= total || balance >= cost.creator_share {
        return None;
    }
    Some(format!(
        "The faucet pays for {} pictures. Pictures {} to {} cost about {} from your Pioneers account, which holds {}. Add {} more, then press Add collection again.",
        cost.paid_pictures,
        cost.paid_pictures + 1,
        cost.pictures,
        lez_words(cost.creator_share),
        lez_words(balance),
        lez_words(cost.creator_share - balance)
    ))
}

fn kib_words(bytes: u64) -> String {
    if bytes >= 1024 * 1024 && bytes % (1024 * 1024) == 0 {
        format!("{} MiB", bytes / (1024 * 1024))
    } else {
        format!("{} KiB", bytes.div_ceil(1024))
    }
}

/// Folder holding the unfinished create's upload progress files (one per picture, the list, the
/// single picture). Removed when the create finishes or is discarded.
pub fn create_upload_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(collections::CREATE_UPLOAD_DIR)
}

/// The progress file for one upload of the unfinished create, or None when the helper is older
/// than 0.3.0 (it has no `--progress-file`).
fn create_progress_file(data_dir: &Path, helper_ready: bool, name: &str) -> Option<PathBuf> {
    if !helper_ready {
        return None;
    }
    let dir = create_upload_dir(data_dir);
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(name))
}

/// What the create still needs from the room account once the faucet has paid, if the account
/// holds less (one plain sentence). The faucet may pay less than this app worked out, for example
/// an older faucet that pays the flat amount; storing then would stop halfway through.
pub fn create_funds_short(need: u128, balance: u128) -> Option<String> {
    (balance < need).then(|| {
        format!(
            "The faucet paid less than this collection costs to store. Your Pioneers account holds {} and needs about {}. Add {} more, then press Resume.",
            lez_words(balance),
            lez_words(need),
            lez_words(need - balance)
        )
    })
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
    let local = CollectionsLocalState::load(&store.data_dir);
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
                let _ = CollectionsLocalState::set_pending_create(
                    &store.data_dir,
                    Some(pending.clone()),
                );
            }
            Err(e) => {
                fail_create_early(store, id, &pending, e);
                return;
            }
        }
    }

    let mut mint = pending
        .mint_program
        .clone()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| cfg.mint_program.trim().to_owned());
    let per_copy = !pending.pictures.is_empty();
    let helper_ready = helper_supports_per_copy(&store.data_dir, helper_override);
    if per_copy && !helper_ready {
        fail_job(store, id, PER_COPY_HELPER_MESSAGE.to_owned(), Value::Null);
        return;
    }

    // Validate local picture file(s) BEFORE asking the faucet (fail fast before spending).
    let mut stored_bytes: u64 = 0;
    let mut picture_stored: Vec<u64> = Vec::new();
    if per_copy && pending.faucet_tx.is_none() {
        let n = pending.pictures.len();
        for (i, path) in pending.pictures.clone().iter().enumerate() {
            store.update(id, |j| {
                j.step = "checking".to_owned();
                j.words = format!("Checking picture {} of {n}…", i + 1);
            });
            let label = Path::new(path)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            let refused = match wallet::prepare_picture_helper(
                &store.data_dir,
                cfg,
                helper_override,
                path,
            ) {
                Ok(info) => {
                    let st = info["stored_size"].as_u64().unwrap_or(0);
                    picture_stored.push(st);
                    (st > crate::artlist::MAX_PER_COPY_PICTURE_STORED_BYTES).then(|| {
                        format!(
                            "Picture {} ({label}) is {} stored; with one picture per copy each can be at most {}.",
                            i + 1,
                            kib_words(st),
                            kib_words(crate::artlist::MAX_PER_COPY_PICTURE_STORED_BYTES)
                        )
                    })
                }
                Err(e) => Some(format!("Picture {} ({label}): {}", i + 1, e.message())),
            };
            if let Some(words) = refused {
                fail_create_early(store, id, &pending, words);
                return;
            }
        }
    } else if pending.faucet_tx.is_none()
        && pending.uri.is_none()
        && !pending.picture_path.is_empty()
    {
        // The size only prices the faucet ask: once the payout is saved it is not checked again,
        // and a picture that went missing fails at its upload with the create kept (0.7.1).
        match wallet::prepare_picture_helper(
            &store.data_dir,
            cfg,
            helper_override,
            &pending.picture_path,
        ) {
            Ok(info) => stored_bytes = info["stored_size"].as_u64().unwrap_or(0),
            Err(e) => {
                let label = Path::new(&pending.picture_path)
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_else(|| pending.picture_path.clone());
                let words = format!("The picture ({label}): {}", e.message());
                fail_create_early(store, id, &pending, words);
                return;
            }
        }
    }

    // A faucet payout that had not shown up when the last attempt stopped, or an ask whose answer
    // was lost: wait for the balance first, and never ask again while the payout may still come.
    let target = saved_amount(&pending.funds_target);
    let saved_need = saved_amount(&pending.funds_need);
    let floor = saved_amount(&pending.funds_floor);
    let asked_unknown = pending.faucet_tx.is_none()
        && pending.faucet_request.is_some()
        && (floor.is_some() || saved_need.is_some());
    if target.is_some() || asked_unknown {
        store.update(id, |j| {
            j.step = "waiting".to_owned();
            j.words = "Waiting for the test LEZ…".to_owned();
        });
        let (arrived, balance) = wait_for_funds_with(
            |b| create_funds_arrived(b, target, saved_need, floor),
            FAUCET_FUNDS_WAIT,
            Duration::from_millis(3000),
            || collections::read_native_balance(&cfg.rpc, &room_actor).ok(),
            std::thread::sleep,
        );
        if arrived {
            if pending.faucet_tx.is_none() {
                pending.faucet_tx = Some(FAUCET_TX_UNCONFIRMED.to_owned());
                pending.step = if pending.uri.is_some() {
                    "init".to_owned()
                } else {
                    "upload".to_owned()
                };
            }
            pending.funds_target = None;
            pending.funds_floor = None;
            let short = saved_need.and_then(|n| create_funds_short(n, balance.unwrap_or(0)));
            if let (Some(words), Some(n)) = (short, saved_need) {
                pending.funds_target = Some(n.to_string());
                let _ = CollectionsLocalState::set_pending_create(
                    &store.data_dir,
                    Some(pending.clone()),
                );
                fail_job(store, id, words, Value::Null);
                return;
            }
            let _ =
                CollectionsLocalState::set_pending_create(&store.data_dir, Some(pending.clone()));
        } else if !asked_unknown {
            let wanted = match (target, saved_need) {
                (Some(t), Some(n)) => t.min(n),
                (t, n) => t.or(n).unwrap_or(0),
            };
            fail_job(
                store,
                id,
                funds_not_arrived_create_words(balance, wanted),
                Value::Null,
            );
            return;
        }
        // An ask whose answer was lost and no payout showed up: ask again below, same request id.
    }

    // Step 1: Faucet payout for creation (skipped if room account already has create_amount).
    if pending.faucet_tx.is_none() {
        // A listing that can't be read is not "an old faucet": stop, keep the create, and leave
        // the mint program alone (0.7.1).
        let Some(pricing) = create_pricing_with(
            || faucet::get_collections(&cfg.faucet_url),
            LISTING_TRIES,
            LISTING_RETRY_DELAY,
            std::thread::sleep,
        ) else {
            fail_job(store, id, FAUCET_LISTING_UNREADABLE.to_owned(), Value::Null);
            return;
        };
        // Mint v2 only when the faucet knows it (it prices one picture per copy and lists v2
        // collections). Nothing is on chain yet, so a one-picture collection can still move to
        // the network's mint; a per-copy one stops below ("can't pay for one picture per copy").
        if !per_copy
            && pricing.per_picture.is_none()
            && mint != cfg.mint_program.trim()
            && !cfg.mint_program.trim().is_empty()
        {
            mint = cfg.mint_program.trim().to_owned();
            pending.mint_program = Some(mint.clone());
            let _ =
                CollectionsLocalState::set_pending_create(&store.data_dir, Some(pending.clone()));
        }
        let mut need = pricing.need(stored_bytes);
        let mut faucet_stored = stored_bytes;
        let mut faucet_pictures: u64 = 0;
        if per_copy {
            let Some(cost) = pricing.per_copy_cost(&picture_stored) else {
                fail_create_early(
                    store,
                    id,
                    &pending,
                    "The faucet can't pay for one picture per copy yet.".to_owned(),
                );
                return;
            };
            let balance = collections::read_native_balance(&cfg.rpc, &room_actor).unwrap_or(0);
            if let Some(words) = per_copy_shortfall(&cost, balance) {
                fail_create_early(store, id, &pending, words);
                return;
            }
            need = cost.faucet_need.saturating_add(cost.creator_share);
            faucet_stored = cost.faucet_stored;
            faucet_pictures = cost.pictures;
        } else if !pricing.faucet_covers(stored_bytes) {
            let balance = collections::read_native_balance(&cfg.rpc, &room_actor).unwrap_or(0);
            if balance < need {
                let words = format!(
                    "That picture is {} stored; the faucet pays for pictures up to {}. Choose a smaller picture.",
                    kib_words(stored_bytes),
                    kib_words(pricing.max_stored)
                );
                fail_create_early(store, id, &pending, words);
                return;
            }
        }
        // Saved before the ask (0.7.1): its id (sent along, reused on every retry and Resume),
        // the balance before it and what the create needs, so a lost answer is waited out.
        if pending.faucet_request.is_none() {
            pending.faucet_request = Some(new_job_id("create-ask"));
        }
        let request_id = pending.faucet_request.clone().unwrap_or_default();
        pending.funds_need = Some(need.to_string());
        pending.funds_floor = collections::read_native_balance(&cfg.rpc, &room_actor)
            .ok()
            .map(|b| b.to_string());
        let _ = CollectionsLocalState::set_pending_create(&store.data_dir, Some(pending.clone()));
        let outcome = ensure_collection_funds(
            need,
            FAUCET_BUSY_RETRY_DELAY,
            FAUCET_BUSY_MAX_WAIT,
            "The faucet refused this creation request.",
            || collections::read_native_balance(&cfg.rpc, &room_actor).unwrap_or(0),
            || {
                store.update(id, |j| {
                    j.step = "faucet".to_owned();
                    j.words = "Asking the faucet…".to_owned();
                });
                faucet::post_create(
                    &cfg.faucet_url,
                    &room_actor,
                    faucet_stored,
                    faucet_pictures,
                    &request_id,
                )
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
                pending.funds_floor = None;
                pending.step = if pending.uri.is_some() {
                    "init".to_owned()
                } else {
                    "upload".to_owned()
                };
                let _ = CollectionsLocalState::set_pending_create(
                    &store.data_dir,
                    Some(pending.clone()),
                );
            }
            FaucetFundOutcome::Paid {
                tx: f_tx,
                amount: f_amt,
                balance_before: bal_before,
            } => {
                let target = bal_before.saturating_add(f_amt);
                pending.faucet_tx = Some(f_tx.clone());
                pending.funds_target = Some(target.to_string());
                pending.step = if pending.uri.is_some() {
                    "init".to_owned()
                } else {
                    "upload".to_owned()
                };
                let _ = CollectionsLocalState::set_pending_create(
                    &store.data_dir,
                    Some(pending.clone()),
                );

                // Not `j.tx`: that field means "the final operation's tx" to load/reconcile.
                store.update(id, |j| {
                    j.step = "waiting".to_owned();
                    j.words = "Waiting for the test LEZ…".to_owned();
                });
                let floor = saved_amount(&pending.funds_floor);
                let (arrived, seen) = wait_for_funds_with(
                    |b| create_funds_arrived(b, Some(target), Some(need), floor),
                    FAUCET_FUNDS_WAIT,
                    Duration::from_millis(3000),
                    || collections::read_native_balance(&cfg.rpc, &room_actor).ok(),
                    std::thread::sleep,
                );
                if !arrived {
                    fail_job(
                        store,
                        id,
                        funds_not_arrived_create_words(seen, target.min(need)),
                        Value::Null,
                    );
                    return;
                }
                // Before storing anything: does the account now cover the whole create?
                let balance = seen.unwrap_or(0);
                if let Some(words) = create_funds_short(need, balance) {
                    // Resume waits for this balance first, then carries on.
                    pending.funds_target = Some(need.to_string());
                    pending.funds_floor = None;
                    let _ = CollectionsLocalState::set_pending_create(
                        &store.data_dir,
                        Some(pending.clone()),
                    );
                    fail_job(store, id, words, Value::Null);
                    return;
                }
                pending.funds_target = None;
                pending.funds_floor = None;
                let _ = CollectionsLocalState::set_pending_create(
                    &store.data_dir,
                    Some(pending.clone()),
                );
            }
            FaucetFundOutcome::Failed { error, response } => {
                if faucet::outcome_unknown(&response) {
                    // It may have paid: keep the ask so Resume waits for the balance first.
                    fail_job(store, id, FAUCET_ANSWER_LOST.to_owned(), response);
                    return;
                }
                // A plain no from the faucet: nothing came for this ask (and the wait above saw
                // nothing arrive for an earlier one), so the create is cleared as before.
                let _ = CollectionsLocalState::set_pending_create(&store.data_dir, None);
                fail_job(store, id, error, response);
                return;
            }
        }
    }

    // Step 2 (one picture per copy): store each picture not stored yet, then the picture list.
    if per_copy && pending.uri.is_none() {
        let n = pending.pictures.len();
        for i in 0..n {
            let idx = u32::try_from(i).unwrap_or(u32::MAX);
            if pending.picture_uris.contains_key(&idx) {
                continue;
            }
            store.update(id, |j| {
                j.step = "upload".to_owned();
                j.words = format!("Storing picture {} of {n}…", i + 1);
            });
            let progress = create_progress_file(
                &store.data_dir,
                helper_ready,
                &format!("picture-{idx:05}.json"),
            );
            match wallet::chunk_upload(
                &store.data_dir,
                cfg,
                helper_override,
                &pending.pictures[i],
                None,
                false,
                progress.as_deref(),
            ) {
                Ok(up) => {
                    let Some(uri) = up["uri"].as_str().filter(|u| !u.is_empty()) else {
                        fail_job(
                            store,
                            id,
                            format!(
                                "Picture {} of {n} was stored but its address came back empty.",
                                i + 1
                            ),
                            Value::Null,
                        );
                        return;
                    };
                    pending.picture_uris.insert(idx, uri.to_owned());
                    let _ = CollectionsLocalState::set_pending_create(
                        &store.data_dir,
                        Some(pending.clone()),
                    );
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
                // The helper's prover is missing or another version (0.8.0 backstop).
                Err(e) if sounds_prover_missing(e.message()) => {
                    fail_job_prover(store, id, CREATE_SEND_PROVER_WORDS);
                    return;
                }
                Err(e) => {
                    fail_job(
                        store,
                        id,
                        format!("Picture {} of {n}: {}", i + 1, e.message()),
                        Value::Null,
                    );
                    return;
                }
            }
        }
        store.update(id, |j| {
            j.step = "upload".to_owned();
            j.words = "Storing the picture list…".to_owned();
        });
        let uris: Vec<String> = (0..n)
            .filter_map(|i| {
                pending
                    .picture_uris
                    .get(&u32::try_from(i).unwrap_or(u32::MAX))
                    .cloned()
            })
            .collect();
        let list_path = store.data_dir.join("collection-art-list.txt");
        let written = crate::artlist::build_art_list(&uris)
            .and_then(|text| write_private_atomic(&list_path, text.as_bytes()));
        if let Err(e) = written {
            fail_job(store, id, e, Value::Null);
            return;
        }
        let existing_json = if pending.piece_txs.is_empty() {
            None
        } else {
            serde_json::to_string(&pending.piece_txs).ok()
        };
        let progress = create_progress_file(&store.data_dir, helper_ready, "list.json");
        match wallet::chunk_upload(
            &store.data_dir,
            cfg,
            helper_override,
            &list_path.display().to_string(),
            existing_json.as_deref(),
            true,
            progress.as_deref(),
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
                let _ = CollectionsLocalState::set_pending_create(
                    &store.data_dir,
                    Some(pending.clone()),
                );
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
            Err(e) if sounds_prover_missing(e.message()) => {
                fail_job_prover(store, id, CREATE_SEND_PROVER_WORDS);
                return;
            }
            Err(e) => {
                fail_job(
                    store,
                    id,
                    format!("The picture list: {}", e.message()),
                    Value::Null,
                );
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
        let progress = create_progress_file(&store.data_dir, helper_ready, "picture.json");
        match wallet::chunk_upload(
            &store.data_dir,
            cfg,
            helper_override,
            &pending.picture_path,
            existing_json.as_deref(),
            false,
            progress.as_deref(),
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
                let _ = CollectionsLocalState::set_pending_create(
                    &store.data_dir,
                    Some(pending.clone()),
                );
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
            Err(e) if sounds_prover_missing(e.message()) => {
                fail_job_prover(store, id, CREATE_SEND_PROVER_WORDS);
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
    // The staging account and salt fix the collection's addresses. They are chosen and saved
    // BEFORE the init is sent, so a resume after a slow or unseen init can only ever finish this
    // collection (same addresses), never create a second one.
    if pending.config.is_none() {
        store.update(id, |j| {
            j.step = "init".to_owned();
            j.words = "Creating the collection…".to_owned();
        });
        if pending.staging.is_none() {
            match wallet::new_public_account(&store.data_dir, cfg, helper_override, Some(&mint)) {
                Ok(acct) => pending.staging = Some(acct),
                Err(e) => {
                    fail_job(store, id, e.message().to_owned(), Value::Null);
                    return;
                }
            }
        }
        if pending.salt.is_none() {
            let mut salt = [0u8; 32];
            if getrandom::getrandom(&mut salt).is_err() {
                fail_job(
                    store,
                    id,
                    "Could not make a random salt.".to_owned(),
                    Value::Null,
                );
                return;
            }
            pending.salt = Some(hex::encode(salt));
        }
        let _ = CollectionsLocalState::set_pending_create(&store.data_dir, Some(pending.clone()));
        match created_on_chain(cfg, &pending) {
            Ok(Some(found)) => {
                pending.config = Some(found.config);
                pending.definition = Some(found.definition);
                pending.master = Some(found.master);
                pending.step = "list".to_owned();
                let _ = CollectionsLocalState::set_pending_create(
                    &store.data_dir,
                    Some(pending.clone()),
                );
            }
            Ok(None) => {}
            Err(e) => {
                fail_job(store, id, e, Value::Null);
                return;
            }
        }
    }
    if pending.config.is_none() {
        // The chain doesn't have it yet, and an earlier send of it may still land: said once, and
        // the next Resume is the person's yes (0.8.3). The addresses are the same either way, so
        // a second send never makes a second collection.
        let earlier = std::mem::take(&mut pending.init_sent_ms);
        if earlier > 0 && now_ms().saturating_sub(earlier) < duration_ms(CREATE_MAYBE_SENT_HOLD) {
            let _ =
                CollectionsLocalState::set_pending_create(&store.data_dir, Some(pending.clone()));
            fail_job(store, id, CREATE_MAYBE_SENT_WORDS.to_owned(), Value::Null);
            return;
        }
        pending.init_sent_ms = now_ms();
        let _ = CollectionsLocalState::set_pending_create(&store.data_dir, Some(pending.clone()));
        let (made, sent) = wallet::collection_init(
            &store.data_dir,
            cfg,
            helper_override,
            &mint,
            &pending.name,
            pending.copies,
            &uri,
            pending.staging.as_deref(),
            pending.salt.as_deref(),
        );
        // Surely nothing is on its way: it never went out, or it ended in a block.
        if made.is_ok()
            || matches!(&made, Err(CliError::Failed(e)) if !sent || e.contains("REVERTED"))
        {
            pending.init_sent_ms = 0;
            let _ =
                CollectionsLocalState::set_pending_create(&store.data_dir, Some(pending.clone()));
        }
        match made {
            Ok(init) => {
                pending.config = init["config"].as_str().map(str::to_owned);
                pending.definition = init["definition"].as_str().map(str::to_owned);
                pending.master = init["master"].as_str().map(str::to_owned);
                pending.staging = init["staging"].as_str().map(str::to_owned);
                pending.salt = init["salt"].as_str().map(str::to_owned);
                pending.init_tx = init["tx"].as_str().map(str::to_owned);
                pending.step = "list".to_owned();
                let _ = CollectionsLocalState::set_pending_create(
                    &store.data_dir,
                    Some(pending.clone()),
                );
            }
            Err(CliError::NotSeenYet { hash, message }) => {
                if !hash.is_empty() {
                    pending.init_tx = Some(hash.clone());
                    let _ = CollectionsLocalState::set_pending_create(
                        &store.data_dir,
                        Some(pending.clone()),
                    );
                }
                store.update(id, |j| {
                    j.state = "not_seen_yet".to_owned();
                    j.step = "init".to_owned();
                    j.tx = (!hash.is_empty()).then_some(hash);
                    j.words = message;
                });
                return;
            }
            Err(e) if sounds_prover_missing(e.message()) => {
                fail_job_prover(store, id, CREATE_SEND_PROVER_WORDS);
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

    let _ = CollectionsLocalState::set_pending_create(&store.data_dir, None);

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
            "listed": true,
            "mint_program": mint,
            "records_copies": !cfg.mint_program_v2.trim().is_empty() && mint == cfg.mint_program_v2.trim(),
            "pictures": pending.pictures.len()
        });
        j.error = None;
    });
}

pub const ALREADY_HELD_MESSAGE: &str = "You already hold a copy of this collection.";
pub const HELD_CHECK_FAILED: &str =
    "Could not check your copy of this collection on chain. Nothing was sent. Try again in a minute.";

/// A recorded copy, checked on chain (0.7.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeldOnChain {
    /// Its holding owns a copy of the collection.
    Held,
    /// Its holding holds no copy of it (a late claim that reverted, or a copy given away).
    Gone,
    /// The chain could not be read.
    Unknown(String),
}

/// Whether a "Your copies" record is still a copy on chain. A record with no definition (an old
/// late-claim record) counts any owned NFT in its holding as the copy.
pub fn recorded_copy_on_chain_with<F>(
    nft_program: &str,
    rec: &HeldCopyRecord,
    view: F,
) -> HeldOnChain
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    match collections::check_claim_holding_with(nft_program, &rec.holding, &rec.definition, view) {
        Ok(collections::HoldingCheck::OwnsCopy) => HeldOnChain::Held,
        Ok(collections::HoldingCheck::Other) if rec.definition.is_empty() => HeldOnChain::Held,
        Ok(_) => HeldOnChain::Gone,
        Err(e) => HeldOnChain::Unknown(e),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedOnChain {
    pub config: String,
    pub definition: String,
    pub master: String,
}

/// With the staging account and salt saved, checks whether this collection's config already
/// exists on chain (an earlier init that landed late). `Ok(None)` = not created yet.
pub fn created_on_chain(
    cfg: &NetworkConfig,
    pending: &PendingCreateState,
) -> Result<Option<CreatedOnChain>, String> {
    created_on_chain_with(cfg, pending, |acct, prog| {
        collections::read_actor_state(&cfg.rpc, acct, prog)
    })
}

pub fn created_on_chain_with<F>(
    cfg: &NetworkConfig,
    pending: &PendingCreateState,
    mut read_state: F,
) -> Result<Option<CreatedOnChain>, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let (Some(staging), Some(salt_hex)) = (pending.staging.as_deref(), pending.salt.as_deref())
    else {
        return Ok(None);
    };
    let staging_b = parse_account_b58(staging).and_then(|s| {
        bs58::decode(&s)
            .into_vec()
            .map_err(|e| e.to_string())
            .and_then(|v| <[u8; 32]>::try_from(v).map_err(|_| "staging is not 32 bytes".to_owned()))
    })?;
    let salt_v = hex::decode(salt_hex.trim()).map_err(|e| format!("salt: {e}"))?;
    let salt: [u8; 32] = salt_v
        .try_into()
        .map_err(|_| "salt is not 32 bytes".to_owned())?;
    let mint = pending
        .mint_program
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| cfg.mint_program.trim());
    let config = collections::config_pda(mint, &salt, &staging_b)?;
    let raw = read_state(&config, mint).map_err(|e| {
        format!("Could not check the chain for this collection ({e}). Press Resume to try again.")
    })?;
    let Some(raw) = raw.filter(|b| !b.is_empty()) else {
        return Ok(None);
    };
    if collections::decode_mint_state(&raw)?.is_none() {
        return Ok(None);
    }
    Ok(Some(CreatedOnChain {
        definition: collections::definition_pda(mint, &salt, &staging_b)?,
        master: collections::master_pda(mint, &salt, &staging_b)?,
        config,
    }))
}

fn run_collection_claim_job(
    store: &JobStore,
    id: &str,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    config_id: &str,
) {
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
    let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    // 0.7.1: an earlier claim of this collection may have landed after the app stopped following
    // it (the app closed while it waited for its block, or a read after the send failed). Its
    // holding is checked first, before the faucet or a send, and an empty one is reused below:
    // the program refuses a second copy into one holding, so a retry can never claim twice.
    // An account a copy was sent away from is never claimed into again (0.9.0): the mint keeps
    // that copy's record under it, so a second claim there always fails and still pays.
    let mut attempts = store.claim_attempts(config_id, id);
    attempts.retain(|a| {
        let holding = a.result["holding"].as_str().unwrap_or_default();
        !crate::sends::gone_from(&store.data_dir, holding)
    });
    let reuse_holding =
        match earlier_claim_outcome(&attempts, &cfg.nft_program, &verified.definition, view) {
            EarlierClaim::None => None,
            EarlierClaim::Reuse(h) => Some(h),
            EarlierClaim::Landed(mut attempt) => {
                // The copy is recorded as the chain shows this collection now.
                for (key, value) in [
                    ("definition", json!(verified.definition)),
                    ("name", json!(verified.name)),
                    ("uri", json!(verified.uri)),
                    ("mint_program", json!(verified.mint_program)),
                    ("records_copies", json!(verified.records_copies)),
                ] {
                    attempt.result[key] = value;
                }
                match store.record_found_copy(&attempt, view) {
                    Some(copy) => finish_found_claim(store, id, &copy),
                    None => fail_job(store, id, CLAIM_CHECK_FAILED.to_owned(), Value::Null),
                }
                return;
            }
            EarlierClaim::Unreadable(e) => {
                fail_job(
                    store,
                    id,
                    format!("{CLAIM_CHECK_FAILED} ({e})"),
                    json!({ "config": config_id }),
                );
                return;
            }
        };
    // A collection with a minter (mint v3: Finisher NFTs) is printed by its minter only: refused
    // here, before the faucet is asked or anything is sent. Mint v4 (0.8.1: Completion NFTs)
    // takes a claim this app doesn't send, so its collections are never claimed here either.
    let mint_v4 = cfg.mint_program_v4.trim();
    if !verified.minter.is_empty() || (!mint_v4.is_empty() && verified.mint_program == mint_v4) {
        fail_job(
            store,
            id,
            collections::MINTER_COLLECTION_WORDS.to_owned(),
            json!({ "config": config_id }),
        );
        return;
    }
    if verified.sold_out {
        fail_job(
            store,
            id,
            "All copies are taken.".to_owned(),
            json!({ "status": 410, "config": config_id }),
        );
        return;
    }
    // A mint v2 collection records each copy's number: the claim needs helper 0.3.0. Refused
    // here, before the wallet or the faucet is touched.
    if verified.records_copies && !helper_supports_per_copy(&store.data_dir, helper_override) {
        fail_job(store, id, PER_COPY_HELPER_MESSAGE.to_owned(), Value::Null);
        return;
    }

    let accounts = match wallet::ensure_wallet(&store.data_dir, cfg, helper_override) {
        Ok(a) => a,
        Err(e) => {
            fail_job(store, id, e, Value::Null);
            return;
        }
    };
    let room_actor = accounts.public;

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
            tx: _,
            amount: f_amt,
            balance_before: bal_before,
        } => {
            // Not `j.tx`: that field means "the final operation's tx" to load/reconcile.
            store.update(id, |j| {
                j.step = "waiting".to_owned();
                j.words = "Waiting for the test LEZ…".to_owned();
            });
            if !wait_for_balance(&cfg.rpc, &room_actor, bal_before.saturating_add(f_amt)) {
                fail_job(store, id, FUNDS_NOT_ARRIVED_CLAIM.to_owned(), Value::Null);
                return;
            }
        }
        FaucetFundOutcome::Failed { error, response } => {
            if response["status"].as_u64() != Some(409) {
                fail_job(store, id, error, response);
                return;
            }
            // 409: the faucet already paid this account for this collection. That payout may
            // still be on its way: wait briefly. If the balance stays short, it came earlier
            // and was spent, so say so with how much to add (0.7.1), not "hasn't arrived".
            store.update(id, |j| {
                j.step = "waiting".to_owned();
                j.words = "Waiting for the test LEZ…".to_owned();
            });
            let (arrived, balance) = wait_for_funds_with(
                |b| b >= claim_amount,
                CLAIM_REFUSED_WAIT,
                Duration::from_millis(3000),
                || collections::read_native_balance(&cfg.rpc, &room_actor).ok(),
                std::thread::sleep,
            );
            if !arrived {
                fail_job(
                    store,
                    id,
                    claim_already_paid_words(balance, claim_amount),
                    response,
                );
                return;
            }
        }
    }

    // Step 3: Claim into the earlier attempt's holding (above) or a fresh unused public account,
    // chosen and saved before the send so a claim that lands late can still be recorded in
    // "Your copies".
    store.update(id, |j| {
        j.step = "claiming".to_owned();
        j.words = "Claiming…".to_owned();
    });
    let holding = match reuse_holding {
        Some(h) => h,
        None => match wallet::new_public_account(&store.data_dir, cfg, helper_override, None) {
            Ok(h) => h,
            Err(e) => {
                fail_job(store, id, e.message().to_owned(), Value::Null);
                return;
            }
        },
    };
    store.update(id, |j| {
        j.result = json!({
            "config": config_id,
            "definition": verified.definition,
            "name": verified.name,
            "uri": verified.uri,
            "holding": holding,
            "mint_program": verified.mint_program,
            "records_copies": verified.records_copies,
            // Saved before the send (0.8.3): cut off from here on, it may still land.
            "sending_ms": now_ms(),
            "holding_nonce": crate::mints::nonce_of(cfg, &holding)
        });
    });
    let (claimed, sent) = wallet::collection_claim(
        &store.data_dir,
        cfg,
        helper_override,
        &verified.mint_program,
        verified.records_copies,
        config_id,
        Some(&holding),
    );
    match claimed {
        Ok(res) => {
            let holding = res["holding"].as_str().unwrap_or_default().to_owned();
            // Mint v2: the number is the copy record's (the helper reads it). If the reply has
            // none, read the record; never guess, since a wrong number shows the wrong picture.
            let copy_number = match res["copy_number"].as_u64().filter(|n| *n > 0) {
                Some(n) => n,
                None if verified.records_copies => collections::read_copy_number_with(
                    &verified.mint_program,
                    config_id,
                    &holding,
                    |a, p| collections::read_actor_state(&cfg.rpc, a, p),
                )
                .unwrap_or(0),
                None => 1,
            };
            let tx = res["tx"].as_str().unwrap_or_default().to_owned();
            let block = res["block"].as_u64().unwrap_or(0);

            let rec = HeldCopyRecord {
                config: config_id.to_owned(),
                definition: verified.definition.clone(),
                name: verified.name.clone(),
                uri: verified.uri.clone(),
                holding: holding.clone(),
                copy_number,
                tx: tx.clone(),
                block,
                mint_program: verified.mint_program.clone(),
                records_copies: verified.records_copies,
                ..Default::default()
            };
            let _ = CollectionsLocalState::update(&store.data_dir, |st| st.record_copy(rec));

            let done_words = if copy_number > 0 {
                format!("You hold copy #{copy_number} of {}.", verified.name)
            } else {
                format!("You hold a copy of {}.", verified.name)
            };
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
                    "block": block,
                    "records_copies": verified.records_copies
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
            // The helper stops on any failed read, also after its claim landed: look at the
            // holding before calling it a failure.
            let landed = matches!(
                collections::check_claim_holding_with(
                    &cfg.nft_program,
                    &holding,
                    &verified.definition,
                    view
                ),
                Ok(collections::HoldingCheck::OwnsCopy)
            );
            match store
                .get(id)
                .filter(|_| landed)
                .and_then(|attempt| store.record_found_copy(&attempt, view))
            {
                Some(copy) => finish_found_claim(store, id, &copy),
                // The helper's prover is missing or another version (0.8.0 backstop): the saved
                // holding stays in the result, so the next claim checks and reuses it.
                None if sounds_prover_missing(e.message()) => {
                    fail_job_prover(store, id, CLAIM_SEND_PROVER_WORDS)
                }
                // It went out and its answer was lost (0.8.3): held like an unseen one.
                None if sent && !e.message().contains("REVERTED") => store.update(id, |j| {
                    j.state = "not_seen_yet".to_owned();
                    j.words = crate::mints::MAYBE_SENT.to_owned();
                }),
                None => fail_job(store, id, e.message().to_owned(), Value::Null),
            }
        }
    }
}

/// Ends claim job `id` as done with the copy an earlier attempt (or this one, after the helper
/// failed a read) put in its holding.
fn finish_found_claim(store: &JobStore, id: &str, copy: &HeldCopyRecord) {
    let words = held_copy_words(copy);
    store.update(id, |j| {
        j.state = "done".to_owned();
        j.step = "done".to_owned();
        j.tx = (!copy.tx.is_empty()).then(|| copy.tx.clone());
        j.block = (copy.block > 0).then_some(copy.block);
        j.words = words;
        j.result = json!({
            "config": copy.config,
            "definition": copy.definition,
            "name": copy.name,
            "uri": copy.uri,
            "holding": copy.holding,
            "copy_number": copy.copy_number,
            "tx": copy.tx,
            "block": copy.block,
            "mint_program": copy.mint_program,
            "records_copies": copy.records_copies,
            "found_on_chain": true
        });
        j.error = None;
    });
}

pub fn new_job_id(prefix: &str) -> String {
    let mut rnd = [0u8; 6];
    let _ = getrandom::getrandom(&mut rnd);
    format!("{prefix}-{}-{}", now_ms(), hex::encode(rnd))
}

// ── Finisher NFTs (0.7.2) ────────────────────────────────────────────────────

use crate::finisher::{self, FinisherClaim, FinisherLocalState, KindChoice, Plan, RefereeReply};
use crate::prover::{has_prover, helper_supports_pinned_claims, PINNED_HELPER_MESSAGE};

/// How often a sent holding is offered to the referee again when it says it can't see it yet.
const NO_HOLDING_RETRIES: usize = 3;
const NO_HOLDING_PAUSE: Duration = Duration::from_secs(5);
/// Reads made after a step failed, to tell what happened on chain: each is bounded whole.
const AFTER_STEP_READ: Duration = Duration::from_secs(15);
pub const FINISHER_OFF_WORDS: &str = "Finisher NFTs aren't on this network yet.";
pub const REPLAY_GONE_WORDS: &str =
    "The run record for this claim is gone. Finish the game again in LNS Browser and claim from the finish screen.";
pub const COLLECTION_CHECK_WORDS: &str =
    "The Finisher collection could not be checked on chain just now. Try again in a minute.";
pub const COMPLETION_CHECK_WORDS: &str =
    "The Completion collection could not be checked on chain just now. Try again in a minute.";
pub const NEW_ACCOUNT_FAILED_WORDS: &str =
    "Could not make an account for your NFT just now. Nothing was paid for it. Try again in a minute.";
pub const UPLOAD_NO_ANSWER_WORDS: &str = "The network didn't answer while storing your run record. Press Try again in Logos Pioneers → Collections in a minute: what was sent is checked first, so nothing is paid twice.";
pub const UPLOAD_NOT_SEEN_WORDS: &str = "Your run record was sent but isn't in a block yet. Press Try again in a minute: what was stored is checked first, so nothing is paid twice.";
pub const UPLOAD_SHORT_WORDS: &str = "Your Pioneers account may not hold enough LEZ to store your run record. Get test LEZ, then press Try again: what was stored is kept, so nothing is paid twice.";
/// The helper refused before the first send (0.8.2): the account doesn't hold the reserve of
/// every send the claim still makes.
pub const UPLOAD_SHORT_UNPAID_WORDS: &str = "Your Pioneers account doesn't hold enough LEZ for this claim's sends, so none went out. Nothing was paid. Get test LEZ, then press Try again in Logos Pioneers → Collections.";
pub const UPLOAD_FAILED_WORDS: &str = "Could not store your run record just now. Press Try again in a minute: what was sent is checked first, so nothing is paid twice.";
pub const UPLOAD_NO_ADDRESS_WORDS: &str = "Storing your run record gave no address. Press Try again in a minute: what was sent is checked first, so nothing is paid twice.";
/// The network stopped answering and nothing was sent (0.7.2).
pub const HOLDING_NO_ANSWER_UNPAID_WORDS: &str =
    "The network didn't answer while opening your NFT holding. Nothing was paid for it. Try again.";
/// The network stopped answering after the holding's transaction may have gone out.
pub const HOLDING_NO_ANSWER_MAYBE_WORDS: &str = "The network didn't answer while opening your NFT holding. It may still go through: press Try again in a minute. The holding is checked first, so it is never paid for twice.";
/// Logos Pioneers was closed while the holding was being opened (0.8.3).
pub const HOLDING_CUT_WORDS: &str = "Logos Pioneers closed while opening your NFT holding. It may still go through: press Try again in a minute. The holding is checked first, so it is never paid for twice.";
pub const HOLDING_NOT_SEEN_WORDS: &str = "Opening your NFT holding was sent but isn't in a block yet. Press Try again in a minute: it is checked first, so nothing is paid twice.";
pub const HOLDING_SHORT_WORDS: &str = "Your Pioneers account may not hold enough LEZ to open your NFT holding. Nothing was paid for it. Get test LEZ, then press Try again.";
pub const HOLDING_SHORT_MAYBE_WORDS: &str = "Your Pioneers account may not hold enough LEZ to open your NFT holding. Get test LEZ, then press Try again: the holding is checked first, so it is never paid for twice.";
pub const HOLDING_FAILED_WORDS: &str =
    "Could not open your NFT holding. Nothing was paid for it. Try again in a minute.";
pub const HOLDING_FAILED_MAYBE_WORDS: &str = "Could not finish opening your NFT holding. Press Try again in a minute: the holding is checked first, so it is never paid for twice.";
/// How long each paid Finisher step may run before Logos Pioneers stops it (0.7.2: a helper
/// once waited 15 minutes on a sequencer that never answered). The helper itself gives up on a
/// sent transaction after `tx_wait` and says so with its hash, well before the step limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepLimits {
    /// Opening the NFT holding (one transaction).
    pub holding_open: Duration,
    /// Storing the run record: `upload_base` plus `upload_per_piece` for each 32 KiB.
    pub upload_base: Duration,
    pub upload_per_piece: Duration,
    /// The helper's wait for one sent transaction to show in a block (`GATE_CLI_WAIT_MS`).
    pub tx_wait: Duration,
}

impl Default for StepLimits {
    fn default() -> Self {
        // 0.8.1: on a busy testnet a sent transaction took a little over 3 minutes to reach a
        // block, so each of a claim's two sends stopped with "Press Try again". The helper now
        // keeps checking a sent transaction for 8 minutes by itself, and each step's limit is
        // above that.
        Self {
            holding_open: Duration::from_secs(12 * 60),
            upload_base: Duration::from_secs(10 * 60),
            upload_per_piece: Duration::from_secs(3 * 60),
            tx_wait: Duration::from_secs(8 * 60),
        }
    }
}

impl StepLimits {
    /// The limit for storing a run record of `bytes`.
    pub fn upload(&self, bytes: u64) -> Duration {
        let pieces = u32::try_from(1 + bytes / 32_768)
            .unwrap_or(u32::MAX)
            .min(64);
        self.upload_base + self.upload_per_piece * pieces
    }
}

impl JobStore {
    /// A Finisher claim still running (one at a time).
    pub fn running_finisher_job(&self) -> Option<JobRecord> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|j| j.state == "running" && j.op == "finisher_claim")
            .max_by_key(|j| j.updated_ms)
            .cloned()
    }

    /// The game of the running Finisher claim, if one runs.
    pub fn running_finisher_game(&self) -> Option<String> {
        self.running_finisher_job()
            .and_then(|j| j.result["game_id"].as_str().map(str::to_owned))
            .filter(|g| !g.is_empty())
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn step_limits(&self) -> StepLimits {
        self.limits
    }

    /// Changes the Finisher step limits (tests use short ones).
    pub fn set_step_limits(&mut self, limits: StepLimits) {
        self.limits = limits;
    }
}

fn save_claim(data_dir: &Path, game_id: &str, change: impl FnOnce(&mut FinisherClaim)) {
    let _ = FinisherLocalState::update_claim(data_dir, game_id, |slot| {
        if let Some(c) = slot.as_mut() {
            change(c);
        }
    });
}

fn load_claim(data_dir: &Path, game_id: &str) -> Option<FinisherClaim> {
    FinisherLocalState::load(data_dir).get(game_id).cloned()
}

fn normal_game_id(raw: &Value) -> String {
    raw.as_str().unwrap_or_default().trim().to_ascii_lowercase()
}

/// The run record's own `root` for a saved claim: saved since 0.7.2, else read from its file.
fn claim_replay_root(data_dir: &Path, c: &FinisherClaim) -> Option<String> {
    if !c.replay_root.is_empty() {
        return Some(c.replay_root.clone());
    }
    let text = std::fs::read_to_string(finisher::replay_path(data_dir, &c.game_id)).ok()?;
    let run: Value = serde_json::from_str(&text).ok()?;
    run["root"].as_str().map(str::to_owned)
}

/// A copy of `config` this wallet already holds ("Your copies"), with its number.
fn held_copy_of(data_dir: &Path, config: &str) -> Option<HeldCopyRecord> {
    if config.is_empty() {
        return None;
    }
    CollectionsLocalState::load(data_dir)
        .copies
        .into_iter()
        .find(|c| c.config == config)
}

/// Saves a game whose copy this wallet already holds as landed, without asking anyone.
/// `completion`: the copy is of the game's Completion collection (0.8.1).
fn record_held_as_landed(
    data_dir: &Path,
    game_id: &str,
    held: &HeldCopyRecord,
    title: &str,
    completion: bool,
) {
    let number = held.copy_number;
    // An accepted claim of another copy may give way below: its holding transaction stays with
    // its held copy (0.9.0).
    collections::keep_claim_holding_txs(data_dir);
    let words = finisher::refusal_words(
        "ALREADY_CLAIMED",
        "",
        Some(number).filter(|n| *n > 0),
        completion,
    );
    let _ = FinisherLocalState::update_claim(data_dir, game_id, |slot| {
        let c = slot.get_or_insert_with(|| FinisherClaim {
            game_id: game_id.to_owned(),
            ..Default::default()
        });
        // An accepted claim of another copy (0.8.2): the game's other NFT, or a Completion NFT of
        // a collection the game no longer lists. Its holding and collection are that copy's, so
        // this copy gets a record of its own; the other copy stays under "Your copies", and the
        // runs that earned an NFT are kept.
        if c.accepted() && (c.completion != completion || c.config != held.config) {
            *c = finisher::fresh_after_landed(c);
            c.collection_name = held.name.clone();
            c.uri = held.uri.clone();
        } else if c.completion != completion && !finisher::anything_started(c) {
            // A claim for the other NFT with nothing paid yet (0.8.1): its run didn't earn this
            // copy, so it isn't kept as the copy's run; the runs that earned an NFT are.
            *c = FinisherClaim {
                game_id: c.game_id.clone(),
                name: c.name.clone(),
                title: c.title.clone(),
                earned_runs: std::mem::take(&mut c.earned_runs),
                ..Default::default()
            };
        }
        c.state = finisher::STATE_LANDED.to_owned();
        c.completion = completion;
        if number > 0 {
            c.number = number;
        }
        if c.holding.is_empty() {
            c.holding = held.holding.clone();
        }
        c.config = held.config.clone();
        c.definition = held.definition.clone();
        c.mint_program = held.mint_program.clone();
        if !title.is_empty() {
            c.title = title.to_owned();
        }
        c.last_code = String::new();
        c.message = words.clone();
    });
}

/// Reads the referee's print on chain: `Some(number)` (0 = no copy record read) once the claim's
/// holding owns its copy of the collection, recorded then under "Your copies"; None before.
pub fn land_finisher_copy<F>(
    data_dir: &Path,
    cfg: &NetworkConfig,
    game_id: &str,
    mut view: F,
) -> Option<u64>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let c = load_claim(data_dir, game_id)?;
    if c.holding.is_empty() || c.definition.is_empty() || c.config.is_empty() {
        return None;
    }
    let raw = view(&c.holding, cfg.nft_program.trim()).ok()??;
    let copy = collections::decode_nft_copy(&raw).ok()??;
    if !copy.owned || copy.definition_id != c.definition {
        return None;
    }
    // The claim's own mint program, as its collection was checked (0.9.0: a Finisher collection
    // may be mint v4 too); a mint v4 record also keeps the referee's note (0.8.1).
    let mint = c
        .mint_program(&cfg.mint_program_v3, &cfg.mint_program_v4)
        .to_owned();
    let record = collections::read_copy_record_with(&mint, &c.config, &c.holding, &mut view);
    let number = record.as_ref().map(|(n, _)| *n).unwrap_or(0);
    let noted = !mint.is_empty() && mint == cfg.mint_program_v4.trim();
    let (note_hex, note_read) = match (&record, noted) {
        (Some((_, note)), true) => (hex::encode(note), true),
        _ => (String::new(), false),
    };
    let rec = HeldCopyRecord {
        config: c.config.clone(),
        definition: c.definition.clone(),
        name: if c.collection_name.is_empty() {
            c.shown_title()
        } else {
            c.collection_name.clone()
        },
        uri: c.uri.clone(),
        holding: c.holding.clone(),
        copy_number: number,
        tx: String::new(),
        block: 0,
        mint_program: mint,
        records_copies: true,
        note_hex,
        note_read,
        // Where the block it was printed in is looked for from (0.9.0).
        holding_tx: c.holding_tx.clone(),
        block_read: false,
    };
    let _ = CollectionsLocalState::update(data_dir, |st| st.record_copy(rec));
    collections::spawn_print_block_fill(data_dir, cfg);
    let title = c.shown_title();
    save_claim(data_dir, game_id, |c| {
        c.state = "landed".to_owned();
        if number > 0 {
            c.number = number;
        }
        c.last_code = String::new();
        c.message = finisher::accepted_words(&title, "landed", Some(c.number), c.completion);
    });
    Some(number)
}

/// Whether the claim's holding owns its copy on chain now (recorded as landed then, under "Your
/// copies"): one read of the holding, whatever the claim's saved state (0.7.2: a copy printed
/// after its claim was marked lost is found too).
fn copy_in_holding(data_dir: &Path, cfg: &NetworkConfig, game_id: &str) -> bool {
    let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    land_finisher_copy(data_dir, cfg, game_id, view).is_some()
}

/// Saves an accepted claim (and records the copy if it landed) and returns the plain line.
fn accept_claim(
    data_dir: &Path,
    cfg: &NetworkConfig,
    game_id: &str,
    state: &str,
    number: Option<u64>,
    referee_message: &str,
) -> (String, u64) {
    let title = load_claim(data_dir, game_id)
        .map(|c| c.shown_title())
        .unwrap_or_default();
    // "landed" is saved only once the copy is seen on chain (land_finisher_copy), so a print
    // the chain doesn't show yet is checked again on the next poll.
    let saved_state = if state == "landed" { "sent" } else { state };
    save_claim(data_dir, game_id, |c| {
        if c.state != "landed" {
            c.state = saved_state.to_owned();
        }
        if let Some(n) = number.filter(|n| *n > 0) {
            c.number = n;
        }
        c.submitted = true;
        c.last_code = String::new();
        c.lost_ms = 0;
        c.unreachable_ms = 0;
        c.message = finisher::accepted_words(&title, &c.state, Some(c.number), c.completion);
        c.note = if state == "landed" {
            String::new()
        } else {
            finisher::clean_text(referee_message, 300)
        };
    });
    if state == "landed" {
        let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
        let _ = land_finisher_copy(data_dir, cfg, game_id, view);
    }
    let c = load_claim(data_dir, game_id).unwrap_or_default();
    (c.message.clone(), c.number)
}

fn finish_finisher_job(store: &JobStore, id: &str, game_id: &str) {
    let c = load_claim(&store.data_dir, game_id).unwrap_or_default();
    store.update(id, |j| {
        j.state = "done".to_owned();
        j.step = "done".to_owned();
        j.words = c.message.clone();
        j.error = None;
        j.result = json!({
            "game_id": game_id,
            "state": c.state,
            "number": c.number,
            "replay_cid": c.replay_cid,
            "holding": c.holding,
            "config": c.config,
            "message": c.message,
            "answer": finisher::claim_answer(&c, &c.message)
        });
    });
}

fn fail_finisher_job(store: &JobStore, id: &str, game_id: &str, code: &str, words: String) {
    save_claim(&store.data_dir, game_id, |c| {
        c.last_code = code.to_owned();
        c.message = words.clone();
    });
    let c = load_claim(&store.data_dir, game_id).unwrap_or_else(|| FinisherClaim {
        game_id: game_id.to_owned(),
        ..Default::default()
    });
    let answer = finisher::claim_answer(&c, &words);
    fail_job(
        store,
        id,
        words,
        json!({
            "game_id": game_id,
            "code": code,
            "replay_cid": c.replay_cid,
            "holding": c.holding,
            "can_retry": finisher::claim_view(&c)["can_retry"],
            "answer": answer
        }),
    );
}

/// A start refused before anything was started: `{ok: false, error, answer}`.
fn refuse_start(words: &str) -> Value {
    json!({ "ok": false, "error": words, "answer": finisher::refused_answer(words) })
}

/// A start refused for `game_id`: the answer is still "working" (or the game's own state) when
/// anything was paid for that game's claim before (0.7.2).
fn refuse_start_for(data_dir: &Path, game_id: &str, words: &str) -> Value {
    let mut refused = refuse_start(words);
    if let Some(c) = load_claim(data_dir, game_id) {
        if c.accepted() {
            refused["answer"] = finisher::saved_answer(&c).unwrap_or(Value::Null);
        } else if finisher::anything_started(&c) {
            refused["answer"] = finisher::claim_answer(&c, words);
        }
    }
    refused
}

/// Whether a run handed over now finishes the earlier run's unconfirmed upload instead of being
/// stored itself ([`finisher::finishes_earlier_upload`], with that run's record still on disk).
/// The quote and the start decide it the same way.
fn finishes_earlier_upload(
    data_dir: &Path,
    saved: Option<&FinisherClaim>,
    req: &finisher::FinishRequest,
) -> bool {
    saved.is_some_and(|c| {
        finisher::finishes_earlier_upload(c, req) && finisher::stored_run_is(data_dir, c)
    })
}

/// The game's name as last known before its list is read: its saved claim's, else the
/// referee's last list (0.7.2: the sheet's headline names the game when it is known).
fn known_game_title(
    data_dir: &Path,
    saved: Option<&FinisherClaim>,
    game_id: &str,
) -> Option<String> {
    saved
        .map(|c| c.title.clone())
        .filter(|t| !t.is_empty())
        .or_else(|| {
            finisher::remembered_game_name(data_dir, game_id)
                .map(|(_, title)| title)
                .filter(|t| !t.is_empty())
        })
}

/// A saved claim the referee already accepted: `{ok: true, already, answer}`.
fn already_start(c: &FinisherClaim) -> Value {
    let view = finisher::claim_view(c);
    let words = if c.message.is_empty() {
        finisher::accepted_words(&c.shown_title(), &c.state, Some(c.number), c.completion)
    } else {
        c.message.clone()
    };
    json!({ "ok": true, "already": view, "answer": finisher::claim_answer(c, &words) })
}

/// `start("finisher_claim", {version, game_root, game_id, name, title, replay})` after the person
/// approved the sheet, or `{game_id, resume: "true"}` for Try again. The run record and the
/// claim are saved before the job starts. Every reply carries the `answer` for LNS Browser.
fn start_finisher_claim(
    store: &JobStore,
    args: &Value,
    cfg: NetworkConfig,
    helper_override: Option<PathBuf>,
) -> Value {
    if cfg.mint_program_v3.trim().is_empty() {
        return refuse_start(FINISHER_OFF_WORDS);
    }
    let asked_game = normal_game_id(&args["game_id"]);
    // One claim at a time; the same game asked again joins the running claim (0.7.2).
    if let Some(running) = store.running_finisher_job() {
        if !asked_game.is_empty() && normal_game_id(&running.result["game_id"]) == asked_game {
            let c = load_claim(&store.data_dir, &asked_game).unwrap_or_default();
            return json!({
                "ok": true,
                "job_id": running.id,
                "reused_running": true,
                "answer": finisher::answer(
                    true,
                    finisher::STATE_WORKING,
                    finisher::ALREADY_WORKING_WORDS,
                    &c.replay_cid,
                    c.number
                )
            });
        }
        let mut busy =
            refuse_start_for(&store.data_dir, &asked_game, finisher::ANOTHER_CLAIM_WORDS);
        busy["busy_job"] = json!(running.id);
        return busy;
    }
    // A game claim's sends go out with pinned fees and no simulation (0.8.2: no proving tools),
    // which only helper 0.3.3 does: an older one is never used for it.
    if !helper_supports_pinned_claims(&store.data_dir, helper_override.as_deref()) {
        return refuse_start_for(&store.data_dir, &asked_game, PINNED_HELPER_MESSAGE);
    }
    let resume = args["resume"].as_bool() == Some(true) || args["resume"].as_str() == Some("true");
    let game_id = if resume {
        let Some(c) = load_claim(&store.data_dir, &asked_game) else {
            return refuse_start("No Finisher claim is saved for this game.");
        };
        if c.accepted() {
            return already_start(&c);
        }
        if c.replay_cid.is_empty() && !finisher::replay_path(&store.data_dir, &asked_game).is_file()
        {
            return json!({
                "ok": false,
                "error": REPLAY_GONE_WORDS,
                "answer": finisher::claim_answer(&c, REPLAY_GONE_WORDS)
            });
        }
        asked_game
    } else {
        let req = match finisher::check_finish_params(args) {
            Ok(r) => r,
            Err(e) => return refuse_start_for(&store.data_dir, &asked_game, &e),
        };
        let mut saved = load_claim(&store.data_dir, &req.game_id);
        // The NFT the sheet offered (0.8.1: its quote said "completion" or "finisher"). The
        // start decides again from the same facts and starts only that one.
        let want_completion = args["nft"].as_str() == Some("completion");
        if want_completion && cfg.mint_program_v4.trim().is_empty() {
            return refuse_start_for(
                &store.data_dir,
                &req.game_id,
                finisher::COMPLETION_OFF_WORDS,
            );
        }
        // A holding opened (or maybe opened) for one NFT keeps the claim on it.
        if saved
            .as_ref()
            .is_some_and(|c| !c.accepted() && c.holding_bound() && c.completion != want_completion)
        {
            return refuse_start_for(&store.data_dir, &req.game_id, finisher::CLAIM_CHANGED_WORDS);
        }
        // A landed Finisher NFT and a new run without Continue: a new claim, for the Completion
        // NFT, keeping the runs that earned one (one run earns one NFT).
        // A landed Completion NFT of a collection the game no longer lists (0.8.2): a new
        // claim, for the game's NFTs as they are listed now; the old copy stays held.
        // A landed Finisher NFT of a collection the game no longer lists (0.9.0) too.
        if let Some(c) = saved.as_ref().filter(|c| c.accepted()) {
            let listed =
                finisher::remembered_collection(&store.data_dir, &req.game_id, c.completion);
            let moved = finisher::nft_moved(c, listed.as_deref());
            if !moved && !(want_completion && may_upgrade(&cfg, c, &req)) {
                return already_start(c);
            }
            // Its holding transaction stays with its held copy (0.9.0: where its print block
            // is looked for from), as the claim's place is taken.
            collections::keep_claim_holding_txs(&store.data_dir);
            saved = Some(finisher::fresh_after_landed(c));
        }
        match finisher::plan_claim(saved.as_ref(), &req) {
            Plan::Accepted(c) => return already_start(&c),
            // This run was spent (the referee refused it after it was paid for): not refused
            // again in LNS Browser's eyes, and never sent again.
            Plan::Spent(words) => {
                let mut spent = refuse_start(&words);
                if let Some(c) = saved.as_ref() {
                    spent["answer"] = finisher::claim_answer(c, &words);
                }
                return spent;
            }
            Plan::Claim { reuse_replay, .. } => {
                // An earlier run whose record was being stored, never confirmed, is finished
                // instead (0.7.2): its record and upload progress stay, so what it sent is
                // checked on chain and never paid for twice.
                let reuse_replay =
                    reuse_replay || finishes_earlier_upload(&store.data_dir, saved.as_ref(), &req);
                let stored_clean = saved
                    .as_ref()
                    .is_some_and(|c| finisher::stored_run_clean(&store.data_dir, c));
                match finisher::choose_kind(
                    want_completion,
                    saved.as_ref(),
                    &req,
                    reuse_replay,
                    stored_clean,
                ) {
                    KindChoice::Claim { completion, .. } if completion == want_completion => {}
                    KindChoice::Refuse(words) => {
                        return refuse_start_for(&store.data_dir, &req.game_id, &words)
                    }
                    _ => {
                        return refuse_start_for(
                            &store.data_dir,
                            &req.game_id,
                            finisher::CLAIM_CHANGED_WORDS,
                        )
                    }
                }
                if !reuse_replay {
                    // The same run handed over again keeps its upload's progress: what was sent
                    // is checked on chain, never paid twice (0.7.2).
                    let same_run = saved.as_ref().is_some_and(|c| {
                        c.replay_sha256 == req.replay_sha256
                            && finisher::root_key(&c.root) == finisher::root_key(&req.root)
                    });
                    let path = finisher::replay_path(&store.data_dir, &req.game_id);
                    if let Err(e) = write_private_atomic(&path, req.replay.as_bytes()) {
                        return refuse_start_for(
                            &store.data_dir,
                            &req.game_id,
                            &format!("Logos Pioneers could not save your run record ({e})."),
                        );
                    }
                    if !same_run {
                        let _ = std::fs::remove_file(finisher::upload_progress_path(
                            &store.data_dir,
                            &req.game_id,
                        ));
                    }
                }
                let mut claim = finisher::claim_for(saved.as_ref(), &req, reuse_replay);
                claim.completion = want_completion;
                // Named as the referee lists the game (the list the quote just read), never by
                // the asking app (0.7.2).
                if let Some((name, title)) =
                    finisher::remembered_game_name(&store.data_dir, &req.game_id)
                {
                    if !name.is_empty() {
                        claim.name = name;
                    }
                    if !title.is_empty() {
                        claim.title = title;
                    }
                }
                if let Err(e) =
                    FinisherLocalState::update_claim(&store.data_dir, &req.game_id, |slot| {
                        *slot = Some(claim)
                    })
                {
                    return refuse_start_for(
                        &store.data_dir,
                        &req.game_id,
                        &format!("Logos Pioneers could not save your claim ({e})."),
                    );
                }
            }
        }
        req.game_id
    };
    let id = new_job_id("finisher");
    let now = now_ms();
    store.insert(JobRecord {
        id: id.clone(),
        op: "finisher_claim".to_owned(),
        state: "running".to_owned(),
        step: "checking".to_owned(),
        words: "Checking the game with the referee…".to_owned(),
        tx: None,
        block: None,
        result: json!({ "game_id": game_id }),
        error: None,
        started_ms: now,
        updated_ms: now,
    });
    spawn_job(store, &id, move |store, id| {
        run_finisher_claim_job(store, id, &cfg, helper_override.as_deref(), &game_id);
    });
    json!({ "ok": true, "job_id": id })
}

fn set_step(store: &JobStore, id: &str, step: &str, words: &str) {
    store.update(id, |j| {
        j.step = step.to_owned();
        j.words = words.to_owned();
    });
}

/// A public account's nonce on chain, read within [`AFTER_STEP_READ`] (None: not readable).
fn read_nonce(rpc_url: &str, account: &str) -> Option<u64> {
    read_nonce_within(rpc_url, account, AFTER_STEP_READ)
}

/// [`read_nonce`] within `within`.
fn read_nonce_within(rpc_url: &str, account: &str, within: Duration) -> Option<u64> {
    if rpc_url.trim().is_empty() || account.is_empty() || within.is_zero() {
        return None;
    }
    let v = rpc::raw_rpc_call_within(rpc_url, "getAccount", json!([account]), within).ok()?;
    let n = &v["nonce"];
    n.as_u64()
        .or_else(|| n.as_str().and_then(|s| s.trim().parse().ok()))
}

/// The time the holding step has (0.7.2): one deadline for the new account, the wait for the
/// wallet, the send and the reads after it, with a little kept back for those reads.
struct HoldingStep {
    end: std::time::Instant,
    reserve: Duration,
}

impl HoldingStep {
    fn new(limits: StepLimits) -> Self {
        Self {
            end: std::time::Instant::now() + limits.holding_open,
            reserve: (limits.holding_open / 5).min(AFTER_STEP_READ),
        }
    }

    fn left(&self) -> Duration {
        self.end
            .saturating_duration_since(std::time::Instant::now())
    }

    /// For a helper run: what is left but the reads' share (zero: no time to start one).
    fn for_helper(&self) -> Duration {
        self.left().saturating_sub(self.reserve)
    }

    /// For one read before the send.
    fn for_read(&self) -> Duration {
        AFTER_STEP_READ.min(self.reserve).min(self.left())
    }
}

/// What the chain says after opening a holding did not end cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoldingAfter {
    /// The holding is open for this collection: the step worked.
    Open,
    /// Nothing went out: the helper never reached a send and the main account's nonce did not
    /// move.
    NothingPaid,
    /// It may have gone out (or the chain can't be read now).
    Unknown,
}

fn holding_after_failure(
    cfg: &NetworkConfig,
    definition: &str,
    holding: &str,
    payer: &str,
    nonce_before: Option<u64>,
    may_have_sent: bool,
) -> HoldingAfter {
    let nft = cfg.nft_program.trim();
    if let Ok(Some(raw)) = collections::read_actor_state(&cfg.rpc, holding, nft) {
        if let Ok(Some(copy)) = collections::decode_nft_copy(&raw) {
            if copy.definition_id == definition {
                return HoldingAfter::Open;
            }
        }
    }
    // "Nothing was paid" only with proof: the helper (one that announces its sends) never got
    // to a send, and the payer's nonce, read before and after, did not move.
    if may_have_sent {
        return HoldingAfter::Unknown;
    }
    match (nonce_before, read_nonce(&cfg.rpc, payer)) {
        (Some(a), Some(b)) if a == b => HoldingAfter::NothingPaid,
        _ => HoldingAfter::Unknown,
    }
}

/// Whether a helper's failure line says the account is short of LEZ.
fn sounds_short(raw: &str) -> bool {
    let l = raw.to_ascii_lowercase();
    l.contains("insufficient") || l.contains("not enough") || l.contains("balance too low")
}

/// Whether a helper's failure line says the chain could not be reached (nothing was sent).
fn sounds_unreachable(raw: &str) -> bool {
    let l = raw.to_ascii_lowercase();
    l.contains("nothing was sent")
        || l.contains("timeout")
        || l.contains("timed out")
        || l.contains("connection")
        || l.contains("could not reach")
}

/// Whether a helper's failure line says RISC Zero's prover could not run when a send was
/// simulated: not there ("No such file or directory") or another version than the helper's
/// (0.7.2: both seen live, and Try again could never work). RISC Zero's version message spans
/// several lines, and only the last line reaches here when it isn't on one line: "r0vm server
/// version: …". The Collections steps' backstop (0.8.0); a game claim's sends are no longer
/// simulated (0.8.2), so its words never ask for the tools.
pub(crate) fn sounds_prover_missing(raw: &str) -> bool {
    let l = raw.to_ascii_lowercase();
    (l.contains("failed to execute program")
        && (l.contains("no such file or directory") || l.contains("r0vm")))
        || l.contains("r0vm server version")
        || l.contains("r0vm server is not compatible")
}

/// The plain words for a holding-open that did not end cleanly (never the helper's own text).
/// None ask for the proving tools (0.8.2): the holding is opened without them.
pub(crate) fn holding_failure_words(e: &CliError, stopped: bool, after: HoldingAfter) -> String {
    let raw = e.message();
    if raw == wallet::HELPER_BUSY_WORDS {
        return wallet::HELPER_BUSY_WORDS.to_owned();
    }
    match after {
        HoldingAfter::NothingPaid if stopped || sounds_unreachable(raw) => {
            HOLDING_NO_ANSWER_UNPAID_WORDS.to_owned()
        }
        HoldingAfter::NothingPaid if sounds_short(raw) => HOLDING_SHORT_WORDS.to_owned(),
        HoldingAfter::NothingPaid => HOLDING_FAILED_WORDS.to_owned(),
        _ if stopped || sounds_unreachable(raw) => HOLDING_NO_ANSWER_MAYBE_WORDS.to_owned(),
        _ if sounds_short(raw) => HOLDING_SHORT_MAYBE_WORDS.to_owned(),
        _ => HOLDING_FAILED_MAYBE_WORDS.to_owned(),
    }
}

/// The plain words for a run record upload that did not end cleanly. None ask for the proving
/// tools (0.8.2): the run record is stored without them.
pub(crate) fn upload_failure_words(e: &CliError, stopped: bool) -> String {
    let raw = e.message();
    if raw == wallet::HELPER_BUSY_WORDS {
        wallet::HELPER_BUSY_WORDS.to_owned()
    } else if stopped || sounds_unreachable(raw) {
        UPLOAD_NO_ANSWER_WORDS.to_owned()
    } else if sounds_short(raw) {
        UPLOAD_SHORT_WORDS.to_owned()
    } else {
        UPLOAD_FAILED_WORDS.to_owned()
    }
}

fn run_finisher_claim_job(
    store: &JobStore,
    id: &str,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    game_id: &str,
) {
    let dir = store.data_dir.clone();
    let limits = store.limits;
    let fail = |code: &str, words: String| fail_finisher_job(store, id, game_id, code, words);
    let Some(claim) = load_claim(&dir, game_id) else {
        fail_job(
            store,
            id,
            "No Finisher claim is saved for this game.".to_owned(),
            json!({
                "game_id": game_id,
                "answer": finisher::refused_answer("No Finisher claim is saved for this game.")
            }),
        );
        return;
    };

    // The claim's NFT (0.8.1): its Completion one only for a run without Continue.
    let completion = claim.completion;
    if completion && cfg.mint_program_v4.trim().is_empty() {
        return fail("", finisher::COMPLETION_OFF_WORDS.to_owned());
    }
    if completion && !finisher::stored_run_clean(&dir, &claim) {
        return fail("", finisher::CONTINUE_WAITS_WORDS.to_owned());
    }

    // 1. The game (the referee's list) and its collection (on chain).
    let games = match finisher::get_games(&cfg.faucet_url, cfg.mint_program_v4.trim()) {
        Ok(g) => g,
        Err(_) => return fail("", finisher::GAMES_UNREACHABLE_WORDS.to_owned()),
    };
    finisher::remember_game_names(&dir, &games);
    // Not listed just now (a list read just after the referee restarted can be short): Try again
    // later. Only the referee's own refusal of the claim ends it for good (0.7.2).
    let Some(game) = games.into_iter().find(|g| g.game_id == game_id) else {
        return fail("", finisher::GAME_NOT_LISTED_WORDS.to_owned());
    };
    // A game that needs a newer Logos Pioneers (0.9.0): nothing is sent, Try again included.
    if game.needs_newer_app() {
        return fail("", finisher::UPDATE_TO_CLAIM_WORDS.to_owned());
    }
    // The run record's own root, exactly as the referee lists it, before anything is paid
    // (0.7.2). A run record already stored was checked before it was paid for.
    let replay_root = claim_replay_root(&dir, &claim);
    let root = match replay_root.as_deref() {
        Some(r) if claim.replay_cid.is_empty() => match game.replay_root_refusal(r) {
            None => r.to_owned(),
            Some(words) => return fail("", words.to_owned()),
        },
        Some(r) if game.lists_root_exactly(r) => r.to_owned(),
        _ => match game.knows_root(&claim.root) {
            Some(r) => r.to_owned(),
            None => return fail("", finisher::WRONG_ROOT_WORDS.to_owned()),
        },
    };
    // Not listed with its Completion collection just now: Try again later (never a Finisher
    // claim instead: the sheet offered the Completion NFT).
    if completion && game.completion.is_none() {
        return fail("", finisher::COMPLETION_NOT_LISTED_WORDS.to_owned());
    }
    let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    let checked = if completion {
        collections::verify_completion_game_with(cfg, &game, view)
    } else {
        collections::verify_finisher_game_with(cfg, &game, view)
    };
    let Ok(col) = checked else {
        let words = if completion {
            COMPLETION_CHECK_WORDS
        } else {
            COLLECTION_CHECK_WORDS
        };
        return fail("", words.to_owned());
    };
    let game_title = game.shown_title();
    // The claim's holding was opened for the game's earlier collection (0.9.0: darts' Finisher
    // NFT moved to mint v4). That holding is asked about under the earlier ids first: a copy
    // printed into it, or a claim the referee has for it, still counts. Else a new holding is
    // opened for the collection listed now; the stored run record and its upload are kept.
    let mut claim = claim;
    if claim.holding_moved(&col.definition) {
        if copy_in_holding(&dir, cfg, game_id) {
            return finish_finisher_job(store, id, game_id);
        }
        match finisher::get_status(&cfg.faucet_url, game_id, &claim.holding) {
            RefereeReply::Accepted {
                state,
                number,
                message,
                ..
            } => {
                accept_claim(&dir, cfg, game_id, &state, number, &message);
                return finish_finisher_job(store, id, game_id);
            }
            // Not knowing whether the referee has it, nothing new is paid for.
            RefereeReply::NoAnswer(_) => return fail("", finisher::NO_ANSWER_WORDS.to_owned()),
            RefereeReply::NotFound | RefereeReply::Refused { .. } => {}
        }
        set_step(store, id, "holding", finisher::NEW_HOLDING_NEW_RUN_WORDS);
        save_claim(&dir, game_id, |c| {
            c.holding = String::new();
            c.holding_open = false;
            c.holding_tx = String::new();
            c.holding_maybe_sent = false;
            c.submitted = false;
            c.last_code = String::new();
            c.note = String::new();
            c.message = finisher::NEW_HOLDING_NEW_RUN_WORDS.to_owned();
        });
        claim = load_claim(&dir, game_id).unwrap_or(claim);
    }
    save_claim(&dir, game_id, |c| {
        c.config = col.config.clone();
        c.definition = col.definition.clone();
        c.mint_program = col.mint_program.clone();
        c.collection_name = col.name.clone();
        c.uri = col.uri.clone();
        // The referee's name for the game, not the asking app's (0.7.2).
        if !game_title.is_empty() {
            c.title = game_title.clone();
        }
    });

    // 2. A copy this wallet already holds, or a claim the referee already has for this holding
    //    (an answer lost last time): nothing to pay.
    if let Some(held) = held_copy_of(&dir, &col.config) {
        record_held_as_landed(&dir, game_id, &held, &game_title, completion);
        return finish_finisher_job(store, id, game_id);
    }
    // Printed into the open holding already, also after its claim was marked lost (0.7.2): the
    // chain says so before anyone is asked.
    if claim.holding_open && copy_in_holding(&dir, cfg, game_id) {
        return finish_finisher_job(store, id, game_id);
    }
    if !claim.holding.is_empty() {
        if let RefereeReply::Accepted {
            state,
            number,
            message,
            ..
        } = finisher::get_status(&cfg.faucet_url, game_id, &claim.holding)
        {
            accept_claim(&dir, cfg, game_id, &state, number, &message);
            return finish_finisher_job(store, id, game_id);
        }
    }

    // Storing the run record and opening the holding are public sends. Since 0.8.2 the helper
    // sends them with pinned fees, not simulated with RISC Zero's prover, so a game claim needs
    // no proving tools; the helper checks the balance for every send before the first.

    // 3. The run record on ChunkTech (kept: a retry never stores it twice).
    let mut replay_cid = finisher::root_key(&claim.replay_cid);
    if replay_cid.is_empty() {
        set_step(store, id, "storing", "Storing your run record…");
        let file = finisher::replay_path(&dir, game_id);
        if !file.is_file() {
            return fail("", REPLAY_GONE_WORDS.to_owned());
        }
        // From here on LEZ may be spent: saved before the first piece goes out.
        let started_before = load_claim(&dir, game_id).is_some_and(|c| c.upload_started);
        save_claim(&dir, game_id, |c| c.upload_started = true);
        let bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        let progress = finisher::upload_progress_path(&dir, game_id);
        // The holding is opened next from the same account: its reserve is checked too.
        let then_open_holding = !load_claim(&dir, game_id).is_some_and(|c| c.holding_open);
        let out = wallet::chunk_upload_replay(
            &dir,
            cfg,
            helper_override,
            &file,
            &progress,
            then_open_holding,
            limits.upload(bytes),
            limits.tx_wait,
        );
        match out.result {
            Ok(res) => {
                // The referee takes the bare CID ("z…"), as the games list gives roots.
                replay_cid = finisher::root_key(
                    res["cid"]
                        .as_str()
                        .or_else(|| res["uri"].as_str())
                        .unwrap_or_default(),
                );
                if replay_cid.is_empty() {
                    return fail("", UPLOAD_NO_ADDRESS_WORDS.to_owned());
                }
                let cid = replay_cid.clone();
                save_claim(&dir, game_id, |c| c.replay_cid = cid);
            }
            Err(CliError::NotSeenYet { .. }) => return fail("", UPLOAD_NOT_SEEN_WORDS.to_owned()),
            // The helper checked the balance for every send first and sent none (0.8.2).
            Err(e) if !out.may_have_sent() && !out.stopped && sounds_short(e.message()) => {
                if !started_before {
                    save_claim(&dir, game_id, |c| c.upload_started = false);
                }
                let words = if started_before {
                    UPLOAD_SHORT_WORDS
                } else {
                    UPLOAD_SHORT_UNPAID_WORDS
                };
                return fail("", words.to_owned());
            }
            Err(e) => return fail("", upload_failure_words(&e, out.stopped)),
        }
    }

    // 4. The holding the copy goes to: a fresh public account of this wallet, saved before any
    //    send, then opened for this collection (the referee prints only into an open holding).
    //    The whole step keeps within `limits.holding_open` (0.7.2: on a silent network the new
    //    account, a wait for the wallet and the reads after the send once took 6.5 minutes).
    let holding_step = HoldingStep::new(limits);
    let mut holding = claim.holding.clone();
    if holding.is_empty() {
        set_step(store, id, "holding", "Opening your NFT holding…");
        holding = match wallet::new_public_account_within(
            &dir,
            cfg,
            helper_override,
            holding_step.for_helper(),
        ) {
            Ok(h) => h,
            Err(e) if e.message() == wallet::HELPER_BUSY_WORDS => {
                return fail("", wallet::HELPER_BUSY_WORDS.to_owned())
            }
            Err(_) => return fail("", NEW_ACCOUNT_FAILED_WORDS.to_owned()),
        };
        let h = holding.clone();
        save_claim(&dir, game_id, |c| c.holding = h);
    }
    if !load_claim(&dir, game_id).is_some_and(|c| c.holding_open) {
        set_step(store, id, "holding", "Opening your NFT holding…");
        // The main account pays: its nonce, read before and after, tells whether anything went out.
        let payer = wallet::accounts_now(&dir, cfg, helper_override)
            .map(|a| a.public)
            .unwrap_or_default();
        let nonce_before = read_nonce_within(&cfg.rpc, &payer, holding_step.for_read());
        // A send from an earlier try may still land (0.7.2): then nothing sent now doesn't mean
        // nothing was paid for the holding.
        let earlier_send = claim.holding_maybe_sent;
        // No time left to send in: nothing went out now.
        if holding_step.for_helper().is_zero() {
            return fail(
                "",
                if earlier_send {
                    HOLDING_NO_ANSWER_MAYBE_WORDS
                } else {
                    HOLDING_NO_ANSWER_UNPAID_WORDS
                }
                .to_owned(),
            );
        }
        let send_limit = holding_step.for_helper();
        // Saved before the send (0.8.3): the app may be closed from here on, and the helper can
        // go on without it. Undone below only when the chain shows that nothing was paid.
        save_claim(&dir, game_id, |c| c.holding_maybe_sent = true);
        let out = wallet::holding_open(
            &dir,
            cfg,
            helper_override,
            &col.definition,
            &holding,
            send_limit,
            // The helper reports a slow block with its hash itself, before it is stopped.
            limits.tx_wait.min(send_limit * 2 / 3),
        );
        let may_have_sent = out.may_have_sent();
        let opened_tx = match out.result {
            Ok(res) => Some(res["tx"].as_str().unwrap_or_default().to_owned()),
            Err(CliError::NotSeenYet { .. }) => {
                return fail("", HOLDING_NOT_SEEN_WORDS.to_owned());
            }
            Err(e) => {
                // The chain decides the words (0.7.2): an open holding means it worked. Read
                // within what is left of the step; unread is "may have gone out".
                let (cfg_r, def_r, hold_r, payer_r) = (
                    cfg.clone(),
                    col.definition.clone(),
                    holding.clone(),
                    payer.clone(),
                );
                let after = rpc::run_within(holding_step.left(), move || {
                    holding_after_failure(
                        &cfg_r,
                        &def_r,
                        &hold_r,
                        &payer_r,
                        nonce_before,
                        may_have_sent,
                    )
                })
                .unwrap_or(HoldingAfter::Unknown);
                let after = match after {
                    HoldingAfter::NothingPaid if earlier_send => HoldingAfter::Unknown,
                    other => other,
                };
                if after == HoldingAfter::NothingPaid {
                    save_claim(&dir, game_id, |c| c.holding_maybe_sent = false);
                }
                if after != HoldingAfter::Open {
                    return fail("", holding_failure_words(&e, out.stopped, after));
                }
                None
            }
        };
        save_claim(&dir, game_id, |c| {
            c.holding_open = true;
            c.holding_maybe_sent = false;
            if let Some(tx) = opened_tx.filter(|t| !t.is_empty()) {
                c.holding_tx = tx;
            }
        });
    }

    // 5. The referee replays the run and, for a win, prints the copy.
    set_step(store, id, "asking", "The referee is replaying your run…");
    save_claim(&dir, game_id, |c| c.submitted = true);
    let mut reply = finisher::post_finish(&cfg.faucet_url, game_id, &root, &replay_cid, &holding);
    for _ in 0..NO_HOLDING_RETRIES {
        match &reply {
            RefereeReply::Refused { code, .. } if code == "NO_HOLDING" => {
                std::thread::sleep(NO_HOLDING_PAUSE);
                reply =
                    finisher::post_finish(&cfg.faucet_url, game_id, &root, &replay_cid, &holding);
            }
            _ => break,
        }
    }
    match reply {
        RefereeReply::Accepted {
            state,
            number,
            message,
            ..
        } => {
            accept_claim(&dir, cfg, game_id, &state, number, &message);
            finish_finisher_job(store, id, game_id);
        }
        RefereeReply::Refused { code, message, .. } => {
            // This holding has its copy already: the status says which.
            if code == "ALREADY_CLAIMED" {
                if let RefereeReply::Accepted {
                    state,
                    number,
                    message,
                    ..
                } = finisher::get_status(&cfg.faucet_url, game_id, &holding)
                {
                    accept_claim(&dir, cfg, game_id, &state, number, &message);
                    return finish_finisher_job(store, id, game_id);
                }
                // The referee lost its record of a copy it printed: the chain still shows it.
                if copy_in_holding(&dir, cfg, game_id) {
                    return finish_finisher_job(store, id, game_id);
                }
            }
            fail(
                &code,
                finisher::refusal_words(&code, &message, None, completion),
            );
        }
        RefereeReply::NotFound | RefereeReply::NoAnswer(_) => {
            fail("", finisher::NO_ANSWER_WORDS.to_owned())
        }
    }
}

/// An `already` quote: what the person reads and the answer for LNS Browser.
fn already_quote(c: &FinisherClaim, title: &str) -> Value {
    let message = if c.state == finisher::STATE_LANDED {
        finisher::refusal_words(
            "ALREADY_CLAIMED",
            "",
            Some(c.number).filter(|n| *n > 0),
            c.completion,
        )
    } else if c.state == finisher::STATE_WORKING {
        finisher::ALREADY_WORKING_WORDS.to_owned()
    } else {
        finisher::accepted_words(title, &c.state, Some(c.number), c.completion)
    };
    let answer = if c.state == finisher::STATE_WORKING {
        finisher::answer(
            true,
            finisher::STATE_WORKING,
            &message,
            &c.replay_cid,
            c.number,
        )
    } else {
        finisher::claim_answer(c, &message)
    };
    json!({
        "ok": true,
        "already": true,
        "game_id": c.game_id,
        "title": title,
        "state": c.state,
        "number": c.number,
        "replay_cid": c.replay_cid,
        "message": message,
        "nft": c.nft_word(),
        "completion": c.completion,
        "answer": answer
    })
}

/// Whether a landed Finisher claim makes way for a Completion claim of `req` (0.8.1): the run
/// shows no Continue, never earned this game an NFT here, and the network has mint v4. The
/// games list then says whether the game offers one.
fn may_upgrade(cfg: &NetworkConfig, c: &FinisherClaim, req: &finisher::FinishRequest) -> bool {
    c.state == finisher::STATE_LANDED
        && !c.completion
        && req.clean_run
        && !cfg.mint_program_v4.trim().is_empty()
        && !c.earned(&req.replay_sha256)
}

/// `finisher("quote", params)`: checks a handed-over run and says what claiming it costs, before
/// anything is paid. `{ok: false, message, answer}` is a refusal to show (and answer the intent
/// with); `{ok: true, already: true, answer}` ends the request with nothing to pay.
/// `running_game` is the game of a claim running now: asked again, it answers "working".
pub fn finisher_quote(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    params: &Value,
    running_game: Option<&str>,
) -> Value {
    let refuse = |words: &str| json!({ "ok": false, "message": words, "answer": finisher::refused_answer(words) });
    if cfg.mint_program_v3.trim().is_empty() {
        return refuse(FINISHER_OFF_WORDS);
    }
    let req = match finisher::check_finish_params(params) {
        Ok(r) => r,
        // A run that can't be read, of a game paid for in part: still "working" (0.7.2). The
        // sheet names the game when it is known.
        Err(e) => {
            let mut refused = refuse(&e);
            let game_id = normal_game_id(&params["game_id"]);
            let asked = refuse_start_for(data_dir, &game_id, &e);
            refused["answer"] = asked["answer"].clone();
            let saved = load_claim(data_dir, &game_id);
            if let Some(t) = known_game_title(data_dir, saved.as_ref(), &game_id) {
                refused["title"] = json!(t);
            }
            return refused;
        }
    };
    // The same game while its claim runs (a second request, or the same run again): nothing new
    // starts (0.7.2).
    if running_game == Some(req.game_id.as_str()) {
        let c = load_claim(data_dir, &req.game_id).unwrap_or_default();
        let mut working = c.clone();
        working.game_id = req.game_id.clone();
        working.state = finisher::STATE_WORKING.to_owned();
        return already_quote(&working, &c.shown_title());
    }
    let mut saved = load_claim(data_dir, &req.game_id);
    // On its way: asked how it stands first, so a claim the referee lost is not "on its way"
    // for ever (0.7.2). Unreachable: the saved state stands.
    if saved
        .as_ref()
        .is_some_and(|c| c.accepted() && c.state != finisher::STATE_LANDED)
    {
        // Only asked: a lost claim is marked, and sent again by the zero-cost claim that follows.
        let _ = finisher_poll(data_dir, cfg, &req.game_id, false);
        saved = load_claim(data_dir, &req.game_id);
    }
    // Accepted already (landed, or on its way): whatever this run is, nothing is paid, and the
    // network isn't needed to say so (0.7.2: a finished game always answers with its state and
    // copy number). A landed Finisher NFT and a run without Continue may still earn the game's
    // Completion NFT (0.8.1): the games list says whether it has one.
    // A landed Completion NFT waits for the list (0.8.2): the game's Completion NFT may have
    // moved to another collection since.
    // A landed Finisher NFT waits for the list too (0.9.0): darts' Finisher NFT moved to a new
    // collection.
    let landed_waits = |c: &FinisherClaim| {
        c.state == finisher::STATE_LANDED
            && (!c.completion || !cfg.mint_program_v4.trim().is_empty())
    };
    if let Some(c) = saved
        .as_ref()
        .filter(|c| c.accepted() && !may_upgrade(cfg, c, &req) && !landed_waits(c))
    {
        return already_quote(c, &c.shown_title());
    }
    // The game's name as the referee last listed it, for a refusal before its list is read.
    let known_title = known_game_title(data_dir, saved.as_ref(), &req.game_id);
    let paid_before = saved.as_ref().is_some_and(finisher::anything_started);
    // Anything paid for this game's claim before (this run's record, an earlier run's, or the
    // holding): never answered as refused, whatever run is handed over now (0.7.2).
    let refuse = |words: &str| {
        let mut r = match saved.as_ref() {
            Some(c) if finisher::anything_started(c) => {
                json!({ "ok": false, "message": words, "answer": finisher::claim_answer(c, words) })
            }
            _ => refuse(words),
        };
        if let Some(t) = known_title.as_ref() {
            r["title"] = json!(t);
        }
        r
    };
    let games = match finisher::get_games(&cfg.faucet_url, cfg.mint_program_v4.trim()) {
        Ok(g) => g,
        // A landed Finisher NFT stands whatever the list says.
        Err(_) => match saved.as_ref().filter(|c| c.accepted()) {
            Some(c) => return already_quote(c, &c.shown_title()),
            None => return refuse(finisher::GAMES_UNREACHABLE_WORDS),
        },
    };
    finisher::remember_game_names(data_dir, &games);
    let Some(game) = games.iter().find(|g| g.game_id == req.game_id) else {
        if let Some(c) = saved.as_ref().filter(|c| c.accepted()) {
            return already_quote(c, &c.shown_title());
        }
        // A game something was paid for was listed then: not listed just now (0.7.2).
        return refuse(if paid_before {
            finisher::GAME_NOT_LISTED_WORDS
        } else {
            finisher::NOT_A_GAME_WORDS
        });
    };
    // The game's name as the referee lists it, never the asking app's words (0.7.2).
    let title = game.shown_title();
    // A refusal once the game is known names it too (the sheet's headline, 0.7.2).
    let refuse = |words: &str| {
        let mut r = refuse(words);
        r["title"] = json!(title);
        r
    };
    // A game that needs a newer Logos Pioneers (0.9.0) is not offered for claims.
    if game.needs_newer_app() {
        if let Some(c) = saved.as_ref().filter(|c| c.accepted()) {
            return already_quote(c, &title);
        }
        return refuse(finisher::UPDATE_TO_CLAIM_WORDS);
    }
    // A landed NFT of another collection than the one listed now for it (0.8.2 Completion, 0.9.0
    // Finisher too): any new run may claim again, once; one of the listed collection is final.
    let moved = saved
        .as_ref()
        .is_some_and(|c| finisher::nft_moved(c, game.listed_collection(c.completion)));
    let finisher_moved = moved && saved.as_ref().is_some_and(|c| !c.completion);
    if let Some(c) = saved
        .as_ref()
        .filter(|c| c.accepted() && !moved && !may_upgrade(cfg, c, &req))
    {
        return already_quote(c, &title);
    }
    if let Some(words) = game.replay_root_refusal(&req.replay_root) {
        return refuse(words);
    }
    // Which NFT this run is claimed for (0.8.1), decided before anything is paid: the game's
    // Completion NFT for a run without Continue, else its Finisher NFT; a holding opened for one
    // keeps the claim on it.
    let completion_listed = game.completion.is_some();
    // A landed Finisher NFT: a run without Continue starts a new claim, for the Completion NFT.
    let upgrade = saved.as_ref().is_some_and(|c| c.accepted());
    if upgrade && !completion_listed && !moved {
        if let Some(c) = saved.as_ref() {
            return already_quote(c, &title);
        }
    }
    let work = if upgrade {
        saved.as_ref().map(finisher::fresh_after_landed)
    } else {
        saved.clone()
    };
    let plan = finisher::plan_claim(work.as_ref(), &req);
    let spent_words = match &plan {
        Plan::Spent(words) => Some(words.clone()),
        _ => None,
    };
    let (reuse_replay, reuse_holding) = match plan {
        Plan::Accepted(c) => return already_quote(&c, &title),
        Plan::Spent(_) => (false, false),
        Plan::Claim {
            reuse_replay,
            reuse_holding,
        } => (reuse_replay, reuse_holding),
    };
    // An earlier run's unconfirmed upload is finished instead of this run being stored (0.7.2):
    // it costs at most what storing that run's record costs.
    let finish_earlier = spent_words.is_none()
        && !reuse_replay
        && finishes_earlier_upload(data_dir, work.as_ref(), &req);
    let (completion, reason) = match &spent_words {
        // A run refused for good: the claim's own NFT, for the checks below.
        Some(_) => (
            work.as_ref().is_some_and(|c| c.completion),
            finisher::REASON_NONE,
        ),
        None => {
            let sends_stored = reuse_replay || finish_earlier;
            let stored_clean = work
                .as_ref()
                .is_some_and(|c| finisher::stored_run_clean(data_dir, c));
            match finisher::choose_kind(
                completion_listed,
                work.as_ref(),
                &req,
                sends_stored,
                stored_clean,
            ) {
                // After a landed Finisher NFT, the sheet says this one comes too.
                KindChoice::Claim {
                    completion: true, ..
                } if upgrade && !moved => (true, finisher::REASON_UPGRADE),
                // The game's Finisher NFT moved to a new collection (0.9.0): the sheet says so.
                KindChoice::Claim {
                    completion: false, ..
                } if finisher_moved => (false, finisher::REASON_MOVED),
                KindChoice::Claim {
                    completion, reason, ..
                } => (completion, reason),
                KindChoice::Refuse(words) => return refuse(&words),
                KindChoice::Already => match saved.as_ref() {
                    Some(c) => return already_quote(c, &title),
                    None => return refuse(finisher::CLAIM_CHANGED_WORDS),
                },
            }
        }
    };
    let what = finisher::nft_word(completion);
    let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    let checked = if completion {
        collections::verify_completion_game_with(cfg, game, view)
    } else {
        collections::verify_finisher_game_with(cfg, game, view)
    };
    let Ok(col) = checked else {
        return refuse(&format!(
            "The {what} collection for {title} could not be checked on chain just now. Try again in a minute."
        ));
    };
    // A copy of this collection already under "Your copies": landed, nothing to pay.
    if let Some(held) = held_copy_of(data_dir, &col.config) {
        record_held_as_landed(data_dir, &req.game_id, &held, &title, completion);
        if let Some(c) = load_claim(data_dir, &req.game_id) {
            return already_quote(&c, &title);
        }
    }
    // Printed into the open holding already, also after its claim was marked lost (0.7.2).
    if !upgrade
        && saved.as_ref().is_some_and(|c| c.holding_open)
        && copy_in_holding(data_dir, cfg, &req.game_id)
    {
        if let Some(c) = load_claim(data_dir, &req.game_id) {
            return already_quote(&c, &title);
        }
    }
    // The referee may have this game's claim for the saved holding already (an answer lost).
    if let Some(h) = work
        .as_ref()
        .map(|c| c.holding.clone())
        .filter(|h| !h.is_empty())
    {
        if let RefereeReply::Accepted {
            state,
            number,
            message,
            ..
        } = finisher::get_status(&cfg.faucet_url, &req.game_id, &h)
        {
            accept_claim(data_dir, cfg, &req.game_id, &state, number, &message);
            if let Some(c) = load_claim(data_dir, &req.game_id) {
                return already_quote(&c, &title);
            }
        }
    }
    if let Some(words) = spent_words {
        return refuse(&words);
    }
    // Right after Pioneers opens, the bundled helper and the wallet may still be being set up:
    // the app asks again in a few seconds before it answers LNS Browser (`retry_soon`). Only
    // helper 0.3.3 sends a game claim without the proving tools (0.8.2).
    if !helper_supports_pinned_claims(data_dir, helper_override) {
        let mut later = refuse(PINNED_HELPER_MESSAGE);
        later["retry_soon"] = json!(true);
        return later;
    }
    let accounts = match wallet::accounts_now(data_dir, cfg, helper_override) {
        Ok(a) => a,
        Err(_) => {
            let words = "Logos Pioneers could not open its wallet just now. Try again in a minute.";
            let mut later = refuse(words);
            later["retry_soon"] = json!(true);
            return later;
        }
    };
    let balance = collections::read_native_balance(&cfg.rpc, &accounts.public).ok();
    // A holding opened for the game's earlier collection (0.9.0): a new one is opened and paid
    // for, the stored run record kept.
    let new_holding = work
        .as_ref()
        .is_some_and(|c| c.holding_moved(&col.definition));
    // The stored record is kept only when this is the run it was stored for.
    let reason = if new_holding && reuse_replay {
        finisher::REASON_NEW_HOLDING
    } else if new_holding {
        finisher::REASON_NEW_HOLDING_NEW_RUN
    } else {
        reason
    };
    let reuse_holding = reuse_holding && !new_holding;
    let holding_open = work.as_ref().is_some_and(|c| c.holding_open) && !new_holding;
    let replay_bytes = if finish_earlier {
        std::fs::metadata(finisher::replay_path(data_dir, &req.game_id))
            .map(|m| m.len())
            .unwrap_or(req.replay.len() as u64)
    } else {
        req.replay.len() as u64
    };
    let (storage, holding_fee) = finisher::estimate_costs(replay_bytes, reuse_replay, holding_open);
    let total = storage + holding_fee;
    // What it likely pays at today's base fees: the sheet says "about X (at most total)".
    let likely = read_base_fees(cfg).map(|(exec, stor)| {
        let (s, h) = finisher::likely_costs(replay_bytes, reuse_replay, holding_open, exec, stor);
        (s, h, exec, stor)
    });
    // Paid for in part already (any run's record of this game, or its holding): leaving the
    // sheet answers "working" too, so LNS Browser never pays twice (0.7.2: judged per game).
    let left_answer = saved
        .as_ref()
        .filter(|c| finisher::anything_started(c))
        .map(|c| {
            // A landed Finisher NFT, its game offered a Completion one (0.8.1): leaving answers
            // with the Finisher NFT, as LNS Browser was told before.
            if c.accepted() {
                return finisher::saved_answer(c).unwrap_or(Value::Null);
            }
            // An earlier run refused for good has no Try again: this run is claimed from LNS
            // Browser again (0.7.2).
            let words = if finisher::can_retry(c) {
                finisher::LEFT_PAID_WORDS
            } else {
                finisher::LEFT_NEW_RUN_WORDS
            };
            finisher::claim_answer(c, words)
        });
    json!({
        "ok": true,
        "already": false,
        "left_answer": left_answer,
        "game_id": req.game_id,
        "title": title,
        "name": if req.name.is_empty() { game.name.clone() } else { req.name.clone() },
        "root": req.root,
        "account": accounts.public,
        "balance": balance.map(|b| b.to_string()).unwrap_or_default(),
        "enough": balance.map(|b| b >= total),
        // `total` (= `at_most`) is what the sends reserve, which the account must hold;
        // `likely_*` what they likely pay at the base fees now (null when those can't be read).
        "costs": {
            "storage": storage.to_string(),
            "holding": holding_fee.to_string(),
            "total": total.to_string(),
            "at_most": total.to_string(),
            "likely_storage": likely.map(|l| l.0.to_string()),
            "likely_holding": likely.map(|l| l.1.to_string()),
            "likely_total": likely.map(|l| (l.0 + l.1).to_string()),
            "base_fee_exec": likely.map(|l| l.2),
            "base_fee_stor": likely.map(|l| l.3)
        },
        "reuse_replay": reuse_replay,
        "finish_earlier": finish_earlier,
        "reuse_holding": reuse_holding,
        "replay_chars": req.replay_chars,
        "replay_bytes": replay_bytes,
        // Which NFT the claim is for (0.8.1): the start is asked for the same one.
        "nft": if completion { "completion" } else { "finisher" },
        "completion": completion,
        // Why (the app has the words): "" | completion | continue | upgrade |
        // earlier_finisher | stored_earlier | earlier_clean.
        "reason": reason,
        "clean_run": req.clean_run,
        "collection": {
            "config": col.config,
            "definition": col.definition,
            "name": col.name,
            "uri": col.uri,
            "description": col.description,
            "minted": col.minted,
            "copies": col.copies
        }
    })
}

/// The chain's base fees, read at most once a minute (an app's proof sheet asks on each
/// request): within 3 s; None when not read.
pub fn base_fees_now(cfg: &NetworkConfig) -> Option<(u64, u64)> {
    static LAST: std::sync::Mutex<Option<(String, u64, (u64, u64))>> = std::sync::Mutex::new(None);
    let now = now_ms();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((rpc, at, fees)) = last.as_ref() {
        if rpc == cfg.rpc.trim() && now.saturating_sub(*at) < 60_000 {
            return Some(*fees);
        }
    }
    let v =
        crate::rpc::raw_rpc_call_within(&cfg.rpc, "getFeeState", json!([]), Duration::from_secs(3))
            .ok()?;
    let fee = |k: &str| v[k].as_u64().filter(|n| *n > 0);
    let fees = (fee("base_fee_exec")?, fee("base_fee_stor")?);
    *last = Some((cfg.rpc.trim().to_owned(), now, fees));
    Some(fees)
}

/// The chain's base fees now (`getFeeState`: a cycle, a byte), within 5 s; None when not read.
fn read_base_fees(cfg: &NetworkConfig) -> Option<(u64, u64)> {
    let v =
        crate::rpc::raw_rpc_call_within(&cfg.rpc, "getFeeState", json!([]), Duration::from_secs(5))
            .ok()?;
    let fee = |k: &str| v[k].as_u64().filter(|n| *n > 0);
    Some((fee("base_fee_exec")?, fee("base_fee_stor")?))
}

/// `finisher("balance")`: what the main Pioneers account holds now (the sheet's "holds N LEZ"
/// after a payment). Reads only the account cache and the chain.
pub fn finisher_balance(data_dir: &Path, cfg: &NetworkConfig) -> Value {
    let Some(accounts) = wallet::known_accounts(data_dir) else {
        return json!({ "ok": false, "error": "The Pioneers wallet isn't set up yet." });
    };
    match collections::read_native_balance(&cfg.rpc, &accounts.public) {
        Ok(b) => json!({ "ok": true, "account": accounts.public, "balance": b.to_string() }),
        Err(_) => json!({ "ok": false, "error": "Could not read your balance just now." }),
    }
}

/// `finisher("status", {game_id})`: asks the referee how this game's accepted claim stands and,
/// once printed, checks the copy on chain and adds it to "Your copies". Light: the app calls it
/// every 5 s while a copy is on its way.
/// `may_resubmit`: a claim the referee lost is sent again (in the background, at most once every
/// [`RESUBMIT_EVERY`]); otherwise it is only marked lost, with Try again.
pub fn finisher_poll(
    data_dir: &Path,
    cfg: &NetworkConfig,
    game_id: &str,
    may_resubmit: bool,
) -> Value {
    let game_id = game_id.trim().to_ascii_lowercase();
    let Some(c) = load_claim(data_dir, &game_id) else {
        return json!({ "ok": false, "error": "No Finisher claim is saved for this game." });
    };
    if c.state != "landed" && !c.holding.is_empty() {
        let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
        // Printed already? The chain says so before the referee's ledger might.
        if c.accepted() && land_finisher_copy(data_dir, cfg, &game_id, view).is_some() {
            // recorded
        } else if c.submitted {
            match finisher::get_status(&cfg.faucet_url, &game_id, &c.holding) {
                // Landed per the referee: shown once the chain has it too (accept_claim).
                RefereeReply::Accepted {
                    state,
                    number,
                    message,
                    ..
                } => {
                    accept_claim(data_dir, cfg, &game_id, &state, number, &message);
                }
                RefereeReply::Refused { code, message, .. } if !c.accepted() => {
                    let words = finisher::refusal_words(&code, &message, None, c.completion);
                    save_claim(data_dir, &game_id, |c| {
                        c.last_code = code.clone();
                        c.message = words.clone();
                    });
                }
                // Lost and sent again for GIVE_UP_AFTER with no referee taking it back (0.7.2):
                // no longer "on its way"; Try again sends the stored run record again.
                RefereeReply::NotFound | RefereeReply::NoAnswer(_) if gave_up(&c, now_ms()) => {
                    mark_claim_lost(
                        data_dir,
                        &game_id,
                        "",
                        finisher::REFEREE_UNREACHABLE_WORDS.to_owned(),
                    );
                }
                // Accepted, then lost by the referee (0.7.2): sent again as it was, off this call
                // (the referee may take 45 s), at most once every few minutes.
                RefereeReply::NotFound if c.accepted() && may_resubmit => {
                    let now = now_ms();
                    let due =
                        now.saturating_sub(c.resubmitted_ms) >= RESUBMIT_EVERY.as_millis() as u64;
                    save_claim(data_dir, &game_id, |c| {
                        if c.lost_ms == 0 {
                            c.lost_ms = now;
                        }
                        c.unreachable_ms = 0;
                        if due {
                            c.resubmitted_ms = now;
                        }
                    });
                    if due {
                        let (dir, cfg, game, claim) = (
                            data_dir.to_path_buf(),
                            cfg.clone(),
                            game_id.clone(),
                            c.clone(),
                        );
                        std::thread::spawn(move || resubmit_lost_claim(&dir, &cfg, &game, &claim));
                    }
                }
                RefereeReply::NotFound if c.accepted() => {
                    mark_claim_lost(
                        data_dir,
                        &game_id,
                        "",
                        finisher::CLAIM_LOST_WORDS.to_owned(),
                    );
                }
                // No answer about a claim on its way: it stays on its way, and the app says the
                // referee couldn't be reached (0.7.2).
                RefereeReply::NoAnswer(_) if c.accepted() => {
                    let now = now_ms();
                    save_claim(data_dir, &game_id, |c| {
                        if c.unreachable_ms == 0 {
                            c.unreachable_ms = now;
                        }
                    });
                }
                _ => {}
            }
        }
    }
    let c = load_claim(data_dir, &game_id).unwrap_or(c);
    json!({ "ok": true, "claim": finisher::claim_view(&c) })
}

/// How often a claim the referee lost is sent again by the status checks.
pub const RESUBMIT_EVERY: Duration = Duration::from_secs(180);

/// Whether an accepted claim the referee lost has been sent again long enough (0.7.2).
fn gave_up(c: &FinisherClaim, now: u64) -> bool {
    c.accepted()
        && c.lost_ms > 0
        && now.saturating_sub(c.lost_ms) >= finisher::GIVE_UP_AFTER.as_millis() as u64
}

/// The claim is no longer accepted: its words say why, with Try again where it can work.
fn mark_claim_lost(data_dir: &Path, game_id: &str, code: &str, words: String) {
    save_claim(data_dir, game_id, |c| {
        c.state = String::new();
        c.number = 0;
        c.note = String::new();
        c.lost_ms = 0;
        c.unreachable_ms = 0;
        c.last_code = code.to_owned();
        c.message = words.clone();
    });
}

/// The referee answers "not found" for a claim it accepted (0.7.2): the same stored run record
/// and the same open holding (both paid for already) are sent again, so nothing new is paid.
/// Accepted again: as before. Refused: the claim is no longer shown as on its way, and its
/// plain words say why, with Try again where it can work.
fn resubmit_lost_claim(data_dir: &Path, cfg: &NetworkConfig, game_id: &str, c: &FinisherClaim) {
    let root = claim_replay_root(data_dir, c)
        .filter(|r| !r.trim().is_empty() && !r.starts_with("cid://"))
        .unwrap_or_else(|| finisher::root_key(&c.root));
    let replay_cid = finisher::root_key(&c.replay_cid);
    let lost = |code: &str, words: String| mark_claim_lost(data_dir, game_id, code, words);
    if root.is_empty() || replay_cid.is_empty() || !c.holding_open {
        return lost("", finisher::CLAIM_LOST_WORDS.to_owned());
    }
    match finisher::post_finish(&cfg.faucet_url, game_id, &root, &replay_cid, &c.holding) {
        RefereeReply::Accepted {
            state,
            number,
            message,
            ..
        } => {
            accept_claim(data_dir, cfg, game_id, &state, number, &message);
        }
        // It has it after all: the next status says how it stands.
        RefereeReply::Refused { code, .. } if code == "ALREADY_CLAIMED" => {}
        RefereeReply::Refused { code, message, .. } => {
            lost(
                &code,
                finisher::refusal_words(&code, &message, None, c.completion),
            );
        }
        // No answer: asked again on the next check.
        RefereeReply::NotFound | RefereeReply::NoAnswer(_) => {}
    }
}

/// `finisher("claims")`: every saved Finisher claim, newest first.
pub fn finisher_claims(data_dir: &Path) -> Value {
    let mut claims = FinisherLocalState::load(data_dir).claims;
    claims.sort_by(|a, b| {
        b.updated_ms
            .cmp(&a.updated_ms)
            .then(a.game_id.cmp(&b.game_id))
    });
    json!({
        "ok": true,
        "claims": claims.iter().map(finisher::claim_view).collect::<Vec<_>>(),
        // The referee's names for the games it listed, for a sheet refused before its quote.
        "titles": finisher::remembered_titles(data_dir)
    })
}
