// SPDX-License-Identifier: MIT OR Apache-2.0
//! `pioneers_core`: Core logic for the `logos_pioneers_core` Basecamp wallet module.
//!
//! Combines:
//! 1. Full **Names Wallet SDK 1.1** wallet implementation (including LP-0001 NFT list and
//!    standalone on-chain membership proofs) so Logos Pioneers talks to EITHER Names Wallet OR
//!    its built-in wallet through ONE SDK path.
//! 2. Non-SDK extras (`status`, `faucet`, `read`, `start`, `job`, `set_faucet_url`) for the
//!    faucet, read-only sequencer RPC proxy (so QML art & room list loaders work under Basecamp's
//!    deny-all QML network sandbox), and background operations.

pub mod art;
pub mod artlist;
pub mod collections;
pub mod config;
pub mod drawn;
pub mod draws;
pub mod faucet;
pub mod finisher;
pub mod jobs;
pub mod lns;
pub mod mints;
pub mod parts;
pub mod pieces;
pub mod portraits;
pub mod prover;
pub mod rpc;
pub mod sdk;
pub mod sends;
pub mod sync;
pub mod v6;
pub mod wallet;

#[cfg(test)]
mod darts_tests;
#[cfg(test)]
mod finisher_tests;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::art::ArtCache;
use crate::config::{validate_faucet_url, NetworkConfig, UserSettings, MODULE_VERSION};
use crate::jobs::JobStore;
use crate::prover::inspect_prover;
use crate::sdk::{Caller, ProofTools, SdkProvider};

/// The answer to another app that calls one of the owner-only methods below.
pub const OWNER_ONLY_MESSAGE: &str = "Only the Logos Pioneers app can do this.";

/// The faucet's gap between two top-ups of one account when its info doesn't say (24 h).
pub const TOPUP_DEFAULT_GAP_HOURS: u64 = 24;

/// `start`, `set_faucet_url`, `clear_pending_create` and `mark_post_copied` act for the wallet
/// (they send, spend, install the helper the wallet runs, or change settings), so only the
/// owner app (`logos_pioneers`) or the host may call them, as with `approve_request`. Since
/// 0.7.0 the module's `status`, `job`, `collections_state`, `faucet`, `prepare_picture` and
/// `topup` are owner-only too (the `*_as` methods): they show or use this wallet's accounts,
/// balances, holdings, jobs or local files.
pub fn refuse_unless_owner(caller: &Caller) -> Option<String> {
    (!caller.is_owner()).then(|| owner_only_refusal().to_string())
}

/// The code an owner-only method's refusal starts with (0.7.0).
pub const OWNER_ONLY_CODE: &str = "OWNER_ONLY";

/// The one answer every owner-only method gives another caller (0.7.0), whichever reply shape
/// the method has (`{ok, …}` or `{success, value, error}`): `error` is
/// "OWNER_ONLY: Only the Logos Pioneers app can do this." and `code` is `OWNER_ONLY`.
pub fn owner_only_refusal() -> serde_json::Value {
    json!({
        "ok": false,
        "success": false,
        "value": null,
        "code": OWNER_ONLY_CODE,
        "error": format!("{OWNER_ONLY_CODE}: {OWNER_ONLY_MESSAGE}")
    })
}

pub struct PioneersCore {
    data_dir: PathBuf,
    cfg: NetworkConfig,
    settings: UserSettings,
    helper_override: Option<PathBuf>,
    jobs: JobStore,
    sdk: SdkProvider,
    art_cache: ArtCache,
}

impl PioneersCore {
    pub fn new(data_dir: PathBuf) -> Self {
        let _ = config::ensure_private_dir(&data_dir);
        let cfg = NetworkConfig::load_for_dir(&data_dir);
        let settings = UserSettings::load(&data_dir);
        let jobs = JobStore::load(data_dir.clone());
        let sdk = SdkProvider::load(data_dir.clone());
        Self {
            data_dir,
            cfg,
            settings,
            helper_override: None,
            jobs,
            sdk,
            art_cache: ArtCache::default(),
        }
    }

    pub fn with_config(
        data_dir: PathBuf,
        cfg: NetworkConfig,
        helper_override: Option<PathBuf>,
    ) -> Self {
        let _ = config::ensure_private_dir(&data_dir);
        let settings = UserSettings::load(&data_dir);
        let jobs = JobStore::load(data_dir.clone());
        let sdk = SdkProvider::load(data_dir.clone());
        Self {
            data_dir,
            cfg,
            settings,
            helper_override,
            jobs,
            sdk,
            art_cache: ArtCache::default(),
        }
    }

    pub fn active_faucet_url(&self) -> String {
        if !self.settings.custom_faucet_url.trim().is_empty() {
            return self.settings.custom_faucet_url.trim().to_owned();
        }
        self.cfg.faucet_url.trim().to_owned()
    }

    // ── Names Wallet SDK 1.1 methods ─────────────────────────────────────────

    /// Public: no account, balance or holding. `membership_proof` (0.7.0) gives the gate,
    /// the collections this wallet proves and `prover` ("ready" / "installing" / "missing").
    pub fn get_config(&mut self) -> String {
        let tools = self.proof_tools();
        self.sdk.get_config(&self.cfg, &tools).to_string()
    }

    /// Whether the proving tools can make another app's off-chain proof now.
    pub fn proof_tools(&self) -> ProofTools {
        sdk::offchain_tools(
            &self.data_dir,
            &self.cfg,
            self.helper_override.as_deref(),
            self.jobs.install_running(),
        )
    }

