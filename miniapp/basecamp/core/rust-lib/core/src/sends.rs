// SPDX-License-Identifier: MIT OR Apache-2.0
//! Sending an NFT this wallet holds in a public account to someone else's (0.9.0).
//!
//! The person pastes the receiving account, which its owner opened for the collection first
//! (Names Wallet: Collectibles, Receive an NFT, with the link `nft:<program>/<definition>`).
//! Everything that would stop the send is read from the chain and said before it goes out.
//!
//! A send is saved in `nft-sends.json` before the helper starts, and its end is read from the
//! account the NFT leaves, never guessed: that account still holds it, or is empty. It signs its
//! own send with its next number, so two sends of one NFT can never both land, and once that
//! number is used without the NFT leaving, the send is over.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::collections::{self, CollectionsLocalState, HeldCopyRecord};
use crate::config::{parse_account_b58, write_private_atomic, NetworkConfig};
use crate::jobs::{self, now_ms, JobStore, StepLimits};
use crate::mints;
use crate::prover::helper_supports_send;
use crate::wallet::{self, CliError};

/// What a send declares at most (helper 0.6.0, `client/src/network.rs`), and what it was measured
/// to use: cycles and bytes.
pub const SEND_GAS_LIMIT: u128 = 56_000;
pub const SEND_CYCLES: u128 = 26_500;
pub const SEND_BYTES_LIMIT: u128 = 1_300;
pub const SEND_BYTES: u128 = 800;
/// A send nobody saw land holds back another send of the same NFT this long.
pub const HOLD_MS: u64 = 10 * 60 * 1000;
/// What the chain shows counts from this long after a send: a node that is behind may show only
/// half.
const SETTLES_AFTER_MS: u64 = 60 * 1000;

pub const HELPER: &str =
    "Sending needs the helper that comes with Logos Pioneers 0.11.0. Update or reopen Logos Pioneers.";
pub const BUSY: &str = "Logos Pioneers is already sending an NFT. Try again when it is done.";
pub const NOT_YOURS: &str = "This wallet doesn't hold that NFT.";
pub const GONE: &str = "This NFT has left your wallet already.";
pub const BAD_ACCOUNT: &str =
    "That isn't an account. It looks like Public/ and about 44 letters and numbers.";
pub const PRIVATE_ACCOUNT: &str =
    "That is a private account. Ask for an account that starts with Public/.";
pub const LINK_PASTED: &str =
    "That is the link for the person who gets the NFT. Paste the account they send you back.";
/// The helper says these five the same way (`client/src/ops/send.rs`).
pub const OWN_ACCOUNT: &str = "That account is in this wallet. Paste someone else's account.";
pub const NOT_READY: &str = "That account isn't ready for this collection yet.";
pub const ALREADY_FULL: &str =
    "That account already holds an NFT. One account holds one NFT, so it needs a new account.";
pub const OTHER_COLLECTION: &str =
    "That account was made ready for another collection, so it needs a new account.";
pub const NOT_HELD: &str = "This account doesn't hold that NFT any more.";
pub const NO_CHAIN: &str =
    "The network can't be reached just now. Nothing was sent. Try again in a minute.";
pub const NO_WALLET: &str = mints::NO_WALLET;
pub const SHORT: &str = "There isn't enough LEZ for the fee. Nothing was sent.";
pub const FAILED: &str = "The NFT wasn't sent. It is still yours.";
pub const REVERTED: &str =
    "The network refused this send, so the NFT is still yours. The fee was paid.";
pub const ON_ITS_WAY: &str =
    "Sent, and not in a block yet. Don't send it again: this page shows when it has arrived.";
/// The app or its helper stopped around the send: nobody knows yet whether it went out.
pub const MAYBE_SENT: &str =
    "This NFT may be on its way. Logos Pioneers checks the chain and shows here how it ended.";
pub const STOPPED: &str = "Stopped when the app closed. The NFT wasn't sent. It is still yours.";
pub const CLAIM_WAITS: &str =
    "Your copy of this collection is being sent just now. Try again when that is done.";

const SENDING: &str = "sending";
const SENT: &str = "sent";
/// Nobody saw the send land within [`HOLD_MS`]: it may be sent again (its number is unused, so
/// only one of the two can land).
const RELEASED: &str = "released";
/// It was sent, and the account holds it again.
const RETURNED: &str = "returned";

