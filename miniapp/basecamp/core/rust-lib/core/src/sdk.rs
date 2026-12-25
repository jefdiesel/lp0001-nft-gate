// SPDX-License-Identifier: MIT OR Apache-2.0
//! Names Wallet SDK 1.1 provider implementation for `logos_pioneers_core`.
//!
//! Matches `docs/wallet/PROVIDER-SDK.md` § "Implementing the SDK in another wallet",
//! `provider_nft.rs`, and `provider_proof.rs`:
//! - Every SDK method returns `{ "success": bool, "value": ..., "error": ... }`.
//! - Callers are identified ONLY from Basecamp's `current_caller()` (never a method argument).
//! - Approval methods (`pending_requests`, `approve_request`, `reject_request`) are restricted
//!   to `logos_pioneers` (the wallet's own UI app) and the host.
//! - Account access, NFT list access, and membership proofs are three separate capabilities;
//!   `request_membership_proof` needs no account access and discloses no accounts or balances.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::collections;
use crate::config::{
    parse_account_b58, write_private_atomic, NetworkConfig, MODULE_VERSION, OWNER_APP,
    WALLET_SDK_NAME, WALLET_SDK_VERSION,
};
use crate::jobs::now_ms;
use crate::prover::{find_helper, inspect_prover};
use crate::rpc;
use crate::sync;
use crate::wallet::{self, CliError};

const REQUEST_TTL_MS: u64 = 10 * 60 * 1000;
const MAX_PENDING_PER_APP: usize = 8;
const MAX_SUMMARY_CHARS: usize = 280;
const MAX_PURPOSE_CHARS: usize = 120;
const MAX_TTL_MS: u64 = 24 * 60 * 60 * 1000;
const DEFAULT_TTL_MS: u64 = 60 * 60 * 1000;

/// Caller identity derived solely from `logos_rust_sdk::current_caller()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    Host,
    App(String),
    Unknown,
}

impl Caller {
    pub fn is_owner(&self) -> bool {
        matches!(self, Caller::Host) || matches!(self, Caller::App(name) if name == OWNER_APP)
    }

    pub fn app_id(&self) -> Result<String, String> {
        match self {
            Caller::Host => Ok(OWNER_APP.to_owned()),
            Caller::App(name) if !name.trim().is_empty() => Ok(name.trim().to_owned()),
            _ => Err("Caller could not be identified.".to_owned()),
        }
    }
}

pub fn ok_env(value: Value) -> Value {
    json!({ "success": true, "value": value, "error": Value::Null })
}

pub fn err_env(error: impl Into<String>) -> Value {
    json!({ "success": false, "value": Value::Null, "error": error.into() })
}

/// Nothing happened; ask again shortly (the SDK retries reads on `busy`).
pub fn busy_env(error: impl Into<String>) -> Value {
    json!({ "success": false, "busy": true, "value": Value::Null, "error": error.into() })
}

/// Refusals while the same kind of request already runs (approve_request).
pub const CLAIM_ALREADY_RUNNING: &str =
    "Your claim is already running. Wait for it to finish; nothing new was sent.";
pub const PROOF_ALREADY_RUNNING: &str =
    "A membership proof is already running. Wait for it to finish; nothing new was sent.";
pub const ENTRY_ALREADY_RUNNING: &str =
    "Your room entry is already being sent. Wait for it to finish; nothing new was sent.";
/// A request whose thread stopped on an internal error (a panic) (0.7.1).
pub const REQUEST_PANIC_WORDS: &str =
    "Something went wrong inside the app and this step stopped. Wait a minute, then try again.";