    pub fn request_access(&mut self, caller: &Caller, reason: &str) -> String {
        self.sdk
            .request_access(
                caller,
                &self.cfg,
                self.helper_override.as_deref(),
                reason,
                "",
            )
            .to_string()
    }

    pub fn request_access_with(
        &mut self,
        caller: &Caller,
        reason: &str,
        options_json: &str,
    ) -> String {
        self.sdk
            .request_access(
                caller,
                &self.cfg,
                self.helper_override.as_deref(),
                reason,
                options_json,
            )
            .to_string()
    }

    pub fn granted_accounts(&mut self, caller: &Caller) -> String {
        self.sdk.granted_accounts(caller).to_string()
    }

    pub fn account_balances(&mut self, caller: &Caller) -> String {
        self.sdk
            .account_balances(caller, &self.cfg, self.helper_override.as_deref())
            .to_string()
    }

    pub fn propose_call(
        &mut self,
        caller: &Caller,
        program_id: &str,
        accounts_json: &str,
        instruction_hex: &str,
        summary: &str,
    ) -> String {
        self.sdk
            .propose_call(
                caller,
                &self.cfg,
                program_id,
                accounts_json,
                instruction_hex,
                summary,
            )
            .to_string()
    }

    pub fn propose_private_call(
        &mut self,
        caller: &Caller,
        account: &str,
        call_json: &str,
        summary: &str,
    ) -> String {
        self.sdk
            .propose_private_call(caller, &self.cfg, account, call_json, summary)
            .to_string()
    }

    pub fn request_status(&mut self, caller: &Caller, request_id: &str) -> String {
        self.sdk
            .request_status(caller, &self.cfg, request_id)
            .to_string()
    }

    pub fn cancel_request(&mut self, caller: &Caller, request_id: &str) -> String {
        self.sdk.cancel_request(caller, request_id).to_string()
    }

    pub fn drop_access(&mut self, caller: &Caller) -> String {
        self.sdk.drop_access(caller).to_string()
    }

    /// Read-only LNS reverse lookup through `getAccountView` (cached per session).
    /// Returns the Names Wallet SDK 1.1 envelope `{success, value: {name, display} | null, error}`.
    pub fn reverse(&mut self, account: &str) -> String {
        match lns::reverse_lookup(&self.cfg.rpc, &self.cfg.lns_registry, account) {
            Ok(Some(name)) => json!({
                "success": true,
                "value": { "name": name, "display": name },
                "error": null
            })
            .to_string(),
            Ok(None) => json!({
                "success": true,
                "value": null,
                "error": null
            })
            .to_string(),
            Err(e) => json!({
                "success": false,
                "value": null,
                "error": e
            })
            .to_string(),
        }
    }

    // ── LP-0001 NFT & Membership Proof SDK methods ───────────────────────────

    pub fn request_nft_access(&mut self, caller: &Caller, reason: &str) -> String {
        self.sdk
            .request_nft_access(caller, &self.cfg, self.helper_override.as_deref(), reason)
            .to_string()
    }

    pub fn granted_nfts(&mut self, caller: &Caller) -> String {
        self.sdk
            .granted_nfts(caller, &self.cfg, self.helper_override.as_deref())
            .to_string()
    }

    pub fn nft_membership(
        &mut self,
        caller: &Caller,
        program_id: &str,
        definition: &str,
    ) -> String {
        self.sdk
            .nft_membership(
                caller,
                &self.cfg,
                self.helper_override.as_deref(),
                program_id,
                definition,
            )
            .to_string()
    }

    pub fn nft_request_status(&mut self, caller: &Caller, request_id: &str) -> String {
        self.sdk
            .request_status(caller, &self.cfg, request_id)
            .to_string()
    }

    pub fn cancel_nft_request(&mut self, caller: &Caller, request_id: &str) -> String {
        self.sdk.cancel_request(caller, request_id).to_string()
    }

    pub fn drop_nft_access(&mut self, caller: &Caller) -> String {
        self.sdk.drop_nft_access(caller).to_string()
    }

    pub fn request_membership_proof(&mut self, caller: &Caller, request_json: &str) -> String {
        self.sdk
            .request_membership_proof(caller, &self.cfg, &self.proof_tools(), request_json)
            .to_string()
    }

    pub fn membership_proof_status(&mut self, caller: &Caller, request_id: &str) -> String {
        self.sdk
            .membership_proof_status(caller, &self.cfg, &self.proof_tools(), request_id)
            .to_string()
    }

    pub fn cancel_membership_proof(&mut self, caller: &Caller, request_id: &str) -> String {
        self.sdk.cancel_request(caller, request_id).to_string()
    }

    // ── Owner-app approval methods ───────────────────────────────────────────

    pub fn pending_requests(&mut self, caller: &Caller) -> String {
        let tools = self.proof_tools();
        self.sdk.pending_requests(caller, &tools).to_string()
    }

    pub fn approve_request(
        &mut self,
        caller: &Caller,
        request_id: &str,
        accounts_csv: &str,
    ) -> String {
        self.sdk
            .approve_request(
                caller,
                self.cfg.clone(),
                self.helper_override.clone(),
                self.jobs.install_running(),
                request_id,
                accounts_csv,
            )
            .to_string()
    }

    pub fn reject_request(&mut self, caller: &Caller, request_id: &str) -> String {
        self.sdk.reject_request(caller, request_id).to_string()
    }

    // ── Non-SDK extras (status, faucet, read, start, job, set_faucet_url) ────