/// The last send out of one of this wallet's accounts.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct NftSend {
    /// The copy as "Your copies" had it; `copy.holding` is the account it leaves.
    pub copy: HeldCopyRecord,
    pub prompt: String,
    pub to: String,
    /// Where earlier sends went that nobody saw end.
    pub earlier_to: Vec<String>,
    pub state: String,
    pub tx: String,
    pub block: u64,
    pub sent_ms: u64,
    /// No answer said that it went out.
    pub unsure: bool,
    /// The holding's nonce before the send.
    pub holding_nonce: Option<u64>,
    /// When the chain first showed it gone.
    pub done_ms: u64,
}

impl NftSend {
    fn on_its_way(&self) -> &'static str {
        if self.unsure {
            MAYBE_SENT
        } else {
            ON_ITS_WAY
        }
    }
    #[must_use]
    pub fn done_words(&self) -> String {
        format!("Sent. {} is in its new account.", title(&self.copy))
    }
}

/// "Orbit #3", or the name alone without a number.
fn title(c: &HeldCopyRecord) -> String {
    if c.copy_number > 0 {
        format!("{} #{}", c.name, c.copy_number)
    } else {
        c.name.clone()
    }
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("nft-sends.json")
}

#[must_use]
pub fn load(data_dir: &Path) -> Vec<NftSend> {
    std::fs::read(file(data_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The saved send out of `holding`.
#[must_use]
pub fn saved(data_dir: &Path, holding: &str) -> Option<NftSend> {
    load(data_dir)
        .into_iter()
        .find(|s| s.copy.holding == holding)
}

/// Replaces the saved send out of `holding` with what `change` makes of it (None: no record).
/// A file that is there and can't be read is an error: it is never written over.
fn save(
    data_dir: &Path,
    holding: &str,
    change: impl FnOnce(Option<NftSend>) -> Option<NftSend>,
) -> Result<Option<NftSend>, String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all: Vec<NftSend> = match std::fs::read(file(data_dir)) {
        Ok(b) => serde_json::from_slice(&b)
            .map_err(|_| "Your saved sends could not be read, so nothing was sent.".to_owned())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("Your saved sends could not be read ({e}).")),
    };
    let old = all
        .iter()
        .position(|s| s.copy.holding == holding)
        .map(|at| all.remove(at));
    let new = change(old.clone());
    if new != old {
        all.extend(new.clone());
        let bytes = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
        write_private_atomic(&file(data_dir), &bytes)?;
    }
    Ok(new)
}

/// What the account an NFT leaves shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Holds,
    Empty,
    /// Not read, or something no send leaves behind: nothing is concluded from it.
    Unknown,
}

fn source_with<F>(nft_program: &str, copy: &HeldCopyRecord, view: &mut F) -> Source
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let Ok(Some(raw)) = view(&copy.holding, nft_program) else {
        return Source::Unknown;
    };
    match collections::decode_nft_copy(&raw) {
        Ok(Some(c)) if c.definition_id == copy.definition && c.owned => Source::Holds,
        // An account a copy was in and left stays open for its collection.
        Ok(Some(c)) if c.definition_id == copy.definition => Source::Empty,
        _ => Source::Unknown,
    }
}