const STILL_SYNCING: &str = "The wallet is still syncing with the testnet; ask again shortly.";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ProviderData {
    #[serde(default)]
    grants: BTreeMap<String, GrantEntry>,
    #[serde(default)]
    nft_grants: BTreeMap<String, GrantEntry>,
    #[serde(default)]
    handle_secret: String,
    #[serde(default)]
    requests: Vec<SdkRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GrantEntry {
    accounts: Vec<String>,
    since: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SdkRequest {
    id: String,
    app: String,
    /// `connect` | `call` | `private_call` | `nft_list` | `membership_proof`
    kind: String,
    /// `pending` | `approved` | `running` | `sent` | `done` | `failed` | `rejected` | `expired` | `cancelled`
    state: String,
    created: u64,
    expires: u64,
    decided: Option<u64>,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    account: Option<String>,
    #[serde(default)]
    accounts: Vec<String>,
    #[serde(default)]
    program: Option<String>,
    #[serde(default)]
    collection: Option<String>,
    #[serde(default)]
    payload: Value,
    #[serde(default)]
    sheet: Value,
    #[serde(default)]
    phase: Option<String>,
    #[serde(default)]
    tx: Option<String>,
    #[serde(default)]
    block: Option<u64>,
    #[serde(default)]
    result: Value,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_code: Option<String>,
    /// Membership-proof sub-status (`{state, elapsed_seconds?, proof?, code?, plain_message?}`).
    #[serde(default)]
    proof_status: Value,
    #[serde(default)]
    proving_started_ms: Option<u64>,
    /// When a room entry's transaction went out (0.7.2).
    #[serde(default)]
    sent_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct SdkProvider {
    data_dir: PathBuf,
    state: Arc<Mutex<ProviderData>>,
    /// When the last background check of sent room entries started.
    entries_checked_ms: Arc<Mutex<u64>>,
}

impl SdkProvider {
    pub fn load(data_dir: PathBuf) -> Self {
        let path = data_dir.join("provider.json");
        let mut data: ProviderData = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if data.handle_secret.is_empty() {
            data.handle_secret = random_hex(32);
        }
        // Any request left "running" when the app restarted cannot still be running.
        for req in &mut data.requests {
            if req.state == "running" {
                if req.tx.as_deref().is_some_and(|t| !t.is_empty()) {
                    req.state = "sent".to_owned();
                } else {
                    req.state = "failed".to_owned();
                    req.error = Some("Stopped when the app closed.".to_owned());
                    if req.kind == "membership_proof" {
                        req.proof_status = json!({
                            "state": "failed",
                            "code": "ACCOUNT_BUSY",
                            "plain_message": "Stopped when the app closed. Try proving again."
                        });
                    }
                }
            }
        }
        Self {
            data_dir,
            state: Arc::new(Mutex::new(data)),
            entries_checked_ms: Arc::new(Mutex::new(0)),
        }
    }

    fn persist_locked(&self, data: &ProviderData) {
        if let Ok(bytes) = serde_json::to_vec_pretty(data) {
            let _ = write_private_atomic(&self.data_dir.join("provider.json"), &bytes);
        }
    }

    fn sweep_locked(data: &mut ProviderData, now: u64) {
        for req in &mut data.requests {
            if req.state == "pending" && req.expires <= now {
                req.state = "expired".to_owned();
                req.decided = Some(now);
                if req.kind == "membership_proof" {
                    req.proof_status = json!({ "state": "expired" });
                }
            }
        }
    }

    fn opaque_handle(secret: &str, app: &str, account: &str) -> String {
        if !account.starts_with("Private/") {
            return account.to_owned();
        }
        let mut h = Sha256::new();
        for part in [
            b"pioneers-nft-handle/v1".as_slice(),
            secret.as_bytes(),
            app.as_bytes(),
            account.as_bytes(),
        ] {
            h.update((part.len() as u32).to_le_bytes());
            h.update(part);
        }
        let digest = hex::encode(h.finalize());
        format!("Private/~{}", &digest[..40])
    }

    fn all_wallet_accounts(
        &self,
        cfg: &NetworkConfig,
        helper_override: Option<&Path>,
    ) -> Result<(String, String), String> {
        // Never waits for a helper run that has the wallet (a sync or proof can take minutes).
        let accts = wallet::accounts_now(&self.data_dir, cfg, helper_override)?;
        Ok((
            format!("Public/{}", accts.public),
            format!("Private/{}", accts.private),
        ))
    }

    fn app_request_view(req: &SdkRequest, now: u64) -> Value {
        if req.kind == "membership_proof" {
            let mut st = req.proof_status.clone();
            if st["state"].as_str() == Some("proving") {
                if let Some(started) = req.proving_started_ms {
                    st["elapsed_seconds"] = json!(now.saturating_sub(started) / 1000);
                }
            }
            return json!({
                "request": req.id,
                "kind": req.kind,
                "state": req.state,
                "created": req.created,
                "expires": req.expires,
                "decided": req.decided,
                "collection": req.collection,
                "status": st
            });
        }
        json!({
            "request": req.id,
            "kind": req.kind,
            "state": req.state,
            "created": req.created,
            "expires": req.expires,
            "decided": req.decided,
            "account": req.account,
            "accounts": req.accounts,
            "program": req.program,
            "phase": req.phase,
            "tx": req.tx,
            "block": req.block,
            "result": req.result,
            "error": req.error,
            "error_code": req.error_code
        })
    }

    // ── Public SDK methods ───────────────────────────────────────────────────

    pub fn get_config(&self, cfg: &NetworkConfig) -> Value {
        ok_env(json!({
            "sequencer": cfg.rpc,
            "names_sequencer": cfg.rpc,
            "zone": {
                "id": cfg.network_id,
                "zone_id": cfg.zone_id,
                "channel": cfg.channel,
                "home": true
            },
            "module_version": MODULE_VERSION,
            "features": [
                "request_access_with",
                "sent_state",
                "call_reads_clock",
                "private_call",
                "nft_list",
                "membership_proof",
                "membership_proof_onchain",
                "reverse"
            ],
            "wallet_sdk": {
                "name": WALLET_SDK_NAME,
                "version": WALLET_SDK_VERSION,
                "app": OWNER_APP
            }
        }))
    }

    pub fn request_access(
        &self,
        caller: &Caller,
        cfg: &NetworkConfig,
        helper_override: Option<&Path>,
        reason: &str,
        options_json: &str,
    ) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let clean_reason = clean_text(reason, MAX_SUMMARY_CHARS);
        let account_hint = if options_json.trim().is_empty() {
            None
        } else {
            match serde_json::from_str::<Value>(options_json) {
                Ok(v) if v.is_object() => {
                    for k in v.as_object().unwrap().keys() {
                        if k != "account_hint" {
                            return err_env(format!("request_access_with has no option '{k}'"));
                        }
                    }
                    v.get("account_hint")
                        .and_then(|x| x.as_str())
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                }
                _ => return err_env("options_json must be a JSON object"),
            }
        };

        let (pub_acct, priv_acct) = match self.all_wallet_accounts(cfg, helper_override) {
            Ok(pair) => pair,
            Err(e) => return err_env(e),
        };

        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::sweep_locked(&mut data, now);

        if let Some(grant) = data.grants.get(&app) {
            if !grant.accounts.is_empty() {
                return ok_env(json!({
                    "request": Value::Null,
                    "state": "approved",
                    "accounts": grant.accounts
                }));
            }
        }

        if let Some(existing) = data
            .requests
            .iter()
            .find(|r| r.app == app && r.kind == "connect" && r.state == "pending")
        {
            return ok_env(Self::app_request_view(existing, now));
        }

        if data
            .requests
            .iter()
            .filter(|r| r.app == app && r.state == "pending")
            .count()
            >= MAX_PENDING_PER_APP
        {
            return err_env("This app already has too many requests waiting for approval.");
        }

        let id = random_hex(16);
        let choices = vec![
            json!({ "account": pub_acct, "account_kind": "public", "ticked": account_hint.as_deref() == Some(pub_acct.as_str()) || account_hint.is_none() }),
            json!({ "account": priv_acct, "account_kind": "private", "ticked": true }),
        ];
        let req = SdkRequest {
            id: id.clone(),
            app: app.clone(),
            kind: "connect".to_owned(),
            state: "pending".to_owned(),
            created: now,
            expires: now + REQUEST_TTL_MS,
            decided: None,
            reason: clean_reason.clone(),
            summary: clean_reason.clone(),
            account: None,
            accounts: Vec::new(),
            program: None,
            collection: None,
            payload: json!({ "account_hint": account_hint }),
            sheet: json!({
                "title": "Share wallet accounts",
                "app": app,
                "reason": clean_reason,
                "choices": choices
            }),
            phase: None,
            tx: None,
            block: None,
            result: Value::Null,
            error: None,
            error_code: None,
            proof_status: Value::Null,
            proving_started_ms: None,
            sent_ms: None,
        };
        let view = Self::app_request_view(&req, now);
        data.requests.push(req);
        self.persist_locked(&data);
        ok_env(view)
    }

    pub fn granted_accounts(&self, caller: &Caller) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let accounts: Vec<Value> = data
            .grants
            .get(&app)
            .map(|g| {
                g.accounts
                    .iter()
                    .map(|a| {
                        let kind = if a.starts_with("Private/") {
                            "private"
                        } else {
                            "public"
                        };
                        json!({ "account": a, "account_kind": kind })
                    })
                    .collect()
            })
            .unwrap_or_default();
        ok_env(json!({
            "connected": !accounts.is_empty(),
            "accounts": accounts
        }))
    }

    pub fn account_balances(
        &self,
        caller: &Caller,
        cfg: &NetworkConfig,
        helper_override: Option<&Path>,
    ) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let granted: Vec<String> = {
            let data = self.state.lock().unwrap_or_else(|e| e.into_inner());
            data.grants
                .get(&app)
                .map(|g| g.accounts.clone())
                .unwrap_or_default()
        };
        if granted.is_empty() {
            return ok_env(json!([]));
        }
        // The last known status; a background sync brings newer balances (`updating`).
        sync::start_refresh(&self.data_dir, cfg, helper_override);
        let cached = sync::load(&self.data_dir);
        let updating = sync::refresh_state(&self.data_dir).running || !cached.fresh();
        let status: Result<Value, String> = if cached.known() {
            Ok(cached.status)
        } else {
            Err(STILL_SYNCING.to_owned())
        };
        let rows: Vec<Value> = granted
            .iter()
            .map(|acct| {
                let is_priv = acct.starts_with("Private/");
                let kind = if is_priv { "private" } else { "public" };
                match &status {
                    Ok(st) => {
                        let bal = if is_priv {
                            st["private_balance"].as_str().unwrap_or("0")
                        } else {
                            st["public_balance"].as_str().unwrap_or("0")
                        };
                        json!({
                            "account": acct,
                            "account_kind": kind,
                            "balance": bal,
                            "updating": updating,
                            "error": Value::Null
                        })
                    }
                    Err(e) => json!({
                        "account": acct,
                        "account_kind": kind,
                        "balance": Value::Null,
                        "updating": true,
                        "error": e
                    }),
                }
            })
            .collect();
        ok_env(Value::Array(rows))
    }

    pub fn drop_access(&self, caller: &Caller) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let revoked = data.grants.remove(&app).is_some();
        for req in &mut data.requests {
            if req.app == app && req.state == "pending" && req.kind != "membership_proof" {
                req.state = "cancelled".to_owned();
                req.decided = Some(now);
            }
        }
        self.persist_locked(&data);
        ok_env(json!({ "revoked": revoked }))
    }

    pub fn propose_private_call(
        &self,
        caller: &Caller,
        cfg: &NetworkConfig,
        account: &str,
        call_json: &str,
        summary: &str,
    ) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let acct = account.trim();
        if !acct.starts_with("Private/") {
            return err_env("account must be a granted Private/<id> account");
        }
        if parse_account_b58(acct).is_err() {
            return err_env("account is not a valid Private/<base58> account ID");
        }
        let call: Value = match serde_json::from_str::<Value>(call_json) {
            Ok(v) if v.is_object() => v,
            _ => return err_env("call_json must be a JSON object"),
        };
        let programs: Vec<String> = call["programs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if programs.is_empty() || programs.len() > 4 {
            return err_env("call_json.programs must list 1 to 4 program IDs");
        }
        for p in &programs {
            if parse_account_b58(p).is_err() {
                return err_env(format!("invalid program ID '{p}' in call_json.programs"));
            }
        }
        let clean_summary = clean_text(summary, MAX_SUMMARY_CHARS);

        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::sweep_locked(&mut data, now);
        let has_acct = data
            .grants
            .get(&app)
            .is_some_and(|g| g.accounts.iter().any(|a| a == acct));
        if !has_acct {
            return err_env("ask for access first (request_access), then propose it");
        }
        if data
            .requests
            .iter()
            .filter(|r| r.app == app && r.state == "pending")
            .count()
            >= MAX_PENDING_PER_APP
        {
            return err_env("This app already has too many requests waiting for approval.");
        }

        let id = random_hex(16);
        let root_prog = programs[0].clone();
        let req = SdkRequest {
            id: id.clone(),
            app: app.clone(),
            kind: "private_call".to_owned(),
            state: "pending".to_owned(),
            created: now,
            expires: now + REQUEST_TTL_MS,
            decided: None,
            reason: String::new(),
            summary: clean_summary.clone(),
            account: Some(acct.to_owned()),
            accounts: Vec::new(),
            program: Some(root_prog.clone()),
            collection: Some(cfg.collection.clone()),
            payload: call,
            sheet: json!({
                "title": "Approve private claim",
                "app": app,
                "account": acct,
                "programs": programs,
                "summary": clean_summary,
                "what_becomes_public": [
                    "One Logos Pioneers NFT is minted (supply counter increases by 1)",
                    "Your public account moves test LEZ into your private account if needed for fees"
                ],
                "what_stays_private": [
                    "Your private account ID does not appear in the claim transaction",
                    "Your NFT holding is stored privately"
                ],
                "proving_note": "Proving runs on this computer for several minutes (about 8 minutes and ~7.5 GB RAM without a GPU)."
            }),
            phase: Some("plan".to_owned()),
            tx: None,
            block: None,
            result: Value::Null,
            error: None,
            error_code: None,
            proof_status: Value::Null,
            proving_started_ms: None,
            sent_ms: None,
        };
        let view = Self::app_request_view(&req, now);
        data.requests.push(req);
        self.persist_locked(&data);
        ok_env(view)
    }

    pub fn propose_call(
        &self,
        caller: &Caller,
        cfg: &NetworkConfig,
        program_id: &str,
        accounts_json: &str,
        instruction_hex: &str,
        summary: &str,
    ) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let prog = match parse_account_b58(program_id) {
            Ok(p) => p,
            Err(e) => return err_env(format!("program_id: {e}")),
        };
        let accounts_val: Value = match serde_json::from_str::<Value>(accounts_json) {
            Ok(v) if v.is_array() => v,
            _ => return err_env("accounts_json must be a JSON array"),
        };
        let clean_hex = instruction_hex
            .trim()
            .strip_prefix("0x")
            .or_else(|| instruction_hex.trim().strip_prefix("0X"))
            .unwrap_or(instruction_hex.trim());
        let raw_bytes = match hex::decode(clean_hex) {
            Ok(b) if !b.is_empty() && b.len() <= 2048 => b,
            _ => return err_env("instruction_hex must be valid non-empty hex up to 2,048 bytes"),
        };
        let clean_summary = clean_text(summary, MAX_SUMMARY_CHARS);

        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::sweep_locked(&mut data, now);
        let pub_granted = data.grants.get(&app).and_then(|g| {
            g.accounts
                .iter()
                .find(|a| a.starts_with("Public/"))
                .cloned()
        });
        let Some(pub_acct) = pub_granted else {
            return err_env("ask for access first (request_access), then propose it");
        };

        // Decode Logos Pioneers Room::Act if targeting the room program.
        let room_decoded = if !cfg.room_program.trim().is_empty() && prog == cfg.room_program.trim()
        {
            match wallet::decode_room_act_hex(clean_hex) {
                Ok((slot_hex, message, username)) => Some((slot_hex, message, username)),
                Err(e) => return err_env(e),
            }
        } else {
            None
        };

        let id = random_hex(16);
        let sheet = if let Some((slot_hex, message, username)) = &room_decoded {
            let note_line = if message.is_empty() {
                "No note attached".to_owned()
            } else {
                format!("Your note: \"{message}\"")
            };
            let mut becomes_public = vec![format!("Your room account ({pub_acct})")];
            if !username.is_empty() {
                becomes_public.push(format!("Username: {username}"));
            }
            becomes_public.push(note_line);
            becomes_public.push(format!(
                "Your proof slot ({}…)",
                &slot_hex[..12.min(slot_hex.len())]
            ));
            json!({
                "title": "Approve room entry",
                "app": app,
                "account": pub_acct,
                "program": prog,
                "slot": slot_hex,
                "message": message,
                "username": username,
                "summary": clean_summary,
                "what_becomes_public": becomes_public,
                "what_stays_private": [
                    "Which Logos Pioneers NFT you hold",
                    "Which private account holds it"
                ]
            })
        } else {
            json!({
                "title": "Approve program call",
                "app": app,
                "account": pub_acct,
                "program": prog,
                "bytes_len": raw_bytes.len(),
                "summary": clean_summary
            })
        };

        let req = SdkRequest {
            id: id.clone(),
            app: app.clone(),
            kind: "call".to_owned(),
            state: "pending".to_owned(),
            created: now,
            expires: now + REQUEST_TTL_MS,
            decided: None,
            reason: String::new(),
            summary: clean_summary,
            account: Some(pub_acct),
            accounts: Vec::new(),
            program: Some(prog),
            collection: None,
            payload: json!({
                "accounts": accounts_val,
                "instruction_hex": clean_hex,
                "room_slot": room_decoded.as_ref().map(|(s, _, _)| s),
                "room_message": room_decoded.as_ref().map(|(_, m, _)| m),
                "room_username": room_decoded.as_ref().map(|(_, _, u)| u)
            }),
            sheet,
            phase: Some("pending".to_owned()),
            tx: None,
            block: None,
            result: Value::Null,
            error: None,
            error_code: None,
            proof_status: Value::Null,
            proving_started_ms: None,
            sent_ms: None,
        };
        let view = Self::app_request_view(&req, now);
        data.requests.push(req);
        self.persist_locked(&data);
        ok_env(view)
    }

    pub fn request_status(&self, caller: &Caller, cfg: &NetworkConfig, request_id: &str) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let rid = request_id.trim();
        let now = now_ms();

        self.settle_sent(cfg, &app, rid);

        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::sweep_locked(&mut data, now);
        match data.requests.iter().find(|r| r.id == rid && r.app == app) {
            Some(req) => ok_env(Self::app_request_view(req, now)),
            None => err_env("No such request for this app."),
        }
    }

    /// Settles a `sent` request of `app` once its transaction is on chain.
    fn settle_sent(&self, cfg: &NetworkConfig, app: &str, rid: &str) {
        let sent = {
            let data = self.state.lock().unwrap_or_else(|e| e.into_inner());
            data.requests
                .iter()
                .find(|r| r.id == rid && r.app == app && r.state == "sent")
                .cloned()
        };
        let Some(sent) = sent else { return };
        let Some(tx) = sent.tx.as_deref() else { return };
        // Read before the transaction: an entry that lands in between is then seen below.
        let passed = nonce_passed(cfg, &sent);
        let seen = rpc::check_tx_on_chain(&cfg.rpc, tx);
        if matches!(seen, Ok(None)) && passed {
            // Another transaction took this entry's place in the account's order, so it can never
            // land (0.7.2). Said only when a check a minute later still doesn't find it.
            self.update_req(rid, |r| {
                if r.state != "sent" {
                    return;
                }
                match r.payload["nonce_passed_ms"].as_u64() {
                    None => r.payload["nonce_passed_ms"] = json!(now_ms()),
                    Some(t) if now_ms().saturating_sub(t) >= NONCE_PASSED_WAIT_MS => {
                        r.state = "failed".to_owned();
                        r.error_code = Some("NOT_LANDED".to_owned());
                        r.error = Some(ENTRY_NOT_LANDED.to_owned());
                    }
                    Some(_) => {}
                }
            });
            return;
        }
        // The chain answered and doesn't have it, long after it was sent (0.7.2).
        if matches!(seen, Ok(None)) && is_entry(&sent) && entry_hold_over(&sent) {
            self.update_req(rid, |r| {
                if r.state == "sent" {
                    r.state = "failed".to_owned();
                    r.error_code = Some("NOT_LANDED".to_owned());
                    r.error = Some(ENTRY_NOT_LANDED.to_owned());
                }
            });
            return;
        }
        // A proof that expired before it reached a block is no use even if it lands now.
        if matches!(seen, Ok(None)) && proof_wait_over(&sent) {
            self.update_req(rid, |r| {
                if r.state == "sent" {
                    r.state = "failed".to_owned();
                    r.proof_status = json!({
                        "state": "failed",
                        "code": "NOT_LANDED",
                        "plain_message": PROOF_NOT_LANDED
                    });
                }
            });
            return;
        }
        if let Ok(Some(block_id)) = seen {
            // LEZ puts failed transactions in blocks too: only a room that knows the account
            // makes a landed entry a real one. If that can't be read, the next check asks again.
            let entered = match entry_in_room(cfg, &sent) {
                Ok(v) => v,
                Err(_) => return,
            };
            // A status read while this was on its way can't have it: stale before this says done.
            sync::mark_changed(&self.data_dir);
            self.update_req(rid, |r| {
                if r.state != "sent" {
                    return;
                }
                if entered == Some(false) {
                    r.block = Some(block_id);
                    r.state = "failed".to_owned();
                    r.error_code = Some("REVERTED".to_owned());
                    r.error = Some(ENTRY_REVERTED.to_owned());
                } else {
                    settle_landed(r, block_id, now_ms());
                }
            });
        }
    }

    pub fn cancel_request(&self, caller: &Caller, request_id: &str) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let rid = request_id.trim();
        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::sweep_locked(&mut data, now);
        let Some(req) = data
            .requests
            .iter_mut()
            .find(|r| r.id == rid && r.app == app)
        else {
            return err_env("No such request for this app.");
        };
        if req.state != "pending" {
            return err_env(format!("Cannot cancel a request in state '{}'.", req.state));
        }
        req.state = "cancelled".to_owned();
        req.decided = Some(now);
        if req.kind == "membership_proof" {
            req.proof_status = json!({ "state": "cancelled" });
        }
        let view = Self::app_request_view(req, now);
        self.persist_locked(&data);
        ok_env(view)
    }

    // ── LP-0001 NFT methods ──────────────────────────────────────────────────

    pub fn request_nft_access(
        &self,
        caller: &Caller,
        cfg: &NetworkConfig,
        helper_override: Option<&Path>,
        reason: &str,
    ) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let clean_reason = clean_text(reason, MAX_SUMMARY_CHARS);
        let (pub_acct, priv_acct) = match self.all_wallet_accounts(cfg, helper_override) {
            Ok(pair) => pair,
            Err(e) => return err_env(e),
        };
        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::sweep_locked(&mut data, now);

        if let Some(grant) = data.nft_grants.get(&app) {
            if !grant.accounts.is_empty() {
                let handles: Vec<String> = grant
                    .accounts
                    .iter()
                    .map(|a| Self::opaque_handle(&data.handle_secret, &app, a))
                    .collect();
                return ok_env(json!({
                    "request": Value::Null,
                    "state": "approved",
                    "accounts": handles
                }));
            }
        }

        let id = random_hex(16);
        let req = SdkRequest {
            id: id.clone(),
            app: app.clone(),
            kind: "nft_list".to_owned(),
            state: "pending".to_owned(),
            created: now,
            expires: now + REQUEST_TTL_MS,
            decided: None,
            reason: clean_reason.clone(),
            summary: clean_reason.clone(),
            account: None,
            accounts: Vec::new(),
            program: Some(cfg.nft_program.clone()),
            collection: Some(cfg.collection.clone()),
            payload: json!({}),
            sheet: json!({
                "title": "Share NFT list",
                "app": app,
                "reason": clean_reason,
                "discloses": "which NFTs these accounts hold, with their collections and metadata",
                "choices": [
                    { "account": pub_acct, "account_kind": "public", "ticked": false },
                    { "account": priv_acct, "account_kind": "private", "ticked": true }
                ]
            }),
            phase: None,
            tx: None,
            block: None,
            result: Value::Null,
            error: None,
            error_code: None,
            proof_status: Value::Null,
            proving_started_ms: None,
            sent_ms: None,
        };
        let view = Self::app_request_view(&req, now);
        data.requests.push(req);
        self.persist_locked(&data);
        ok_env(view)
    }

    pub fn granted_nfts(
        &self,
        caller: &Caller,
        cfg: &NetworkConfig,
        helper_override: Option<&Path>,
    ) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let (granted, secret) = {
            let data = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let accts = data
                .nft_grants
                .get(&app)
                .map(|g| g.accounts.clone())
                .unwrap_or_default();
            (accts, data.handle_secret.clone())
        };
        if granted.is_empty() {
            return err_env("ask for NFT list access first (request_nft_access)");
        }
        let handles: Vec<String> = granted
            .iter()
            .map(|a| Self::opaque_handle(&secret, &app, a))
            .collect();
        let has_private = granted.iter().any(|a| a.starts_with("Private/"));
        let mut nfts = Vec::new();
        if has_private {
            // The last known status; "not held" is only an answer once it is fresh.
            sync::start_refresh(&self.data_dir, cfg, helper_override);
            let cached = sync::load(&self.data_dir);
            let holds = cached.known() && cached.status["holds_nft"].as_bool() == Some(true);
            let can_sync = find_helper(&self.data_dir, helper_override).is_some();
            if !holds && !cached.fresh() && can_sync {
                return busy_env(STILL_SYNCING);
            }
            if holds {
                let priv_acct = granted
                    .iter()
                    .find(|a| a.starts_with("Private/"))
                    .cloned()
                    .unwrap_or_default();
                nfts.push(json!({
                    "program": cfg.nft_program,
                    "account": Self::opaque_handle(&secret, &app, &priv_acct),
                    "account_kind": "private",
                    "definition": cfg.collection,
                    "token": "copy",
                    "print_balance": 0,
                    "collection": {
                        "definition": cfg.collection,
                        "name": "Logos Pioneers",
                        "uri": cfg.art_cid
                    }
                }));
            }
        }
        ok_env(json!({
            "accounts": handles,
            "nfts": nfts
        }))
    }

    pub fn nft_membership(
        &self,
        caller: &Caller,
        cfg: &NetworkConfig,
        helper_override: Option<&Path>,
        program_id: &str,
        definition: &str,
    ) -> Value {
        let prog = match parse_account_b58(program_id) {
            Ok(p) => p,
            Err(e) => return err_env(format!("program_id: {e}")),
        };
        let def = match parse_account_b58(definition) {
            Ok(d) => d,
            Err(e) => return err_env(format!("definition: {e}")),
        };
        let listed = self.granted_nfts(caller, cfg, helper_override);
        if listed["success"].as_bool() != Some(true) {
            return listed;
        }
        let count = listed["value"]["nfts"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter(|n| {
                        n["program"].as_str() == Some(prog.as_str())
                            && n["definition"].as_str() == Some(def.as_str())
                    })
                    .count()
            })
            .unwrap_or(0);
        ok_env(json!({
            "member": count > 0,
            "count": count
        }))
    }

    pub fn drop_nft_access(&self, caller: &Caller) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let revoked = data.nft_grants.remove(&app).is_some();
        for req in &mut data.requests {
            if req.app == app && req.state == "pending" && req.kind == "nft_list" {
                req.state = "cancelled".to_owned();
                req.decided = Some(now);
            }
        }
        self.persist_locked(&data);
        ok_env(json!({ "revoked": revoked }))
    }

    // ── LP-0001 Membership Proofs (standalone; no account access needed) ─────

    pub fn request_membership_proof(
        &self,
        caller: &Caller,
        cfg: &NetworkConfig,
        request_json: &str,
    ) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let given: Value = match serde_json::from_str::<Value>(request_json) {
            Ok(v) if v.is_object() => v,
            _ => return err_env("a membership proof request is a JSON object"),
        };
        for key in given.as_object().unwrap().keys() {
            if ![
                "program",
                "collection",
                "purpose",
                "nonce",
                "ttl",
                "onchain",
            ]
            .contains(&key.as_str())
            {
                return err_env(format!(
                    "a membership proof request has no field {}",
                    clean_text(key, 30)
                ));
            }
        }
        let program = match parse_account_b58(given["program"].as_str().unwrap_or_default()) {
            Ok(p) => p,
            Err(_) => return err_env("program must be a base58 NFT program ID"),
        };
        let collection = match parse_account_b58(given["collection"].as_str().unwrap_or_default()) {
            Ok(c) => c,
            Err(_) => return err_env("collection must be written as its definition's account ID"),
        };
        let purpose = given["purpose"].as_str().unwrap_or_default();
        if purpose.chars().count() > MAX_PURPOSE_CHARS || purpose.chars().any(char::is_control) {
            return err_env(format!(
                "purpose is plain text of at most {MAX_PURPOSE_CHARS} characters"
            ));
        }
        let ttl = given["ttl"].as_u64().unwrap_or(DEFAULT_TTL_MS);
        if ttl == 0 || ttl > MAX_TTL_MS {
            return err_env("a pass lasts at most 24 hours");
        }

        let onchain = given.get("onchain").filter(|v| !v.is_null());
        let (mode, onchain_info, nonce_hex) = if let Some(oc) = onchain {
            if !oc.is_object() {
                return err_env("onchain must be a JSON object");
            }
            let consumer = match parse_account_b58(oc["consumer"].as_str().unwrap_or_default()) {
                Ok(c) => c,
                Err(_) => return err_env("onchain.consumer must be a base58 program ID"),
            };
            let actor = match parse_account_b58(oc["actor"].as_str().unwrap_or_default()) {
                Ok(a) => a,
                Err(_) => return err_env("onchain.actor must be a base58 public account ID"),
            };
            let sub_raw = oc["submission_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&cfg.submission_id);
            let sub = sub_raw.to_ascii_lowercase();
            if sub.len() != 64 || !sub.bytes().all(|b| b.is_ascii_hexdigit()) {
                return err_env("onchain.submission_id must be 64 hex characters");
            }
            let message_preview = oc["message"]
                .as_str()
                .map(|m| clean_text(m, 140))
                .unwrap_or_default();
            let username_preview = oc["username"]
                .as_str()
                .map(|u| u.trim().to_ascii_lowercase())
                .unwrap_or_default();
            if let Err(e) = wallet::validate_room_username(&username_preview) {
                return err_env(e);
            }
            (
                "onchain",
                json!({
                    "consumer": consumer,
                    "actor": actor,
                    "submission_id": sub,
                    "message_preview": message_preview,
                    // As written, for a page opened again while the proof is made (0.7.2).
                    "message": oc["message"].as_str().unwrap_or_default().chars().take(280).collect::<String>(),
                    "username_preview": username_preview
                }),
                String::new(),
            )
        } else {
            let nonce = given["nonce"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if nonce.len() != 64 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
                return err_env("the nonce is 32 random bytes as 64 hex characters");
            }
            ("offchain", Value::Null, nonce)
        };

        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::sweep_locked(&mut data, now);
        if data
            .requests
            .iter()
            .filter(|r| r.app == app && r.state == "pending")
            .count()
            >= MAX_PENDING_PER_APP
        {
            return err_env("This app already has too many requests waiting for approval.");
        }

        let id = random_hex(16);
        let what_becomes_public = if mode == "onchain" {
            let actor = onchain_info["actor"].as_str().unwrap_or_default();
            let username_preview = onchain_info["username_preview"]
                .as_str()
                .unwrap_or_default();
            let mut items = vec![format!("Your room account ({actor})")];
            if !username_preview.is_empty() {
                items.push(format!("Username: {username_preview}"));
            }
            items.push("Your room message (when you enter the room)".to_owned());
            items.push(
                "A fresh proof slot on chain (not linked to your private account)".to_owned(),
            );
            items
        } else {
            vec![
                format!("A pass showing you hold an NFT of collection {collection}"),
                "A fresh proof slot on chain for this app's request".to_owned(),
            ]
        };
        let sheet_username = onchain_info["username_preview"]
            .as_str()
            .unwrap_or_default()
            .to_owned();

        let req = SdkRequest {
            id: id.clone(),
            app: app.clone(),
            kind: "membership_proof".to_owned(),
            state: "pending".to_owned(),
            created: now,
            expires: now + REQUEST_TTL_MS,
            decided: None,
            reason: purpose.to_owned(),
            summary: purpose.to_owned(),
            account: None,
            accounts: Vec::new(),
            program: Some(program.clone()),
            collection: Some(collection.clone()),
            payload: json!({
                "mode": mode,
                "program": program,
                "collection": collection,
                "purpose": purpose,
                "nonce": nonce_hex,
                "ttl": ttl,
                "onchain": onchain_info
            }),
            sheet: json!({
                "title": "Prove you hold a Logos Pioneers NFT",
                "app": app,
                "mode": mode,
                "program": program,
                "collection": collection,
                "purpose": purpose,
                "username": sheet_username,
                "what_becomes_public": what_becomes_public,
                "what_stays_private": [
                    "Which Logos Pioneers NFT you hold",
                    "Which private account holds it",
                    "Your private balance"
                ],
                "proving_note": "Proving runs on this computer for several minutes (about 8 minutes and ~7.5 GB RAM without a GPU)."
            }),
            phase: None,
            tx: None,
            block: None,
            result: Value::Null,
            error: None,
            error_code: None,
            proof_status: json!({ "state": "awaiting-approval" }),
            proving_started_ms: None,
            sent_ms: None,
        };
        let view = Self::app_request_view(&req, now);
        data.requests.push(req);
        self.persist_locked(&data);
        ok_env(view)
    }

    pub fn membership_proof_status(
        &self,
        caller: &Caller,
        cfg: &NetworkConfig,
        request_id: &str,
    ) -> Value {
        let app = match caller.app_id() {
            Ok(a) => a,
            Err(e) => return err_env(e),
        };
        let rid = request_id.trim();
        let now = now_ms();

        self.settle_sent(cfg, &app, rid);

        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::sweep_locked(&mut data, now);
        match data
            .requests
            .iter()
            .find(|r| r.id == rid && r.app == app && r.kind == "membership_proof")
        {
            Some(req) => ok_env(Self::app_request_view(req, now)),
            None => err_env("No such membership proof request for this app."),
        }
    }

    // ── Owner-app approval methods (logos_pioneers / Host ONLY) ──────────────

    pub fn pending_requests(&self, caller: &Caller) -> Value {
        if !caller.is_owner() {
            return err_env("only the Logos Pioneers app can do this");
        }
        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::sweep_locked(&mut data, now);
        let list: Vec<Value> = data
            .requests
            .iter()
            .filter(|r| r.state == "pending")
            .map(|r| {
                json!({
                    "id": r.id,
                    "app": r.app,
                    "kind": r.kind,
                    "state": r.state,
                    "created": r.created,
                    "expires": r.expires,
                    "summary": r.summary,
                    "sheet": r.sheet
                })
            })
            .collect();
        self.persist_locked(&data);
        ok_env(Value::Array(list))
    }

    pub fn reject_request(&self, caller: &Caller, request_id: &str) -> Value {
        if !caller.is_owner() {
            return err_env("only the Logos Pioneers app can do this");
        }
        let rid = request_id.trim();
        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::sweep_locked(&mut data, now);
        let Some(req) = data.requests.iter_mut().find(|r| r.id == rid) else {
            return err_env("No such request.");
        };
        if req.state != "pending" {
            return err_env(format!("Request is already '{}'.", req.state));
        }
        req.state = "rejected".to_owned();
        req.decided = Some(now);
        if req.kind == "membership_proof" {
            req.proof_status = json!({ "state": "rejected" });
        }
        let view = Self::app_request_view(req, now);
        self.persist_locked(&data);
        ok_env(view)
    }

    pub fn approve_request(
        &self,
        caller: &Caller,
        cfg: NetworkConfig,
        helper_override: Option<PathBuf>,
        request_id: &str,
        accounts_csv: &str,
    ) -> Value {
        if !caller.is_owner() {
            return err_env("only the Logos Pioneers app can do this");
        }
        let rid = request_id.trim();
        let now = now_ms();
        let (kind, app, payload) = {
            let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
            Self::sweep_locked(&mut data, now);
            let Some(req) = data.requests.iter().find(|r| r.id == rid) else {
                return err_env("No such request.");
            };
            if req.state != "pending" {
                return err_env(format!("Request is already '{}'.", req.state));
            }
            (req.kind.clone(), req.app.clone(), req.payload.clone())
        };

        match kind.as_str() {
            "connect" | "nft_list" => {
                let (pub_acct, priv_acct) =
                    match self.all_wallet_accounts(&cfg, helper_override.as_deref()) {
                        Ok(pair) => pair,
                        Err(e) => return err_env(e),
                    };
                let chosen: Vec<String> = if accounts_csv.trim().is_empty() {
                    vec![pub_acct.clone(), priv_acct.clone()]
                } else {
                    let parsed: Vec<String> = accounts_csv
                        .split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| s == &pub_acct || s == &priv_acct)
                        .collect();
                    if parsed.is_empty() {
                        return err_env("Choose at least one wallet account to share.");
                    }
                    parsed
                };
                let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let entry = GrantEntry {
                    accounts: chosen.clone(),
                    since: now,
                };
                if kind == "connect" {
                    data.grants.insert(app.clone(), entry);
                } else {
                    data.nft_grants.insert(app.clone(), entry);
                }
                let secret = data.handle_secret.clone();
                let view = if let Some(req) = data.requests.iter_mut().find(|r| r.id == rid) {
                    req.state = "approved".to_owned();
                    req.decided = Some(now);
                    req.accounts = if kind == "nft_list" {
                        chosen
                            .iter()
                            .map(|a| Self::opaque_handle(&secret, &app, a))
                            .collect()
                    } else {
                        chosen
                    };
                    Self::app_request_view(req, now)
                } else {
                    return err_env("No such request.");
                };
                self.persist_locked(&data);
                ok_env(view)
            }
            "private_call" => {
                if !cfg.is_deployed() {
                    return err_env("Logos Pioneers is not deployed on this network yet.");
                }
                let prover = inspect_prover(&self.data_dir, &cfg, helper_override.as_deref());
                if !prover.ready {
                    return err_env(prover.message);
                }
                let view = {
                    let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    // One claim at a time: a second press would shield and claim again (0.7.1).
                    if Self::another_running(&data, rid, "private_call") {
                        return err_env(CLAIM_ALREADY_RUNNING);
                    }
                    let Some(req) = data.requests.iter_mut().find(|r| r.id == rid) else {
                        return err_env("No such request.");
                    };
                    // Checked again under this lock: two approvals of one request start it once.
                    if req.state != "pending" {
                        return err_env(format!("Request is already '{}'.", req.state));
                    }
                    req.state = "running".to_owned();
                    req.decided = Some(now);
                    req.phase = Some("simulate".to_owned());
                    let v = Self::app_request_view(req, now);
                    self.persist_locked(&data);
                    v
                };
                self.spawn_request(rid, move |provider, id| {
                    provider.exec_private_claim(id, &cfg, helper_override.as_deref());
                });
                ok_env(view)
            }
            "call" => {
                let prover = inspect_prover(&self.data_dir, &cfg, helper_override.as_deref());
                if prover.helper_outdated {
                    return err_env(prover.message);
                }
                let Some(slot_hex) = payload["room_slot"].as_str().map(str::to_owned) else {
                    return err_env(
                        "This built-in wallet only executes Logos Pioneers room calls.",
                    );
                };
                let Some(message) = payload["room_message"].as_str().map(str::to_owned) else {
                    return err_env("Missing room message in call payload.");
                };
                let username = payload["room_username"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let view = {
                    let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    // One room entry at a time (0.7.1).
                    if Self::another_running(&data, rid, "call") {
                        return err_env(ENTRY_ALREADY_RUNNING);
                    }
                    let Some(req) = data.requests.iter_mut().find(|r| r.id == rid) else {
                        return err_env("No such request.");
                    };
                    // Checked again under this lock: two approvals of one request start it once.
                    if req.state != "pending" {
                        return err_env(format!("Request is already '{}'.", req.state));
                    }
                    req.state = "running".to_owned();
                    req.decided = Some(now);
                    req.phase = Some("submit".to_owned());
                    let v = Self::app_request_view(req, now);
                    self.persist_locked(&data);
                    v
                };
                self.spawn_request(rid, move |provider, id| {
                    provider.exec_room_enter(
                        id,
                        &cfg,
                        helper_override.as_deref(),
                        &slot_hex,
                        &message,
                        &username,
                    );
                });
                ok_env(view)
            }
            "membership_proof" => {
                let prover = inspect_prover(&self.data_dir, &cfg, helper_override.as_deref());
                if !prover.ready {
                    return err_env(prover.message);
                }
                if payload["mode"].as_str() != Some("onchain") {
                    return err_env("Use an on-chain membership proof request for entering the Logos Pioneers room.");
                }
                let consumer = payload["onchain"]["consumer"]
                    .as_str()
                    .unwrap_or(&cfg.room_program)
                    .to_owned();
                let submission_id = payload["onchain"]["submission_id"]
                    .as_str()
                    .unwrap_or(&cfg.submission_id)
                    .to_owned();
                let ttl_ms = payload["ttl"].as_u64().unwrap_or(DEFAULT_TTL_MS);

                let view = {
                    let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    // One proof at a time: each one is minutes of proving and a paid send (0.7.1).
                    if Self::another_running(&data, rid, "membership_proof") {
                        return err_env(PROOF_ALREADY_RUNNING);
                    }
                    let Some(req) = data.requests.iter_mut().find(|r| r.id == rid) else {
                        return err_env("No such request.");
                    };
                    // Checked again under this lock: two approvals of one request start it once.
                    if req.state != "pending" {
                        return err_env(format!("Request is already '{}'.", req.state));
                    }
                    req.state = "running".to_owned();
                    req.decided = Some(now);
                    req.proof_status = json!({ "state": "checking" });
                    let v = Self::app_request_view(req, now);
                    self.persist_locked(&data);
                    v
                };
                self.spawn_request(rid, move |provider, id| {
                    provider.exec_membership_proof(
                        id,
                        &cfg,
                        helper_override.as_deref(),
                        &consumer,
                        &submission_id,
                        ttl_ms,
                    );
                });
                ok_env(view)
            }
            other => err_env(format!("Unsupported request kind '{other}'.")),
        }
    }

    /// Runs an approved request's work on its own thread through [`Self::run_request_guarded`].
    fn spawn_request<F>(&self, rid: &str, work: F)
    where
        F: FnOnce(&Self, &str) + Send + 'static,
    {
        let provider = self.clone();
        let id = rid.to_owned();
        std::thread::spawn(move || provider.run_request_guarded(&id, work));
    }

    /// Runs a request's work and catches a panic in it: the request then ends `failed` with a
    /// plain line instead of staying `running`, which would refuse every later claim, proof or
    /// entry ("already running") until the app restarts (0.7.1).
    pub(crate) fn run_request_guarded<F: FnOnce(&Self, &str)>(&self, rid: &str, work: F) {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(self, rid)));
        if res.is_err() {
            self.update_req(rid, |r| {
                if r.state != "running" {
                    return;
                }
                // Sent before it stopped: the status check reads the chain, as after a restart.
                if r.tx.as_deref().is_some_and(|t| !t.is_empty()) {
                    r.state = "sent".to_owned();
                } else {
                    r.state = "failed".to_owned();
                    r.error = Some(REQUEST_PANIC_WORDS.to_owned());
                    r.error_code = Some("INTERNAL".to_owned());
                    if r.kind == "membership_proof" {
                        r.proof_status = json!({
                            "state": "failed",
                            "code": "INTERNAL",
                            "plain_message": REQUEST_PANIC_WORDS
                        });
                    }
                }
            });
        }
    }

    /// Room entries sent and not settled, as (request, app).
    fn sent_entries(&self) -> Vec<(String, String)> {
        let data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        data.requests
            .iter()
            .filter(|r| {
                is_entry(r) && r.state == "sent" && r.tx.as_deref().is_some_and(|t| !t.is_empty())
            })
            .map(|r| (r.id.clone(), r.app.clone()))
            .collect()
    }

    /// Room proofs sent and not settled, as (request, app).
    fn sent_room_proofs(&self, cfg: &NetworkConfig) -> Vec<(String, String)> {
        let data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        data.requests
            .iter()
            .filter(|r| is_room_proof(r, cfg) && r.state == "sent" && !proof_wait_over(r))
            .filter(|r| r.tx.as_deref().is_some_and(|t| !t.is_empty()))
            .map(|r| (r.id.clone(), r.app.clone()))
            .collect()
    }

    /// Whether a room entry may still land: its helper is still at work (also when the page that
    /// asked for it was closed), or it was sent in the last [`ENTRY_HOLD`]. An older one is taken
    /// as lost, so it can't keep anyone out for good.
    fn entry_on_its_way(&self) -> bool {
        let data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        data.requests.iter().any(|r| {
            is_entry(r)
                && (r.state == "running"
                    || (r.state == "sent"
                        && r.tx.as_deref().is_some_and(|t| !t.is_empty())
                        && !entry_hold_over(r)))
        })
    }

    /// The room entry sent before this opening, for the page: `on_its_way` until it is settled
    /// and the wallet was read after it; `error` when it ended without entering. Checks the chain
    /// in the background, at most every [`ENTRY_CHECK_MS`].
    pub fn room_entry(&self, cfg: &NetworkConfig, wallet_fresh: bool) -> Value {
        let sent = self.sent_entries();
        if !sent.is_empty() {
            let mut last = self
                .entries_checked_ms
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if now_ms().saturating_sub(*last) >= ENTRY_CHECK_MS {
                *last = now_ms();
                let (provider, cfg) = (self.clone(), cfg.clone());
                std::thread::spawn(move || {
                    for (rid, app) in sent {
                        provider.settle_sent(&cfg, &app, &rid);
                    }
                });
            }
        }
        if self.entry_on_its_way() {
            return json!({ "on_its_way": true, "error": Value::Null, "proof": Value::Null });
        }
        let data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // A proof for the room still being made, or made and not used: a page opened again goes
        // on with it, so it is not paid for twice.
        let now = now_ms();
        let proof = data
            .requests
            .iter()
            .filter(|r| r.app == OWNER_APP && is_room_proof(r, cfg))
            .filter(|r| match r.state.as_str() {
                "running" => true,
                "sent" => !proof_wait_over(r),
                _ => proof_unused(&data, r, now),
            })
            .max_by_key(|r| r.created)
            .map(|r| {
                let mut v = Self::app_request_view(r, now);
                let asked = &r.payload["onchain"];
                // Asked by a version before 0.7.2: only the preview was kept.
                let note = asked["message"]
                    .as_str()
                    .or(asked["message_preview"].as_str());
                v["message"] = json!(note.unwrap_or_default());
                v
            });
        let newest = data
            .requests
            .iter()
            .filter(|r| is_entry(r))
            .max_by_key(|r| r.created);
        let landed_unread = !wallet_fresh && newest.is_some_and(|r| r.state == "done");
        let error = newest
            .filter(|r| {
                r.state == "failed"
                    && matches!(r.error_code.as_deref(), Some("REVERTED" | "NOT_LANDED"))
            })
            .and_then(|r| r.error.clone());
        json!({ "on_its_way": landed_unread, "error": error, "proof": proof })
    }

    /// Whether a request of `kind` other than `rid` is running now.
    fn another_running(data: &ProviderData, rid: &str, kind: &str) -> bool {
        data.requests
            .iter()
            .any(|r| r.id != rid && r.kind == kind && r.state == "running")
    }

    fn request_account(&self, id: &str) -> Option<String> {
        let data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let req = data.requests.iter().find(|r| r.id == id)?;
        req.account.clone()
    }

    fn update_req<F: FnOnce(&mut SdkRequest)>(&self, id: &str, f: F) {
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(req) = data.requests.iter_mut().find(|r| r.id == id) {
            f(req);
            self.persist_locked(&data);
        }
    }

    fn exec_private_claim(&self, id: &str, cfg: &NetworkConfig, helper_override: Option<&Path>) {
        let status = match wallet::read_wallet_status(&self.data_dir, cfg, helper_override) {
            Ok(s) => s,
            Err(e) => {
                self.update_req(id, |r| {
                    r.state = "failed".to_owned();
                    r.error = Some(e);
                });
                return;
            }
        };
        if status["holds_nft"].as_bool() == Some(true) {
            self.update_req(id, |r| {
                r.state = "done".to_owned();
                r.phase = Some("done".to_owned());
                r.result = json!({ "already_held": true, "holds_nft": true });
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

        let shield_amt = match wallet::plan_shield_amount(
            pub_bal,
            effective_priv,
            cfg.claim_fee_reserve,
            cfg.prove_fee_reserve,
            cfg.enter_fee_reserve,
            cfg.shield_fee_reserve,
        ) {
            Ok(a) => a,
            Err(e) => {
                self.update_req(id, |r| {
                    r.state = "failed".to_owned();
                    r.error_code = Some("fee_reserve".to_owned());
                    r.error = Some(e);
                });
                return;
            }
        };

        let mut shield_res = Value::Null;
        if shield_amt > 0 {
            self.update_req(id, |r| r.phase = Some("shield".to_owned()));
            match wallet::shield(&self.data_dir, cfg, helper_override, shield_amt) {
                Ok(v) => shield_res = v,
                Err(CliError::NotSeenYet { hash, .. }) => {
                    self.update_req(id, |r| {
                        r.state = "sent".to_owned();
                        r.tx = (!hash.is_empty()).then_some(hash);
                        r.error = None;
                    });
                    return;
                }
                Err(CliError::Failed(e)) => {
                    self.update_req(id, |r| {
                        r.state = "failed".to_owned();
                        r.error = Some(e);
                    });
                    return;
                }
            }
        }

        self.update_req(id, |r| r.phase = Some("prove".to_owned()));
        match wallet::claim_private(&self.data_dir, cfg, helper_override) {
            Ok(v) => {
                self.update_req(id, |r| {
                    r.state = "done".to_owned();
                    r.phase = Some("done".to_owned());
                    r.tx = v["tx"].as_str().map(str::to_owned);
                    r.block = v["block"].as_u64();
                    r.result = json!({ "claim": v, "shield": shield_res, "holds_nft": true });
                    r.error = None;
                });
            }
            Err(CliError::NotSeenYet { hash, .. }) => {
                self.update_req(id, |r| {
                    r.state = "sent".to_owned();
                    r.phase = Some("confirm".to_owned());
                    r.tx = (!hash.is_empty()).then_some(hash);
                    r.error = None;
                });
            }
            Err(CliError::Failed(e)) => {
                self.update_req(id, |r| {
                    r.state = "failed".to_owned();
                    r.error = Some(e);
                });
            }
        }
    }

    /// Answers room proof request `id` with an earlier proof for the same account and room that
    /// was never used. False when there is none.
    fn reuse_room_proof(&self, id: &str, cfg: &NetworkConfig) -> bool {
        let now = now_ms();
        let mut data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(asked) = data.requests.iter().find(|r| r.id == id) else {
            return false;
        };
        let (app, onchain) = (asked.app.clone(), asked.payload["onchain"].clone());
        let earlier = data
            .requests
            .iter()
            .filter(|r| r.id != id && r.app == app && is_room_proof(r, cfg))
            .filter(|r| {
                ["actor", "submission_id"]
                    .iter()
                    .all(|k| r.payload["onchain"][*k] == onchain[*k])
            })
            .filter(|r| r.proof_status["proof"]["gate"] == cfg.gate.as_str())
            .filter(|r| proof_unused(&data, r, now))
            .max_by_key(|r| r.created)
            .map(|r| (r.tx.clone(), r.block, r.proof_status.clone()));
        let Some((tx, block, proof_status)) = earlier else {
            return false;
        };
        let Some(req) = data.requests.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        req.state = "done".to_owned();
        req.tx = tx;
        req.block = block;
        req.proof_status = proof_status;
        self.persist_locked(&data);
        true
    }

    fn exec_membership_proof(
        &self,
        id: &str,
        cfg: &NetworkConfig,
        helper_override: Option<&Path>,
        consumer: &str,
        submission_id: &str,
        ttl_ms: u64,
    ) {
        // An entry sent earlier (also before the app was closed) may have landed by now: settle it
        // first, so that the status below counts it.
        let for_room = consumer == cfg.room_program.trim();
        if for_room {
            for (rid, app) in self.sent_entries() {
                self.settle_sent(cfg, &app, &rid);
            }
            // Before the wallet is read: the helper of that entry may still have it.
            if self.entry_on_its_way() {
                self.update_req(id, |r| {
                    r.state = "failed".to_owned();
                    r.proof_status = json!({
                        "state": "failed",
                        "code": "ENTRY_ON_ITS_WAY",
                        "plain_message": ENTRY_ON_ITS_WAY
                    });
                });
                return;
            }
            // The same for a proof that is out and not in a block yet.
            for (rid, app) in self.sent_room_proofs(cfg) {
                self.settle_sent(cfg, &app, &rid);
            }
            if !self.sent_room_proofs(cfg).is_empty() {
                self.update_req(id, |r| {
                    r.state = "failed".to_owned();
                    r.proof_status = json!({
                        "state": "failed",
                        "code": "PROOF_ON_ITS_WAY",
                        "plain_message": PROOF_ON_ITS_WAY
                    });
                });
                return;
            }
        }
        let status = match wallet::read_wallet_status(&self.data_dir, cfg, helper_override) {
            Ok(s) => s,
            Err(e) => {
                self.update_req(id, |r| {
                    r.state = "failed".to_owned();
                    r.proof_status = json!({
                        "state": "failed",
                        "code": "RPC_UNREACHABLE",
                        "plain_message": e
                    });
                });
                return;
            }
        };
        if status["holds_nft"].as_bool() != Some(true) {
            self.update_req(id, |r| {
                r.state = "failed".to_owned();
                r.proof_status = json!({
                    "state": "failed",
                    "code": "NOT_A_MEMBER",
                    "plain_message": "Your private account does not hold a Logos Pioneers NFT yet."
                });
            });
            return;
        }
        if let Some((code, words)) = room_needs_no_proof(cfg, consumer, &status["room"]) {
            self.update_req(id, |r| {
                r.state = "failed".to_owned();
                r.proof_status = json!({
                    "state": "failed",
                    "code": code,
                    "plain_message": words
                });
            });
            return;
        }
        // Already paid for and not used (the page was closed, or the entry never went out).
        if for_room && self.reuse_room_proof(id, cfg) {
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

        let shield_amt = match wallet::plan_shield_amount(
            pub_bal,
            effective_priv,
            cfg.prove_fee_reserve,
            0,
            cfg.enter_fee_reserve,
            cfg.shield_fee_reserve,
        ) {
            Ok(a) => a,
            Err(e) => {
                self.update_req(id, |r| {
                    r.state = "failed".to_owned();
                    r.proof_status = json!({
                        "state": "failed",
                        "code": "FEE_RESERVE",
                        "plain_message": e
                    });
                });
                return;
            }
        };
        if shield_amt > 0 {
            match wallet::shield(&self.data_dir, cfg, helper_override, shield_amt) {
                Ok(_) => {}
                Err(CliError::NotSeenYet { hash, message }) => {
                    self.update_req(id, |r| {
                        r.state = "sent".to_owned();
                        r.tx = (!hash.is_empty()).then_some(hash);
                        // The shield, not the proof: its landing is no proof (0.7.1).
                        r.proof_status = json!({
                            "state": "waiting-for-block",
                            "sent": "shield",
                            "plain_message": message
                        });
                    });
                    return;
                }
                Err(CliError::Failed(e)) => {
                    self.update_req(id, |r| {
                        r.state = "failed".to_owned();
                        r.proof_status = json!({
                            "state": "failed",
                            "code": "FEE_RESERVE",
                            "plain_message": e
                        });
                    });
                    return;
                }
            }
        }

        let started = now_ms();
        self.update_req(id, |r| {
            r.proving_started_ms = Some(started);
            r.proof_status = json!({ "state": "proving", "elapsed_seconds": 0 });
        });

        let (proved, sent_proof) = wallet::prove_onchain_sent(
            &self.data_dir,
            cfg,
            helper_override,
            consumer,
            submission_id,
            ttl_ms,
        );
        match proved {
            Ok(v) => {
                let proof = json!({
                    "gate": cfg.gate,
                    "slot": v["slot"],
                    "slot_account": v["slot_pda"],
                    "not_before": v["not_before"],
                    "expires_at": v["expires_at"],
                    "tx_hash": v["tx"],
                    "block": v["block"],
                    "pay_net_debit": v["pay_net_debit"],
                    "refund_pending": v["refund_pending"],
                    "dry_run_reserve": v["dry_run_reserve"]
                });
                self.update_req(id, |r| {
                    r.state = "done".to_owned();
                    r.tx = v["tx"].as_str().map(str::to_owned);
                    r.block = v["block"].as_u64();
                    r.proof_status = json!({ "state": "ready", "proof": proof });
                });
            }
            Err(CliError::NotSeenYet { hash, message }) => {
                self.update_req(id, |r| {
                    r.state = "sent".to_owned();
                    r.tx = (!hash.is_empty()).then_some(hash.clone());
                    // Kept for `settle_landed`, which makes the pass from it.
                    if let Some(sent) = sent_proof {
                        r.payload["sent_proof"] = json!({
                            "gate": cfg.gate,
                            "slot": sent["slot"],
                            "slot_account": sent["slot_pda"],
                            "not_before": sent["not_before"],
                            "expires_at": sent["expires_at"],
                            "tx_hash": hash
                        });
                    }
                    r.proof_status = json!({
                        "state": "waiting-for-block",
                        "sent": "proof",
                        "tx_hash": hash,
                        "plain_message": message
                    });
                });
            }
            Err(CliError::Failed(e)) => {
                let code = classify_proof_error(&e);
                self.update_req(id, |r| {
                    r.state = "failed".to_owned();
                    r.proof_status = json!({
                        "state": "failed",
                        "code": code,
                        "plain_message": e
                    });
                });
            }
        }
    }

    fn exec_room_enter(
        &self,
        id: &str,
        cfg: &NetworkConfig,
        helper_override: Option<&Path>,
        slot_hex: &str,
        message: &str,
        username: &str,
    ) {
        // Saved as it goes out, not when the helper returns (up to 45 minutes later): an app closed
        // in between must know this entry when it opens again (0.7.2).
        let on_send = |hash: &str| {
            self.update_req(id, |r| {
                r.tx = Some(hash.to_owned());
                r.phase = Some("confirm".to_owned());
                r.sent_ms = Some(now_ms());
            });
            // Read once it is out, so never below the entry's own: past this, it can't land. On
            // its own thread: the helper is still talking.
            let (provider, cfg, rid) = (self.clone(), cfg.clone(), id.to_owned());
            std::thread::spawn(move || {
                let account = provider.request_account(&rid);
                let Some(n) = account.and_then(|a| read_nonce(&cfg, &a)) else {
                    return;
                };
                provider.update_req(&rid, |r| r.payload["nonce_after_send"] = json!(n));
            });
        };
        match wallet::enter_room(
            &self.data_dir,
            cfg,
            helper_override,
            &cfg.room_program,
            slot_hex,
            message,
            username,
            &on_send,
        ) {
            Ok(v) => {
                self.update_req(id, |r| {
                    r.state = "done".to_owned();
                    r.phase = Some("done".to_owned());
                    r.tx = v["tx"].as_str().map(str::to_owned);
                    r.block = v["block"].as_u64();
                    r.result = v;
                    r.error = None;
                });
            }
            Err(CliError::NotSeenYet { hash, .. }) => {
                self.update_req(id, |r| {
                    r.state = "sent".to_owned();
                    r.phase = Some("confirm".to_owned());
                    if !hash.is_empty() {
                        r.tx = Some(hash);
                    }
                    r.error = None;
                });
            }
            Err(CliError::Failed(e)) => {
                self.update_req(id, |r| {
                    r.state = "failed".to_owned();
                    r.error = Some(if e.contains("but REVERTED") {
                        r.error_code = Some("REVERTED".to_owned());
                        ENTRY_REVERTED.to_owned()
                    } else {
                        // Never taken: the page must not tick "Post your entry" as done.
                        r.phase = Some("post".to_owned());
                        e
                    });
                });
            }
        }
    }
}

const MOVED_NOT_CLAIMED: &str =
    "Your LEZ has moved to your private account, but the claim hasn't started. Try again to claim.";
const MOVED_NOT_PROVED: &str =
    "Your LEZ has moved to your private account, but proving hasn't started. Try again to prove and enter.";
const PROOF_NOT_KEPT: &str =
    "Your proof landed, but its details weren't kept, so it can't be used. Try again to make a new one.";
const PROOF_TOO_LATE: &str = "Your proof landed too late to be used. Try again to make a new one.";

const ENTRY_REVERTED: &str =
    "Your room entry didn't go through: the username or the last place may have been taken first. Refresh, then try again.";

/// How long a sent room entry holds back a new paid proof: longer than the helper waits for its
/// block (45 minutes).
const ENTRY_HOLD: std::time::Duration = std::time::Duration::from_secs(60 * 60);
const ENTRY_CHECK_MS: u64 = 5_000;

const ENTRY_NOT_LANDED: &str =
    "Your room entry was sent but never arrived, so you're not in the room. Try again.";

/// Whether `r` is a room entry.
fn is_entry(r: &SdkRequest) -> bool {
    r.kind == "call" && r.payload["room_slot"].is_string()
}

/// Whether [`ENTRY_HOLD`] is over for a sent entry: it is taken as lost.
fn entry_hold_over(r: &SdkRequest) -> bool {
    let sent = r.sent_ms.or(r.decided).unwrap_or(r.created);
    now_ms().saturating_sub(sent) >= ENTRY_HOLD.as_millis() as u64
}

const PROOF_NOT_LANDED: &str =
    "Your proof was sent but never arrived, so it can't be used. Try again to make a new one.";

const PROOF_ON_ITS_WAY: &str =
    "Your earlier room proof was sent and may still arrive, so nothing new was sent. Try again in a few minutes: it checks that proof first.";

/// The sequencer moves a nonce only when it stores the block with the transaction that used it
/// (LEZ 0.4.1), so past the entry's nonce without the entry means it can't land. The wait covers
/// a node that is behind.
/// How long after another transaction took an entry's place the entry is given up.
const NONCE_PASSED_WAIT_MS: u64 = 60_000;
/// A proof with less time left than this is not used for a new entry.
const PROOF_TIME_LEFT_MS: u64 = 3 * 60_000;
/// A sent proof whose expiry is not known, or the move of LEZ before it, is given up after this
/// (the helper itself waits 45 minutes).
const PROOF_WAIT_MS: u64 = 60 * 60_000;

/// A public account's nonce on chain (None: not readable).
fn read_nonce(cfg: &NetworkConfig, account: &str) -> Option<u64> {
    let id = account.strip_prefix("Public/").unwrap_or(account);
    let within = std::time::Duration::from_secs(5);
    let v = rpc::raw_rpc_call_within(&cfg.rpc, "getAccount", json!([id]), within).ok()?;
    let n = &v["nonce"];
    n.as_u64()
        .or_else(|| n.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Whether the account of a sent entry has moved past the nonce it had once the entry was out.
fn nonce_passed(cfg: &NetworkConfig, r: &SdkRequest) -> bool {
    let Some(after_send) = r.payload["nonce_after_send"].as_u64() else {
        return false;
    };
    is_entry(r)
        && r.account
            .as_deref()
            .and_then(|a| read_nonce(cfg, a))
            .is_some_and(|n| n > after_send)
}

/// Whether `r` is a proof for this app's room.
fn is_room_proof(r: &SdkRequest, cfg: &NetworkConfig) -> bool {
    r.kind == "membership_proof"
        && r.payload["onchain"]["consumer"].as_str() == Some(cfg.room_program.trim())
}

/// Whether a sent proof can no longer be used, landed or not.
fn proof_wait_over(r: &SdkRequest) -> bool {
    if r.kind != "membership_proof" {
        return false;
    }
    match r.payload["sent_proof"]["expires_at"].as_u64() {
        Some(t) => now_ms() >= t,
        None => {
            let from = r.proving_started_ms.or(r.decided).unwrap_or(r.created);
            now_ms().saturating_sub(from) >= PROOF_WAIT_MS
        }
    }
}

/// Whether a landed proof is still good and no entry went out with its slot. An entry that
/// failed twice before it was sent gives the slot up: the slot may be the reason.
fn proof_unused(data: &ProviderData, r: &SdkRequest, now: u64) -> bool {
    let proof = &r.proof_status["proof"];
    let Some(slot) = proof["slot"].as_str().filter(|s| !s.is_empty()) else {
        return false;
    };
    let in_time = proof["expires_at"]
        .as_u64()
        .is_some_and(|t| t > now.saturating_add(PROOF_TIME_LEFT_MS));
    if r.state != "done" || !in_time {
        return false;
    }
    let mut failed = 0;
    for e in data.requests.iter().filter(|e| is_entry(e)) {
        let same = e.payload["room_slot"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(slot));
        if !same {
            continue;
        }
        if e.tx.as_deref().is_some_and(|t| !t.is_empty())
            || matches!(e.state.as_str(), "running" | "sent" | "done")
        {
            return false;
        }
        failed += u8::from(e.state == "failed");
    }
    failed < 2
}

const ENTRY_ON_ITS_WAY: &str =
    "Your earlier room entry was sent and may still arrive, so nothing new was sent. Try again in a few minutes: it checks that entry first.";

/// Why a proof for this app's room would be paid for nothing: the account is already in it, or it
/// is full. None for another program's proof. `room` is the helper's status, read just now.
fn room_needs_no_proof(
    cfg: &NetworkConfig,
    consumer: &str,
    room: &Value,
) -> Option<(&'static str, String)> {
    if consumer != cfg.room_program.trim() {
        return None;
    }
    if room["entered"].as_bool() == Some(true) {
        let words = crate::jobs::room_words(room["entry_number"].as_u64().unwrap_or(0));
        return Some((
            "ALREADY_ENTERED",
            format!("{words} No new proof is needed, and nothing was sent."),
        ));
    }
    (room["full"].as_bool() == Some(true)).then(|| {
        (
            "ROOM_FULL",
            "The room is full, so no proof was made and nothing was sent.".to_owned(),
        )
    })
}

/// Whether the room holds the account of a sent room entry (None: `req` is not a room entry).
fn entry_in_room(cfg: &NetworkConfig, req: &SdkRequest) -> Result<Option<bool>, String> {
    if req.kind != "call" || !req.payload["room_slot"].is_string() {
        return Ok(None);
    }
    let (Some(program), Some(account)) = (req.program.as_deref(), req.account.as_deref()) else {
        return Ok(None);
    };
    let actor = account.strip_prefix("Public/").unwrap_or(account);
    let marker = collections::actor_marker_pda(program, actor)?;
    let raw = collections::read_actor_state(&cfg.rpc, &marker, program)?;
    Ok(Some(raw.is_some_and(|b| {
        collections::decode_actor_marker_valid(&b)
    })))
}

/// Settles a `sent` request whose transaction landed in `block_id`. That transaction may only be
/// the move of LEZ to the private account made before the claim or the proof: then the claim or
/// proof never started, and the request ends saying so.
fn settle_landed(req: &mut SdkRequest, block_id: u64, now: u64) {
    req.block = Some(block_id);
    if req.kind != "membership_proof" {
        if req.phase.as_deref() == Some("shield") {
            req.state = "failed".to_owned();
            req.phase = Some("prove".to_owned());
            req.error_code = Some("not_started".to_owned());
            req.error = Some(MOVED_NOT_CLAIMED.to_owned());
        } else {
            req.state = "done".to_owned();
            req.phase = Some("done".to_owned());
        }
        return;
    }
    // Only a sent proof (not the move before it) has its hash in `proof_status`.
    let proof_sent = req.proof_status["tx_hash"].is_string();
    let mut proof = req.payload["sent_proof"].take();
    let has_slot = proof["slot"].as_str().is_some_and(|s| !s.is_empty());
    let in_time = proof["expires_at"].as_u64().is_some_and(|t| t > now);
    if proof_sent && has_slot && in_time {
        proof["block"] = json!(block_id);
        req.state = "done".to_owned();
        req.proof_status = json!({ "state": "ready", "proof": proof });
        return;
    }
    let (code, message) = match (proof_sent, has_slot) {
        (false, _) => ("NOT_STARTED", MOVED_NOT_PROVED),
        // A helper before this version doesn't print a late proof's slot.
        (true, false) => ("NOT_KEPT", PROOF_NOT_KEPT),
        (true, true) => ("OUT_OF_WINDOW", PROOF_TOO_LATE),
    };
    req.state = "failed".to_owned();
    req.proof_status = json!({ "state": "failed", "code": code, "plain_message": message });
}

fn classify_proof_error(msg: &str) -> &'static str {
    for code in [
        "NOT_A_MEMBER",
        "FEE_RESERVE",
        "ACCOUNT_BUSY",
        "OUT_OF_WINDOW",
        "PROVER_OUT_OF_MEMORY",
        "RPC_UNREACHABLE",
        "GATE_NOT_PINNED",
        "UNEXPECTED_OUTCOME",
    ] {
        if msg.contains(code) {
            return code;
        }
    }
    "UNEXPECTED_OUTCOME"
}

fn clean_text(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_owned()
    } else {
        trimmed.chars().take(max_chars).collect()
    }
}

fn random_hex(nbytes: usize) -> String {
    let mut buf = vec![0u8; nbytes];
    let _ = getrandom::getrandom(&mut buf);
    hex::encode(buf)
}

#[cfg(test)]
mod panic_guard_tests {
    use super::*;

    fn provider_with(reqs: Value) -> (SdkProvider, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "pio-sdk-guard-{}-{}",
            std::process::id(),
            random_hex(4)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let requests: Vec<SdkRequest> = serde_json::from_value(reqs).unwrap();
        let p = SdkProvider {
            data_dir: dir.clone(),
            state: Arc::new(Mutex::new(ProviderData {
                requests,
                ..ProviderData::default()
            })),
            entries_checked_ms: Arc::new(Mutex::new(0)),
        };
        (p, dir)
    }

    fn req(id: &str, kind: &str, tx: Option<&str>) -> Value {
        json!({
            "id": id, "app": "logos_pioneers", "kind": kind, "state": "running",
            "created": 1, "expires": u64::MAX, "decided": 1, "tx": tx
        })
    }

    #[test]
    fn a_panicking_request_thread_ends_failed_and_frees_the_one_at_a_time_guard() {
        let (p, dir) = provider_with(json!([
            req("p1", "membership_proof", None),
            req("c1", "private_call", Some("ab12")),
            req("n1", "call", None)
        ]));
        p.run_request_guarded("p1", |_, _| panic!("boom"));
        p.run_request_guarded("c1", |_, _| panic!("boom"));
        // A request that finished normally is left as it is.
        p.run_request_guarded("n1", |prov, id| {
            prov.update_req(id, |r| r.state = "done".to_owned())
        });
        let data = p.state.lock().unwrap();
        let p1 = data.requests.iter().find(|r| r.id == "p1").unwrap();
        assert_eq!(p1.state, "failed");
        assert_eq!(p1.proof_status["state"], "failed");
        assert_eq!(p1.proof_status["plain_message"], REQUEST_PANIC_WORDS);
        // Sent before it stopped: left for the chain check, like after a restart.
        let c1 = data.requests.iter().find(|r| r.id == "c1").unwrap();
        assert_eq!(c1.state, "sent");
        let n1 = data.requests.iter().find(|r| r.id == "n1").unwrap();
        assert_eq!(n1.state, "done");
        assert!(n1.error.is_none());
        assert!(!SdkProvider::another_running(
            &data,
            "p2",
            "membership_proof"
        ));
        assert!(!SdkProvider::another_running(&data, "c2", "private_call"));
        drop(data);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Finding 6: a late shield, or a late proof whose slot was not kept, is not "ready".
    #[test]
    fn a_late_shield_or_slotless_proof_ends_failed_not_ready() {
        let sent = |proof_status: Value| -> SdkRequest {
            serde_json::from_value(json!({
                "id": "s", "app": "logos_pioneers", "kind": "membership_proof", "state": "sent",
                "created": 1, "expires": u64::MAX, "decided": 1, "tx": "aa",
                "proof_status": proof_status
            }))
            .unwrap()
        };
        let mut shield = sent(json!({ "state": "waiting-for-block", "sent": "shield" }));
        settle_landed(&mut shield, 7, 1);
        assert_eq!(shield.state, "failed");
        assert_eq!(shield.proof_status["state"], "failed");
        assert_eq!(shield.proof_status["code"], "NOT_STARTED");
        assert_eq!(shield.proof_status["plain_message"], MOVED_NOT_PROVED);

        // A record from 0.7.0 (no "sent", no kept slot).
        let mut old = sent(json!({ "state": "waiting-for-block", "tx_hash": "bb" }));
        settle_landed(&mut old, 8, 1);
        assert_eq!(old.state, "failed");
        assert_eq!(old.proof_status["code"], "NOT_KEPT");
    }

    /// A sent room entry in a block is "done" only when the room knows the account.
    #[test]
    fn a_late_room_entry_that_reverted_is_not_done() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let room = bs58::encode([7u8; 32]).into_string();
        let actor = bs58::encode([9u8; 32]).into_string();
        let marker = collections::actor_marker_pda(&room, &actor).unwrap();
        // 0: the marker can't be read, 1: no marker, 2: marker there.
        let mode = Arc::new(AtomicUsize::new(0));
        let (mode_bg, room_bg) = (mode.clone(), room.clone());
        let server = crate::tests::spawn_http_server(move |_, body| {
            let call: Value = serde_json::from_str(body).unwrap();
            if call["method"] == "getTransaction" {
                return (200, json!({ "result": ["tx", 77] }).to_string());
            }
            assert_eq!(call["params"][0]["account_id"], json!(marker));
            let mut states = serde_json::Map::new();
            match mode_bg.load(Ordering::Relaxed) {
                0 => return (502, "down".to_owned()),
                1 => {}
                _ => {
                    let mut raw = vec![0u8; 41];
                    raw[0] = 1;
                    states.insert(room_bg.clone(), json!(raw));
                }
            }
            let data = json!({ "result": { "data": { "actor_states": states } } });
            (200, data.to_string())
        });
        let cfg = crate::tests::test_cfg(&server.url, &server.url);
        let entry = |id: &str| {
            let mut r = req(id, "call", Some("ab12"));
            r["state"] = json!("sent");
            r["account"] = json!(format!("Public/{actor}"));
            r["program"] = json!(room);
            r["payload"] = json!({ "room_slot": "aa" });
            r
        };
        let (p, dir) = provider_with(json!([entry("e1"), entry("e2")]));
        let state = |id: &str| {
            p.settle_sent(&cfg, "logos_pioneers", id);
            let data = p.state.lock().unwrap();
            let r = data.requests.iter().find(|r| r.id == id).unwrap();
            (r.state.clone(), r.error.clone())
        };
        assert_eq!(state("e1"), ("sent".to_owned(), None));
        assert_eq!(sync::load(&dir).changed_ms, 0);
        mode.store(1, Ordering::Relaxed);
        assert_eq!(
            state("e1"),
            ("failed".to_owned(), Some(ENTRY_REVERTED.to_owned()))
        );
        mode.store(2, Ordering::Relaxed);
        // A status read before the entry settled ("not entered") no longer counts as fresh.
        sync::save_status(&dir, now_ms(), &json!({ "room": { "entered": false } }));
        assert!(sync::load(&dir).fresh());
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(state("e2"), ("done".to_owned(), None));
        assert!(!sync::load(&dir).fresh());
        let _ = std::fs::remove_dir_all(dir);
    }
}