    /// `status` for a module caller: owner only (0.7.0), it shows the wallet's accounts,
    /// balances and holding.
    pub fn status_as(&mut self, caller: &Caller) -> String {
        refuse_unless_owner(caller).unwrap_or_else(|| self.status())
    }

    /// `job` for a module caller: owner only (0.7.0).
    pub fn job_as(&mut self, caller: &Caller, id: &str) -> String {
        refuse_unless_owner(caller).unwrap_or_else(|| self.job(id))
    }

    /// `collections_state` for a module caller: owner only (0.7.0), it lists held copies.
    pub fn collections_state_as(&mut self, caller: &Caller) -> String {
        refuse_unless_owner(caller).unwrap_or_else(|| self.collections_state())
    }

    /// `faucet` for a module caller: owner only (0.7.0), it sends this wallet's account.
    pub fn faucet_as(&mut self, caller: &Caller, url_or_json: &str) -> String {
        refuse_unless_owner(caller).unwrap_or_else(|| self.faucet(url_or_json))
    }

    /// `prepare_picture` for a module caller: owner only (0.7.0), it reads a local file.
    pub fn prepare_picture_as(&mut self, caller: &Caller, path: &str) -> String {
        refuse_unless_owner(caller).unwrap_or_else(|| self.prepare_picture(path))
    }