/// Reads how the send `s` stands and saves it: gone (sent), still here with its number used
/// (over; the record is dropped), still here after [`HOLD_MS`] (it may be sent again), or not
/// known yet.
fn settle_with<F>(
    data_dir: &Path,
    cfg: &NetworkConfig,
    s: &NftSend,
    view: &mut F,
) -> Result<Option<NftSend>, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let now = now_ms();
    let program = cfg.nft_program.trim();
    let open = s.state == SENDING || s.state == RELEASED;
    let age = now.saturating_sub(s.sent_ms);
    // Read before the account: a used number and an NFT still there, in that order, mean that the
    // send ended without moving it.
    let ended = open
        && age >= SETTLES_AFTER_MS
        && s.holding_nonce.is_some_and(|before| {
            mints::nonce_within(cfg, &s.copy.holding, Duration::from_secs(3))
                .is_some_and(|now| now > before)
        });
    let next = match source_with(program, &s.copy, view) {
        Source::Unknown => return Ok(Some(s.clone())),
        Source::Empty if s.state == SENT => return Ok(Some(s.clone())),
        Source::Empty => {
            // After a second send, either of the two may be the one that landed.
            let mut to = s.to.clone();
            let mut took = |account: &str| {
                let there = HeldCopyRecord {
                    holding: account.to_owned(),
                    ..s.copy.clone()
                };
                source_with(program, &there, view) == Source::Holds
            };
            if !s.earlier_to.is_empty() && !took(&s.to) {
                if let Some(e) = s.earlier_to.iter().find(|e| took(e)) {
                    to = e.clone();
                }
            }
            Some(NftSend {
                state: SENT.to_owned(),
                tx: if to == s.to {
                    s.tx.clone()
                } else {
                    String::new()
                },
                to,
                unsure: false,
                done_ms: if s.done_ms > 0 { s.done_ms } else { now },
                ..s.clone()
            })
        }
        Source::Holds if open && ended => None,
        Source::Holds if s.state == SENDING && age >= HOLD_MS => Some(NftSend {
            state: RELEASED.to_owned(),
            ..s.clone()
        }),
        Source::Holds if s.state == SENT && now.saturating_sub(s.done_ms) >= SETTLES_AFTER_MS => {
            Some(NftSend {
                state: RETURNED.to_owned(),
                ..s.clone()
            })
        }
        Source::Holds => return Ok(Some(s.clone())),
    };
    // Only what was read is replaced: another send may have been saved meanwhile.
    save(data_dir, &s.copy.holding, |cur| {
        if cur.as_ref() == Some(s) {
            next
        } else {
            cur
        }
    })
}

/// Whether the NFT of `holding` was sent away from it, as last read.
#[must_use]
pub fn gone_from(data_dir: &Path, holding: &str) -> bool {
    saved(data_dir, holding).is_some_and(|s| s.state == SENT)
}

/// The words a new claim of `config` is stopped with: (a send of its copy is on its way, the
/// question when a copy was sent before). Each is checked on chain first.
#[must_use]
pub fn claim_after_send(
    data_dir: &Path,
    cfg: &NetworkConfig,
    config: &str,
) -> (bool, Option<String>) {
    let mut view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    let sends: Vec<NftSend> = load(data_dir)
        .into_iter()
        .filter(|s| s.copy.config == config)
        .filter_map(|s| settle_with(data_dir, cfg, &s, &mut view).unwrap_or(Some(s)))
        .collect();
    let of = |state: &str| sends.iter().rfind(|s| s.state == state);
    let sent = of(SENT).map(|s| {
        format!(
            "You sent {} to someone. Claiming again makes a new copy and pays its fee.",
            title(&s.copy)
        )
    });
    (of(SENDING).is_some(), sent)
}

/// Checks each saved send on chain, marks the copies in `copies` that are being sent, adds the
/// ones that came back and are listed nowhere else, and gives the sent ones, newest first.
pub fn follow_with<F>(
    data_dir: &Path,
    cfg: &NetworkConfig,
    copies: &mut Vec<Value>,
    mut view: F,
) -> Vec<Value>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let mut sent = Vec::new();
    for s in load(data_dir) {
        let Ok(Some(s)) = settle_with(data_dir, cfg, &s, &mut view) else {
            continue;
        };
        let holding = json!(s.copy.holding);
        match s.state.as_str() {
            SENT => {
                // Listed a moment ago, before it was read as gone.
                copies.retain(|c| c["holding"] != holding);
                sent.push(json!({
                    "config": s.copy.config,
                    "definition": s.copy.definition,
                    "name": s.copy.name,
                    "copy_number": s.copy.copy_number,
                    "prompt": s.prompt,
                    "holding": s.copy.holding,
                    "to": s.to,
                    "tx": s.tx,
                    "block": s.block,
                    "sent_ms": s.sent_ms
                }));
                continue;
            }
            RETURNED if !copies.iter().any(|c| c["holding"] == holding) => {
                let shown = collections::verify_held_copies_with(
                    cfg.nft_program.trim(),
                    &[s.copy.clone()],
                    &mut view,
                );
                copies.extend(shown.into_iter().map(|mut c| {
                    if !s.prompt.is_empty() {
                        c["prompt"] = json!(s.prompt);
                    }
                    c
                }));
            }
            SENDING => {
                for c in copies.iter_mut().filter(|c| c["holding"] == holding) {
                    c["sending"] = json!({
                        "to": s.to, "tx": s.tx, "sent_ms": s.sent_ms, "maybe": s.unsure,
                        "message": s.on_its_way()
                    });
                }
            }
            _ => {}
        }
    }
    sent.sort_by_key(|s| std::cmp::Reverse(s["sent_ms"].as_u64()));
    sent
}