    /// Proof top-up (0.7.0), owner only. `action`:
    /// - `info` (or empty): `GET {faucet}/topup` → `{ok, amount, min_hours_between, per_window,
    ///   window_days, per_day, paused, left_today}`.
    /// - `request`: `POST {faucet}/topup` for this wallet's public account → `{ok: true, code:
    ///   "SENT", words, account, amount, tx}`, or `{ok: false, code, words, retry_after?}` with
    ///   code TOO_SOON, WINDOW_LIMIT, NOT_A_PIONEER, DAILY_LIMIT, PAUSED, BUSY, … and plain
    ///   words for each.
    pub fn topup(&mut self, caller: &Caller, action: &str) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        let base = self.active_faucet_url();
        match action.trim() {
            "" | "info" => {
                let mut info = faucet::topup_info(&base);
                if info["ok"] == true {
                    let hours = info["min_hours_between"]
                        .as_str()
                        .and_then(|h| h.trim().parse::<u64>().ok())
                        .or_else(|| info["min_hours_between"].as_u64())
                        .unwrap_or(TOPUP_DEFAULT_GAP_HOURS);
                    if let Some(next) = self.next_topup_ms(hours) {
                        info["next_topup_ms"] = json!(next);
                    }
                }
                info.to_string()
            }
            "request" => {
                let Ok(acct) = wallet::accounts_now(
                    &self.data_dir,
                    &self.cfg,
                    self.helper_override.as_deref(),
                ) else {
                    return json!({
                        "ok": false,
                        "code": "NO_ACCOUNT",
                        "words": faucet::topup_words("NO_ACCOUNT")
                    })
                    .to_string();
                };
                let key = acct.public_initial_key.clone();
                let mut out = faucet::topup_request(&base, &acct.public, Some(&key));
                if out["ok"] == true {
                    sync::mark_changed(&self.data_dir);
                    self.settings.topup_sent_ms = jobs::now_ms();
                    self.settings.topup_account = acct.public.clone();
                    let _ = self.settings.save(&self.data_dir);
                    if let Some(next) = self.next_topup_ms(TOPUP_DEFAULT_GAP_HOURS) {
                        out["next_topup_ms"] = json!(next);
                    }
                }
                out.to_string()
            }
            _ => json!({
                "ok": false,
                "code": "BAD_REQUEST",
                "words": "Use topup(\"info\") or topup(\"request\")."
            })
            .to_string(),
        }
    }

    /// When this wallet's public account may ask for its next top-up (ms), if that is still to
    /// come: its last top-up from here plus the faucet's gap (`hours`).
    fn next_topup_ms(&self, hours: u64) -> Option<u64> {
        let sent = self.settings.topup_sent_ms;
        if sent == 0 {
            return None;
        }
        let account = wallet::known_accounts(&self.data_dir)?.public;
        if account.is_empty() || account != self.settings.topup_account {
            return None;
        }
        let next = sent.saturating_add(hours.saturating_mul(3_600_000));
        (next > jobs::now_ms()).then_some(next)
    }

    /// Answers at once from what is known: addresses from `accounts.json`, balances, holding and
    /// room from the last helper status (`sync`), and the network from this module's config. A
    /// helper sync runs in the background (`sync.running`) and the next call sees its result.
    pub fn status(&mut self) -> String {
        let prover = inspect_prover(&self.data_dir, &self.cfg, self.helper_override.as_deref());
        let wdir = wallet::wallet_dir(&self.data_dir);
        if prover.helper_installed {
            sync::start_refresh(&self.data_dir, &self.cfg, self.helper_override.as_deref());
        }
        let refresh = sync::refresh_state(&self.data_dir);
        let cached = sync::load(&self.data_dir);
        let st = &cached.status;
        let text = |key: &str| st[key].as_str().unwrap_or("0").to_owned();

        let accounts = wallet::known_accounts(&self.data_dir);
        let wallet_ready = accounts.is_some();
        let wallet_error = if wallet_ready || refresh.running {
            None
        } else {
            refresh.error.clone()
        };
        let accounts = accounts.unwrap_or(wallet::CachedAccounts {
            public: String::new(),
            public_initial_key: String::new(),
            private: String::new(),
        });
        let now = jobs::now_ms();

        let active_job = self
            .jobs
            .active_job()
            .map(|j| self.jobs.reconcile_not_seen(&j.id, &self.cfg).unwrap_or(j));

        let active_faucet = self.active_faucet_url();
        json!({
            "ok": true,
            "version": MODULE_VERSION,
            "wallet_dir": wdir.display().to_string(),
            "wallet_ready": wallet_ready,
            "wallet_error": wallet_error,
            "network": {
                "id": self.cfg.network_id,
                "label": self.cfg.network_label,
                "rpc": self.cfg.rpc,
                "zone_id": self.cfg.zone_id,
                "channel": self.cfg.channel,
                "deployed": self.cfg.is_deployed()
            },
            "programs": {
                "nft_program": self.cfg.nft_program,
                "gate": self.cfg.gate,
                "gate_image_id": self.cfg.gate_image_id,
                "mint_program": self.cfg.mint_program,
                "mint_program_v2": self.cfg.mint_program_v2,
                "mint_program_v3": self.cfg.mint_program_v3,
                "mint_program_v4": self.cfg.mint_program_v4,
                "mint_program_v5": self.cfg.mint_program_v5,
                "mint_program_v6": self.cfg.mint_program_v6,
                "mint_salt": self.cfg.mint_salt,
                "mint_staging": self.cfg.mint_staging,
                "mint_config": self.cfg.mint_config,
                "room_program": self.cfg.room_program,
                "room_state": self.cfg.room_state,
                "collection": self.cfg.collection,
                "submission_id": self.cfg.submission_id,
                "art_cid": self.cfg.art_cid,
                "chunk_programs": self.cfg.chunk_programs
            },
            "accounts": {
                "public": accounts.public,
                "public_initial_key": accounts.public_initial_key,
                "private": accounts.private
            },
            "balances": {
                "public": text("public_balance"),
                "private": text("private_balance"),
                "pending_private_native": text("pending_private_native"),
                "claim_reserve": self.cfg.claim_fee_reserve.to_string(),
                "prove_reserve": self.cfg.prove_fee_reserve.to_string(),
                "enter_reserve": self.cfg.enter_fee_reserve.to_string(),
                "full_run_needed": self.cfg.full_run_needed.to_string()
            },
            "holding": {
                "holds_nft": st["holds_nft"].as_bool().unwrap_or(false),
                "checked": cached.known() && st["holding_checked"].as_bool().unwrap_or(false)
            },
            "room": st["room"].clone(),
            "room_entry": self.sdk.room_entry(&self.cfg, cached.known() && cached.fresh()),
            // Balances, holding and room above are as of `synced_at_ms` (`known`: ever read;
            // `fresh`: read after this wallet's last transaction).
            "sync": {
                "running": refresh.running,
                "elapsed_seconds": if refresh.running { now.saturating_sub(refresh.started_ms) / 1000 } else { 0 },
                "known": cached.known(),
                "fresh": cached.fresh(),
                "synced_at_ms": cached.synced_at_ms,
                // When the last sync ended, failed or not: `error` is as of then.
                "finished_ms": refresh.finished_ms,
                "wallet_busy": !refresh.running && wallet::wallet_busy(&self.data_dir),
                "error": refresh.error
            },
            "syncing": refresh.running,
            "synced_at_ms": cached.synced_at_ms,
            "faucet_url": active_faucet,
            "faucet_default_url": self.cfg.faucet_url,
            "faucet_custom": !self.settings.custom_faucet_url.trim().is_empty(),
            "post_copied": self.settings.post_copied,
            "helper_outdated": prover.helper_outdated,
            "prover": prover,
            "active_job": active_job,
            // 0.7.1: the create or claim still running, if any, so a reopened app follows it
            // (the newest job of any op, such as the helper check on open, can hide it).
            "collection_job": self.jobs.running_collection_job().map(|j| json!({
                "id": j.id,
                "op": j.op,
                "state": j.state,
                "step": j.step,
                "words": j.words,
                "result": j.result
            }))
        })
        .to_string()
    }

    pub fn faucet(&mut self, url_or_json: &str) -> String {
        // Never waits for a helper run that has the wallet (a sync or proof can take minutes).
        let default_target =
            wallet::accounts_now(&self.data_dir, &self.cfg, self.helper_override.as_deref())
                .ok()
                .map(|a| {
                    if !a.public_initial_key.trim().is_empty() {
                        a.public_initial_key
                    } else {
                        a.public
                    }
                });

        let configured = self.active_faucet_url();
        match faucet::parse_faucet_arg(url_or_json, &configured, default_target.as_deref()) {
            Ok((url, acct)) => faucet::request_faucet(&url, &acct).to_string(),
            Err(e) => json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn read(&mut self, method: &str, params_json: &str) -> String {
        rpc::read_rpc(&self.cfg.rpc, method, params_json).to_string()
    }

    /// Loads, verifies (ChunkTech Merkle + SHA-256 + magic), and decodes the collection art as
    /// RGBA8 pixels `{width, height, rgba_b64, ...}` scaled to at most `side` (default/max 480),
    /// cached per CID for the session. Returns the Names Wallet SDK envelope `{success, value, error}`.
    pub fn art_pixels(&mut self, side: &str) -> String {
        match art::load_art_pixels(&self.cfg, &mut self.art_cache, side) {
            Ok(value) => json!({
                "success": true,
                "value": value,
                "error": null
            })
            .to_string(),
            Err(e) => json!({
                "success": false,
                "value": null,
                "error": e
            })
            .to_string(),
        }
    }

    /// Validates a Logos Pioneers room username (LNS label rules), checks the room's
    /// `username_marker_pda` via `getAccountView`, and checks forward LNS status via `lns.rs`.
    /// Returns both top-level `{valid, error, taken, taken_by, lns, ...}` and SDK `{success, value}`.
    pub fn username_check(&mut self, name: &str) -> String {
        let normalized = name.trim().to_ascii_lowercase();
        if let Err(err) = wallet::validate_username_label(&normalized) {
            let val = json!({
                "name": normalized,
                "valid": false,
                "error": err,
                "taken": false,
                "taken_by": Value::Null,
                "taken_actor": Value::Null,
                "room_error": Value::Null,
                "lns": { "status": "skipped", "error": Value::Null }
            });
            return json!({
                "ok": true,
                "success": true,
                "name": val["name"],
                "valid": false,
                "error": val["error"],
                "taken": false,
                "taken_by": Value::Null,
                "taken_actor": Value::Null,
                "room_error": Value::Null,
                "lns": val["lns"],
                "value": val
            })
            .to_string();
        }

        let (taken, taken_by, taken_actor, room_error) = match wallet::read_username_marker(
            &self.cfg.rpc,
            &self.cfg.room_program,
            &normalized,
        ) {
            Ok(Some((num, actor))) => (true, Some(num), Some(actor), None),
            Ok(None) => (false, None, None, None),
            Err(e) => (false, None, None, Some(e)),
        };

        let lns_val = if taken {
            json!({ "status": "skipped", "error": Value::Null })
        } else {
            match lns::forward_status(&self.cfg.rpc, &self.cfg.lns_registry, &normalized) {
                Ok(st) => json!({ "status": st.as_str(), "error": Value::Null }),
                Err(e) => json!({ "status": "error", "error": e }),
            }
        };

        let val = json!({
            "name": normalized,
            "valid": true,
            "error": "",
            "taken": taken,
            "taken_by": taken_by,
            "taken_actor": taken_actor,
            "room_error": room_error,
            "lns": lns_val
        });
        json!({
            "ok": true,
            "success": true,
            "name": val["name"],
            "valid": true,
            "error": "",
            "taken": taken,
            "taken_by": taken_by,
            "taken_actor": taken_actor,
            "room_error": room_error,
            "lns": val["lns"],
            "value": val
        })
        .to_string()
    }

    pub fn start(&mut self, caller: &Caller, op: &str, args_json: &str) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        let mut cfg = self.cfg.clone();
        cfg.faucet_url = self.active_faucet_url();
        self.jobs
            .start_job(op, args_json, cfg, self.helper_override.clone())
            .to_string()
    }

    pub fn job(&mut self, id: &str) -> String {
        let trimmed = id.trim();
        let rec = self
            .jobs
            .reconcile_not_seen(trimmed, &self.cfg)
            .or_else(|| self.jobs.get(trimmed));
        match rec {
            Some(j) => json!({
                "ok": true,
                "id": j.id,
                "op": j.op,
                "state": j.state,
                "step": j.step,
                "words": j.words,
                "tx": j.tx,
                "block": j.block,
                "result": j.result,
                "error": j.error,
                "started_ms": j.started_ms,
                "updated_ms": j.updated_ms
            })
            .to_string(),
            None => json!({
                "ok": false,
                "error": format!("No job with id '{trimmed}'.")
            })
            .to_string(),
        }
    }

    /// Remembers that the "Share on X" post was copied for `account` (step 4 done; it stays done
    /// after a restart). `status` lists these accounts as `post_copied`.
    pub fn mark_post_copied(&mut self, caller: &Caller, account: &str) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        let acct = account.trim();
        let valid = !acct.is_empty()
            && acct.len() <= 200
            && acct
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | ':' | '.'));
        if !valid {
            return json!({ "ok": false, "error": "Not an account address." }).to_string();
        }
        if !self.settings.post_copied.iter().any(|a| a == acct) {
            self.settings.post_copied.push(acct.to_owned());
            let extra = self
                .settings
                .post_copied
                .len()
                .saturating_sub(config::POST_COPIED_MAX);
            self.settings.post_copied.drain(..extra);
            if let Err(e) = self.settings.save(&self.data_dir) {
                return json!({ "ok": false, "error": e }).to_string();
            }
        }
        json!({ "ok": true, "account": acct, "post_copied": true }).to_string()
    }

    pub fn set_faucet_url(&mut self, caller: &Caller, url: &str) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        let trimmed = url.trim();
        if trimmed.is_empty() {
            self.settings.custom_faucet_url.clear();
            if let Err(e) = self.settings.save(&self.data_dir) {
                return json!({ "ok": false, "error": e }).to_string();
            }
            return json!({
                "ok": true,
                "faucet_url": self.active_faucet_url(),
                "custom": false
            })
            .to_string();
        }
        match validate_faucet_url(trimmed) {
            Ok(valid) => {
                self.settings.custom_faucet_url = valid.clone();
                if let Err(e) = self.settings.save(&self.data_dir) {
                    return json!({ "ok": false, "error": e }).to_string();
                }
                json!({
                    "ok": true,
                    "faucet_url": valid,
                    "custom": true
                })
                .to_string()
            }
            Err(e) => json!({ "ok": false, "error": e }).to_string(),
        }
    }

    // ── Pioneers Collections methods ─────────────────────────────────────────

    /// Fetches listed collections from `{faucetUrl}/collections` and re-verifies every entry
    /// on chain (MintState, PDAs, NftState::Definition, creator room ActorMarker), dropping any
    /// that fail and capping at 200 entries.
    pub fn collections_list(&mut self) -> String {
        // The app asks for the copies next, and which pieces they are takes some seconds to read.
        drawn::warm(&self.data_dir, &self.cfg);
        let active_faucet = self.active_faucet_url();
        // Whether the add form may offer one picture per copy (mint v2 set + helper 0.3.0).
        let helper_ready = !self.cfg.mint_program_v2.trim().is_empty()
            && crate::prover::helper_supports_per_copy(
                &self.data_dir,
                self.helper_override.as_deref(),
            );
        // A game's earlier Finisher collection shows only when this wallet holds a copy (0.9.0).
        let held: std::collections::BTreeSet<String> =
            collections::CollectionsLocalState::load(&self.data_dir)
                .copies
                .into_iter()
                .map(|c| c.config)
                .collect();
        collections::fetch_and_verify_collections_held(
            &self.cfg,
            &active_faucet,
            helper_ready,
            collections::READ_BUDGET,
            &held,
        )
        .to_string()
    }

    /// Returns this wallet's held copies (each re-checked on chain via `getAccountView`), any
    /// resumable `pending_create` state, and `sent_claims`: the collections whose claim was sent
    /// and isn't seen on chain yet, which Claim follows instead of claiming again (0.8.0). A copy
    /// says `block_pending` while the block the referee printed it in is still being looked for
    /// in the background (0.9.0).
    pub fn collections_state(&mut self) -> String {
        // A claim that landed after the app stopped following it shows here too (0.7.1).
        let rpc_url = self.cfg.rpc.trim().to_owned();
        if !rpc_url.is_empty() {
            self.jobs
                .recover_landed_claims_with(&self.cfg.nft_program, |a, p| {
                    collections::read_actor_state(&rpc_url, a, p)
                });
        }
        let mut state = collections::load_verified_local_state(&self.data_dir, &self.cfg);
        // Following one sends nothing, so without the proving tools the app keeps its Claim on.
        state["sent_claims"] = Value::Array(self.jobs.sent_claims_with(
            &self.cfg.nft_program,
            jobs::now_ms(),
            |a, p| collections::read_actor_state(&rpc_url, a, p),
        ));
        // An NFT being sent says so, and the ones sent away are listed apart (0.9.0).
        let mut copies = match state["copies"].take() {
            Value::Array(c) => c,
            _ => Vec::new(),
        };
        state["sent_copies"] = Value::Array(sends::follow_with(
            &self.data_dir,
            &self.cfg,
            &mut copies,
            |a, p| collections::read_actor_state(&rpc_url, a, p),
        ));
        state["copies"] = Value::Array(copies);
        // Prompt claims cut off around their send are told after a restart too (0.8.3).
        let mut sent = mints::on_their_way(&self.data_dir, jobs::now_ms());
        sent.extend(drawn::on_their_way(&self.data_dir, jobs::now_ms()));
        state["sent_prompts"] = Value::Array(sent);
        state.to_string()
    }

    /// Finisher NFTs (0.7.2), owner only. `op`:
    /// - `quote` (args: the `lez.game.finish` params): checks the run, the game on the referee's
    ///   list and its collection on chain, and says what claiming costs; nothing is paid.
    /// - `status` (args `{game_id}`): how an accepted claim stands; records the copy once it is
    ///   printed and seen on chain.
    /// - `claims`: every saved claim (an unfinished one shows Try again).
    /// - `balance`: what the main account holds now (the sheet after a payment).
    /// - `copies` (args `{game_id}`, 0.8.1): the referee's list of the game's printed Completion
    ///   copies (`GET <faucet>/finisher/copies?game=…`), each entry checked as a note is; bad
    ///   ones are left out and counted in `dropped`. A 404 answers `{ok: true, copies: [],
    ///   none: true}`. Asked only when a collection view opens or its Refresh is pressed. 0.9.0:
    ///   also version 2 lists (a Finisher collection whose copies have labelled rows), and a
    ///   held copy with no block takes the list's when the chain can't give it.
    ///
    /// Every quote carries `answer` (`{ok, state, message, replay_cid, number}`) for an answer
    /// that ends the request (a refusal, a claim already accepted, or one running now).
    ///
    /// The claim itself is the background job `start("finisher_claim", …)`.
    pub fn finisher(&mut self, caller: &Caller, op: &str, args_json: &str) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        let args: Value = if args_json.trim().is_empty() {
            json!({})
        } else {
            match serde_json::from_str(args_json) {
                Ok(v) => v,
                Err(_) => {
                    return json!({ "ok": false, "message": "Logos Pioneers could not read this request." })
                        .to_string()
                }
            }
        };
        let mut cfg = self.cfg.clone();
        cfg.faucet_url = self.active_faucet_url();
        match op.trim() {
            "quote" => {
                let running = self.jobs.running_finisher_game();
                jobs::finisher_quote(
                    &self.data_dir,
                    &cfg,
                    self.helper_override.as_deref(),
                    &args,
                    running.as_deref(),
                )
            }
            "balance" => jobs::finisher_balance(&self.data_dir, &cfg),
            "status" => {
                jobs::finisher_poll(&self.data_dir, &cfg, args["game_id"].as_str().unwrap_or(""), true)
            }
            "claims" => jobs::finisher_claims(&self.data_dir),
            "copies" => finisher::copies_answer_for(Some(&self.data_dir), &cfg.faucet_url, &args),
            other => json!({
                "ok": false,
                "error": format!("Unknown finisher operation '{other}'. Expected quote, status, claims, balance, or copies.")
            }),
        }
        .to_string()
    }

    /// Without a prompt the collection is a random one (`drawn.rs`).
    ///
    /// NFTs made from a prompt (0.10.0), owner only. `op` `quote` (args `{config, prompt}`): checks
    /// the prompt, the collection and whether its words are free, and says what claiming costs;
    /// nothing is paid. `claimed` (args `{config, holding}`): a random collection's landed claim as
    /// it stands now. The claim itself is the background job `start("prompt_claim", …)`. Every
    /// reply that ends the request carries `answer` for the app that asked.
    pub fn mint(&mut self, caller: &Caller, op: &str, args_json: &str) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        let args: Value = serde_json::from_str(args_json).unwrap_or(Value::Null);
        match op.trim() {
            "quote" if drawn::is_asked(&self.cfg, &args) => drawn::quote(
                &self.data_dir,
                &self.cfg,
                self.helper_override.as_deref(),
                &args,
            ),
            "quote" => mints::quote(
                &self.data_dir,
                &self.cfg,
                self.helper_override.as_deref(),
                &args,
            ),
            "claimed" => drawn::claimed(&self.data_dir, &self.cfg, &args),
            other => json!({ "ok": false, "error": format!("Unknown mint operation '{other}'.") }),
        }
        .to_string()
    }

    /// Which rows of a mint v6 collection have been drawn (docs/DRAW-READ.md), for any app.
    pub fn draws(&mut self, config: &str) -> String {
        draws::all(&self.data_dir, &self.cfg, config).to_string()
    }

    /// The row of one claim of a mint v6 collection (docs/DRAW-READ.md), for any app.
    pub fn draw_row(&mut self, config: &str, number: &str) -> String {
        draws::one(&self.data_dir, &self.cfg, config, number).to_string()
    }

    /// The picture of a claimed piece as a PNG (docs/DRAW-READ.md), for any app.
    pub fn piece_png(&mut self, config: &str, row: &str) -> String {
        pieces::piece_png(&self.data_dir, &self.cfg, &mut self.art_cache, config, row).to_string()
    }

    /// The same PNG, written into the person's Downloads folder as a new file, for any app.
    pub fn piece_save(&mut self, config: &str, row: &str) -> String {
        pieces::piece_save(&self.data_dir, &self.cfg, &mut self.art_cache, config, row).to_string()
    }

    /// Opens X's page for writing a post, with `text` in it, in the person's browser, for any app.
    pub fn share_x(&mut self, text: &str) -> String {
        pieces::share_x(text).to_string()
    }

    /// Sending an NFT to someone else's account (0.9.0), owner only. `op` `quote` (args
    /// `{holding, to}`): checks on chain that this wallet holds it and that the account can take
    /// it, and says what sending costs; nothing is paid. A refusal is `{ok: false, code,
    /// message}`, with the `link` its owner opens an account with. Without `to` it answers that
    /// link alone. The send itself is the background job `start("nft_send", {holding, to})`.
    pub fn nft_send(&mut self, caller: &Caller, op: &str, args_json: &str) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        let args: Value = serde_json::from_str(args_json).unwrap_or(Value::Null);
        match op.trim() {
            "quote" => sends::quote(
                &self.jobs,
                &self.cfg,
                self.helper_override.as_deref(),
                &args,
            ),
            other => json!({ "ok": false, "error": format!("Unknown send operation '{other}'.") }),
        }
        .to_string()
    }

    /// Discards an unfinished `pending_create` state so the user can start fresh.
    pub fn clear_pending_create(&mut self, caller: &Caller) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        // Never while its job runs: the job would save it back, half done.
        if let Some(job) = self.jobs.running_collection_job() {
            if job.op == "collection_create" {
                return json!({ "ok": false, "error": "Wait for this step to finish, then discard." })
                    .to_string();
            }
        }
        match collections::CollectionsLocalState::set_pending_create(&self.data_dir, None) {
            Ok(()) => {
                // Its unseen send, if any, no longer waits for anything (0.7.1).
                self.jobs
                    .close_not_seen("collection_create", jobs::CREATE_TAKEN_OVER_WORDS);
                json!({ "ok": true }).to_string()
            }
            Err(e) => json!({ "ok": false, "error": e }).to_string(),
        }
    }

    /// Loads, verifies, and decodes any `cid://` image as RGBA8 pixels smoothly scaled to at most
    /// `min(side, 512)` (default 160), cached per CID for the session.
    pub fn cid_pixels(&mut self, cid: &str, side: &str) -> String {
        match art::load_cid_pixels(&self.cfg, &mut self.art_cache, cid, side) {
            Ok(value) => json!({
                "ok": true,
                "success": true,
                "value": value,
                "error": null
            })
            .to_string(),
            Err(e) => json!({
                "ok": false,
                "success": false,
                "value": null,
                "error": e
            })
            .to_string(),
        }
    }

    /// Validates a local picture file (magic bytes, <= 2048 px, <= 1 MiB stored after zstd
    /// when helper is available) and returns a <= 160 px RGBA8 preview for QML Canvas.
    pub fn prepare_picture(&mut self, path: &str) -> String {
        if prover::is_helper_outdated(&self.data_dir, self.helper_override.as_deref()) {
            return json!({
                "ok": false,
                "helper_outdated": true,
                "error": prover::HELPER_OUTDATED_MESSAGE
            })
            .to_string();
        }
        let mut preview = match art::preview_local_picture(path, art::COLLECTION_THUMB_SIDE) {
            Ok(v) => v,
            Err(e) => return json!({ "ok": false, "error": e }).to_string(),
        };
        let norm_path = preview["path"].as_str().unwrap_or(path).to_owned();
        let raw_size = preview["size"].as_u64().unwrap_or(0);
        match wallet::prepare_picture_helper(
            &self.data_dir,
            &self.cfg,
            self.helper_override.as_deref(),
            &norm_path,
        ) {
            Ok(info) => {
                if let Some(obj) = preview.as_object_mut() {
                    obj.insert("stored_size".to_owned(), info["stored_size"].clone());
                    obj.insert("compressed".to_owned(), info["compressed"].clone());
                    obj.insert("pieces".to_owned(), info["pieces"].clone());
                    obj.insert("ok".to_owned(), json!(true));
                }
                preview.to_string()
            }
            Err(_) if raw_size <= art::COLLECTION_MAX_STORED_BYTES => {
                if let Some(obj) = preview.as_object_mut() {
                    obj.insert("stored_size".to_owned(), json!(raw_size));
                    obj.insert("compressed".to_owned(), json!(false));
                    obj.insert("pieces".to_owned(), json!(1));
                    obj.insert("ok".to_owned(), json!(true));
                }
                preview.to_string()
            }
            Err(e) => json!({ "ok": false, "error": e.message() }).to_string(),
        }
    }

    // ── Portraits (0.8.0, owner only) ────────────────────────────────────────

    /// Draws `count` (1 to 100, as text) portraits of `seed`, no two with the same trait mix:
    /// each with its draw number, traits and rarity, 24×24 RGBA pixels and its PNG's size.
    pub fn portraits_generate(&mut self, caller: &Caller, seed: &str, count: &str) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        let seed = match portraits::validate_seed(seed) {
            Ok(s) => s,
            Err(e) => return json!({ "ok": false, "error": e }).to_string(),
        };
        let n = match portraits::validate_count(count) {
            Ok(n) => n,
            Err(e) => return json!({ "ok": false, "error": e }).to_string(),
        };
        match portraits::generate(&seed, n) {
            Ok((batch, last)) => json!({
                "ok": true,
                "seed": seed,
                "count": batch.len(),
                "last_draw": last,
                "portraits": batch.iter().map(|p| p.to_json()).collect::<Vec<_>>()
            })
            .to_string(),
            Err(e) => json!({ "ok": false, "error": e }).to_string(),
        }
    }

    /// A new portrait for `seed` in place of one: `args_json` = `{after, keep}`, the last draw
    /// looked at and the draws shown (the one replaced included). Its mix matches none of them.
    pub fn portraits_replace(&mut self, caller: &Caller, seed: &str, args_json: &str) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        let args: Value = match serde_json::from_str(args_json) {
            Ok(v) => v,
            Err(_) => return json!({ "ok": false, "error": "Bad replace request." }).to_string(),
        };
        let after = args["after"]
            .as_u64()
            .or_else(|| args["after"].as_str().and_then(|s| s.trim().parse().ok()));
        let Some(after) = after else {
            return json!({ "ok": false, "error": "Bad replace request." }).to_string();
        };
        let keep = match portraits::parse_draws(&args["keep"]) {
            Ok(k) => k,
            Err(e) => return json!({ "ok": false, "error": e }).to_string(),
        };
        match portraits::replacement(seed, after, &keep) {
            Ok(p) => {
                json!({ "ok": true, "portrait": p.to_json(), "last_draw": p.draw }).to_string()
            }
            Err(e) => json!({ "ok": false, "error": e }).to_string(),
        }
    }

    /// Writes portraits `draws_json` (draw numbers, copy order) of `seed` as PNG files under
    /// `<data_dir>/portraits/<id>/portrait-NNN.png` for the add-a-collection form, and returns
    /// their paths, sizes, a suggested name and the trait counts.
    pub fn portraits_save(&mut self, caller: &Caller, seed: &str, draws_json: &str) -> String {
        if let Some(refused) = refuse_unless_owner(caller) {
            return refused;
        }
        let draws = match serde_json::from_str::<Value>(draws_json)
            .map_err(|_| "Give the portraits as a list of draw numbers.".to_owned())
            .and_then(|v| portraits::parse_draws(&v))
        {
            Ok(d) => d,
            Err(e) => return json!({ "ok": false, "error": e }).to_string(),
        };
        // An unfinished collection still reads its pictures: never remove those.
        let keep = collections::CollectionsLocalState::load(&self.data_dir)
            .pending_create
            .map(|p| p.pictures)
            .unwrap_or_default();
        match portraits::save(&self.data_dir, seed, &draws, &keep) {
            Ok(v) => v.to_string(),
            Err(e) => json!({ "ok": false, "error": e }).to_string(),
        }
    }

    /// Verifies a pasted `cid://` (or an LNS name's `cid` record) on chain: a ChunkTech picture
    /// within the viewer caps, strict raster magic. Returns a <= 160 px RGBA8 preview.
    pub fn verify_cid(&mut self, cid: &str) -> String {
        match art::verify_pasted_cid_on_chain(&self.cfg, cid) {
            Ok(mut v) => {
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("ok".to_owned(), json!(true));
                }
                v.to_string()
            }
            Err(e) => json!({ "ok": false, "error": e }).to_string(),
        }
    }
}