/// The copy this wallet recorded in `holding`, with its prompt.
fn copy_in(data_dir: &Path, holding: &str) -> Option<(HeldCopyRecord, String)> {
    if holding.is_empty() {
        return None;
    }
    let listed = CollectionsLocalState::load(data_dir)
        .copies
        .into_iter()
        .find(|c| c.holding == holding)
        .map(|c| (c, String::new()));
    let prompted = || {
        mints::load(data_dir)
            .into_iter()
            .find(|m| m.landed && m.holding == holding)
            .map(|m| (m.held_copy(), m.prompt))
    };
    let drawn = || {
        crate::drawn::load(data_dir)
            .into_iter()
            .find(|m| m.landed && m.holding == holding)
            .map(|m| (m.copy_to_send(), String::new()))
    };
    listed
        .or_else(prompted)
        .or_else(drawn)
        .or_else(|| saved(data_dir, holding).map(|s| (s.copy, s.prompt)))
}

/// The accounts of this wallet the core knows. The helper checks the wallet's own list again
/// before it sends.
fn own_accounts(store: &JobStore) -> std::collections::BTreeSet<String> {
    let dir = store.data_dir();
    let mut own: std::collections::BTreeSet<String> = store.claim_holdings().into_iter().collect();
    if let Some(a) = wallet::known_accounts(dir) {
        own.extend([a.public, a.private]);
    }
    own.extend(
        CollectionsLocalState::load(dir)
            .copies
            .into_iter()
            .map(|c| c.holding),
    );
    own.extend(mints::load(dir).into_iter().map(|m| m.holding));
    own.extend(crate::drawn::load(dir).into_iter().map(|m| m.holding));
    own.extend(load(dir).into_iter().map(|s| s.copy.holding));
    let claims = crate::finisher::FinisherLocalState::load(dir).claims;
    own.extend(claims.into_iter().map(|c| c.holding));
    own
}

/// The receiving account as it was pasted, or what is wrong with it.
fn receiver(text: &str) -> Result<String, &'static str> {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("nft:") {
        return Err(LINK_PASTED);
    }
    if lower.starts_with("private/") {
        return Err(PRIVATE_ACCOUNT);
    }
    let id = text
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("public/"))
        .map_or(text, |_| &text[7..]);
    parse_account_b58(id).map_err(|_| BAD_ACCOUNT)
}

fn refusal(code: &str, message: &str) -> Value {
    json!({ "ok": false, "code": code, "message": message })
}

/// The link the receiver opens an account with (Names Wallet's `nft:<program>/<definition>`).
fn link(cfg: &NetworkConfig, copy: &HeldCopyRecord) -> String {
    format!("nft:{}/{}", cfg.nft_program.trim(), copy.definition)
}

/// Every check of a send that the chain and the saved records answer. `Err` is the reply that
/// ends it.
fn check<F>(
    store: &JobStore,
    cfg: &NetworkConfig,
    args: &Value,
    mut view: F,
) -> Result<NftSend, Value>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let dir = store.data_dir();
    let holding = args["holding"].as_str().unwrap_or_default().trim();
    crate::drawn::correct(dir, cfg, holding, &mut view);
    let Some((copy, prompt)) = copy_in(dir, holding) else {
        return Err(refusal("not_yours", NOT_YOURS));
    };
    let with_link = |mut r: Value| {
        r["link"] = json!(link(cfg, &copy));
        r
    };
    let mut s = NftSend {
        copy: copy.clone(),
        prompt,
        ..Default::default()
    };
    if let Some(earlier) = saved(dir, holding) {
        match settle_with(dir, cfg, &earlier, &mut view) {
            Err(e) => return Err(refusal("unread", &e)),
            Ok(Some(e)) if e.state == SENDING => {
                let mut r = refusal("sending", e.on_its_way());
                r["to"] = json!(e.to);
                return Err(r);
            }
            Ok(Some(e)) if e.state == SENT => return Err(refusal("gone", GONE)),
            // It may still land: remembered, so whoever got the NFT is told right.
            Ok(Some(e)) if e.state == RELEASED => {
                s.earlier_to = e.earlier_to;
                s.earlier_to.push(e.to);
            }
            Ok(_) => {}
        }
    }
    s.to = receiver(args["to"].as_str().unwrap_or_default())
        .map_err(|words| with_link(refusal("bad_account", words)))?;
    s.earlier_to.retain(|e| *e != s.to);
    if own_accounts(store).contains(&s.to) {
        return Err(with_link(refusal("own", OWN_ACCOUNT)));
    }
    let program = cfg.nft_program.trim();
    match source_with(program, &copy, &mut view) {
        Source::Holds => {}
        Source::Empty => return Err(refusal("gone", GONE)),
        Source::Unknown => return Err(refusal("no_chain", NO_CHAIN)),
    }
    let raw = view(&s.to, program).map_err(|_| refusal("no_chain", NO_CHAIN))?;
    let refused = match raw.filter(|r| !r.is_empty()) {
        None => Some(("not_ready", NOT_READY)),
        Some(raw) => match collections::decode_nft_copy(&raw) {
            Ok(Some(c)) if c.owned => Some(("full", ALREADY_FULL)),
            Ok(Some(c)) if c.definition_id != copy.definition => {
                Some(("other_collection", OTHER_COLLECTION))
            }
            Ok(Some(_)) => None,
            _ => Some(("full", ALREADY_FULL)),
        },
    };
    match refused {
        Some((code, words)) => Err(with_link(refusal(code, words))),
        None => Ok(s),
    }
}

/// (what the account must hold, about what it pays) at base fees `exec` and `stor`: the first
/// with a quarter more, as the fees may climb before the send.
#[must_use]
pub fn costs(exec: u64, stor: u64) -> (u128, u128) {
    let (exec, stor) = (u128::from(exec), u128::from(stor));
    let most = SEND_GAS_LIMIT * exec + SEND_BYTES_LIMIT * stor;
    (most * 5 / 4, SEND_CYCLES * exec + SEND_BYTES * stor)
}

/// `nft_send("quote", {holding, to})`: what the confirm step shows. Pays and saves nothing.
/// Without `to`: the link for the receiver only.
pub fn quote(
    store: &JobStore,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &Value,
) -> Value {
    let dir = store.data_dir();
    if !helper_supports_send(dir, helper_override) {
        return refusal("helper", HELPER);
    }
    if args["to"].as_str().unwrap_or_default().trim().is_empty() {
        let holding = args["holding"].as_str().unwrap_or_default().trim();
        return match copy_in(dir, holding) {
            Some((copy, _)) => json!({ "ok": true, "link": link(cfg, &copy) }),
            None => refusal("not_yours", NOT_YOURS),
        };
    }
    let s = match check(store, cfg, args, |a, p| {
        collections::read_actor_state(&cfg.rpc, a, p)
    }) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Ok(accounts) = wallet::accounts_now(dir, cfg, helper_override) else {
        return refusal("no_wallet", NO_WALLET);
    };
    let (Some((exec, stor)), Ok(balance)) = (
        jobs::base_fees_now(cfg),
        collections::read_native_balance(&cfg.rpc, &accounts.public),
    ) else {
        return refusal("no_chain", NO_CHAIN);
    };
    let (total, likely) = costs(exec, stor);
    json!({
        "ok": true,
        "name": s.copy.name,
        "copy_number": s.copy.copy_number,
        "holding": s.copy.holding,
        "to": s.to,
        "link": link(cfg, &s.copy),
        "account": accounts.public,
        "balance": balance.to_string(),
        "enough": balance >= total,
        "total": total.to_string(),
        "likely": likely.to_string(),
        // An earlier send that nobody saw end: only one of the two can land.
        "earlier": !s.earlier_to.is_empty()
    })
}

/// The send itself, run as the background job `nft_send`: the send as it stands, or the words it
/// failed with. Nothing is lost when the app stops anywhere in here.
pub(crate) fn send(
    store: &JobStore,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &Value,
    say: impl Fn(&str, &str),
) -> Result<NftSend, (String, String)> {
    let dir = store.data_dir().to_path_buf();
    let mut view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    let fail = |code: &str, words: &str| Err((code.to_owned(), words.to_owned()));
    let s = check(store, cfg, args, view).map_err(|r| {
        let text = |k: &str| r[k].as_str().unwrap_or_default().to_owned();
        (text("code"), text("message"))
    })?;
    // Without it nobody could tell later whether this send can still land.
    let Some(nonce) = mints::nonce_of(cfg, &s.copy.holding) else {
        return fail("no_chain", NO_CHAIN);
    };
    let s = NftSend {
        state: SENDING.to_owned(),
        sent_ms: now_ms(),
        unsure: true,
        holding_nonce: Some(nonce),
        ..s
    };
    let holding = s.copy.holding.clone();
    let mut before = None;
    save(&dir, &holding, |old| {
        before = old;
        Some(s.clone())
    })
    .map_err(|e| ("unread".to_owned(), e))?;
    say(
        "sending",
        "Sending your NFT. This takes a minute or two, sometimes longer…",
    );
    let limits: StepLimits = store.step_limits();
    let out = wallet::nft_send(
        &dir,
        cfg,
        helper_override,
        &s,
        limits.holding_open,
        limits.tx_wait,
    );
    let (tx, block) = match &out.result {
        Ok(r) => (
            r["tx"].as_str().unwrap_or_default().to_owned(),
            r["block"].as_u64().unwrap_or(0),
        ),
        Err(CliError::NotSeenYet { hash, .. }) => (hash.clone(), 0),
        Err(_) => Default::default(),
    };
    let keep = |s: NftSend| {
        // Not saved, the record made before the send stands: the chain settles it later.
        let _ = save(&dir, &holding, |_| Some(s.clone()));
        s
    };
    // The helper saw it in a block and not refused, or the account is empty, whatever the helper
    // said: it is gone.
    if out.result.is_ok()
        || source_with(cfg.nft_program.trim(), &s.copy, &mut view) == Source::Empty
    {
        return Ok(keep(NftSend {
            state: SENT.to_owned(),
            tx,
            block,
            unsure: false,
            done_ms: now_ms(),
            ..s
        }));
    }
    let raw = match &out.result {
        Ok(_) => String::new(),
        Err(e) => e.message().to_owned(),
    };
    let reverted = raw.contains("REVERTED");
    if (out.may_have_sent() || !tx.is_empty()) && !reverted {
        return Ok(keep(NftSend {
            unsure: tx.is_empty(),
            tx,
            sent_ms: now_ms(),
            ..s
        }));
    }
    // Reverted: its number is used, so no earlier send can land either. Else nothing went out
    // now, and only what an earlier send left stays.
    let _ = save(&dir, &holding, |_| before.filter(|_| !reverted));
    if reverted {
        // Someone may have filled the account meanwhile: that is said, too.
        return fail("reverted", REVERTED);
    }
    if raw == wallet::HELPER_BUSY_WORDS {
        return fail("busy", wallet::HELPER_BUSY_WORDS);
    }
    for words in [
        OWN_ACCOUNT,
        NOT_READY,
        ALREADY_FULL,
        OTHER_COLLECTION,
        NOT_HELD,
    ] {
        if raw.contains(words) {
            return fail("refused", words);
        }
    }
    let lower = raw.to_ascii_lowercase();
    if lower.contains("not enough lez") {
        return fail("short", SHORT);
    }
    if lower.contains("nothing was sent") {
        return fail("no_chain", NO_CHAIN);
    }
    fail("failed", FAILED)
}

/// How the job `nft_send` for `holding` stands now: (state, words, the send).
pub fn job_state(
    data_dir: &Path,
    cfg: &NetworkConfig,
    holding: &str,
) -> (&'static str, String, Option<NftSend>) {
    let mut view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    let now = match saved(data_dir, holding) {
        None => None,
        Some(s) => settle_with(data_dir, cfg, &s, &mut view).unwrap_or(Some(s)),
    };
    state_of(now)
}

/// The same from the saved record alone (the app just opened).
#[must_use]
pub fn saved_job_state(data_dir: &Path, holding: &str) -> (&'static str, String, Option<NftSend>) {
    state_of(saved(data_dir, holding))
}

fn state_of(s: Option<NftSend>) -> (&'static str, String, Option<NftSend>) {
    match s {
        Some(s) if s.state == SENDING => ("not_seen_yet", s.on_its_way().to_owned(), Some(s)),
        Some(s) if s.state == SENT || s.state == RETURNED => ("done", s.done_words(), Some(s)),
        _ => ("failed", FAILED.to_owned(), None),
    }
}

#[cfg(test)]
#[path = "sends_tests.rs"]
mod sends_tests;
