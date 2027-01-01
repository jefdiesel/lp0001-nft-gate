// SPDX-License-Identifier: MIT OR Apache-2.0
//! NFTs made from a prompt (0.10.0): another app asks with the intent `lez.nft.mint`
//! (`{version, config, prompt}`), Logos Pioneers shows one sheet, and on Claim the helper claims
//! the copy on the mint v5 program.
//!
//! The prompt is kept on chain as typed, in the copy's record, and its words belong to one copy
//! of the collection. A wallet may hold many copies of one collection here, so these are kept in
//! their own file (`prompt-mints.json`), apart from the one-copy-a-collection claims.
//! The asking app names only the collection and the prompt: the program is this app's own
//! setting, and everything the sheet shows of the collection is read from the chain.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::collections::{self, VerifiedCollection};
use crate::config::{write_private_atomic, NetworkConfig};
use crate::jobs::{self, now_ms, JobStore, StepLimits};
use crate::prover::helper_supports_prompts;
use crate::wallet::{self, CliError};

pub const MAX_PROMPT_LEN: usize = 120;
/// What the claim declares at most (helper 0.5.0, `client/src/network.rs`), and what it was
/// measured to use: cycles, and bytes beyond its prompt.
pub const CLAIM_GAS_LIMIT: u128 = 273_000;
pub const CLAIM_CYCLES: u128 = 150_000;
pub const CLAIM_BYTES_LIMIT: u128 = 1_500;
pub const CLAIM_BYTES: u128 = 1_210;
/// After a send nobody saw land, a second one waits this long: the words' account then says
/// whether the first did.
pub(crate) const RESEND_AFTER_MS: u64 = 10 * 60 * 1000;
/// The chain's own sign that a send can't land any more (its holding's nonce is used, the words
/// are free) counts from this long after the send: a node that is behind may show only half.
pub(crate) const SETTLES_AFTER_MS: u64 = 60 * 1000;

pub const OFF: &str = "NFTs from a prompt aren't on this network yet.";
pub const PROMPT_WORDS: &str =
    "Use 1 to 120 plain letters, numbers and signs, with at least one word.";
pub const TAKEN: &str = "Someone already owns these words. Change them and try again.";
/// The words stay with the account the copy was claimed into, also after it was sent (0.9.0).
pub const SENT_AWAY: &str =
    "You made this one and sent it to someone. Its words stay taken. Change them and try again.";
pub const SOLD_OUT: &str = "All copies are taken.";
pub const BUSY: &str = "Logos Pioneers is already claiming an NFT. Try again when it is done.";
pub const HELPER: &str =
    "This needs the helper that comes with Logos Pioneers 0.10.0. Update or reopen Logos Pioneers.";
pub const NO_CHAIN: &str =
    "The network can't be reached just now. Nothing was paid. Try again in a minute.";
pub const NO_WALLET: &str =
    "Logos Pioneers could not open its wallet just now. Try again in a minute.";
pub const ON_ITS_WAY: &str =
    "Your NFT was sent and isn't in a block yet. It shows in Logos Pioneers → Collections once it is.";
/// The app or its helper stopped around the send (0.8.3): nobody knows whether it went out.
pub const MAYBE_SENT: &str =
    "This claim may still be on its way. If it arrives, it shows in Logos Pioneers → Collections.";
pub const SHORT: &str = "There isn't enough LEZ for this claim. Nothing was paid.";
pub const FAILED: &str = "The claim didn't go through. Try again.";

pub const LANDED: &str = "landed";
pub const WORKING: &str = "working";
pub const REFUSED: &str = "refused";
pub const STATE_TAKEN: &str = "taken";

/// The words of a prompt, by the mint v5 program's own rules (`mint_core::prompt_words`; both
/// are checked with the same 200,000 made-up prompts).
#[must_use]
pub fn prompt_words(prompt: &str) -> String {
    let text: Vec<u8> = prompt
        .bytes()
        .filter(|b| *b != b'\'')
        .map(|b| b.to_ascii_lowercase())
        .collect();
    let in_word = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
    let mut spaced = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] == b'3' && !(i > 0 && in_word(text.get(i - 1))) {
            let mut j = i + 1;
            while text.get(j) == Some(&b' ') {
                j += 1;
            }
            if text.get(j) == Some(&b'-') {
                j += 1;
            }
            if text.get(j) == Some(&b'd') && !in_word(text.get(j + 1)) {
                spaced.push_str("threed");
                i = j + 1;
                continue;
            }
        }
        match text[i] {
            b'0' => spaced.push_str(" no "),
            b'1' => spaced.push_str(" one "),
            b'2' => spaced.push_str(" two "),
            b'3' => spaced.push_str(" three "),
            b if b.is_ascii_lowercase() => spaced.push(char::from(b)),
            _ => spaced.push(' '),
        }
        i += 1;
    }
    spaced
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The words of a prompt the program takes, or None.
#[must_use]
pub fn mintable_words(prompt: &str) -> Option<String> {
    if prompt.len() > MAX_PROMPT_LEN || !prompt.bytes().all(|b| (b' '..=b'~').contains(&b)) {
        return None;
    }
    Some(prompt_words(prompt)).filter(|w| !w.is_empty())
}

/// One claim of this wallet: saved before anything is sent, so it is never lost or sent twice.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PromptMint {
    pub mint_program: String,
    pub config: String,
    pub definition: String,
    pub name: String,
    pub uri: String,
    pub prompt: String,
    pub words: String,
    pub holding: String,
    pub number: u64,
    pub tx: String,
    pub block: u64,
    /// When a send went out that nobody saw land (0: none). Saved before the helper starts
    /// (0.8.3), so a claim cut off anywhere is known when the app opens again.
    pub sent_ms: u64,
    /// `sent_ms` is set, but no answer said that it went out (0.8.3).
    pub unsure: bool,
    /// The holding's nonce before that send (0.8.3). The holding signs its claim, so past this
    /// nonce the claim can't land any more, and two claims into one holding never both land.
    pub holding_nonce: Option<u64>,
    pub landed: bool,
}

impl PromptMint {
    /// This landed claim as "Your copies" keeps a copy.
    pub(crate) fn held_copy(&self) -> collections::HeldCopyRecord {
        let m = self.clone();
        collections::HeldCopyRecord {
            config: m.config,
            definition: m.definition,
            name: m.name,
            uri: m.uri,
            holding: m.holding,
            copy_number: m.number,
            tx: m.tx,
            block: m.block,
            mint_program: m.mint_program,
            records_copies: true,
            ..Default::default()
        }
    }

    /// How a claim that was sent, or may have been, is told.
    fn on_its_way(&self) -> &'static str {
        if self.unsure {
            MAYBE_SENT
        } else {
            ON_ITS_WAY
        }
    }
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("prompt-mints.json")
}

#[must_use]
pub fn load(data_dir: &Path) -> Vec<PromptMint> {
    std::fs::read(file(data_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Changes the saved claim of `(config, words)`, making it if there is none. A file that is there
/// and can't be read is an error: it is never written over.
fn save(
    data_dir: &Path,
    config: &str,
    words: &str,
    change: impl FnOnce(&mut PromptMint),
) -> Result<PromptMint, String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all: Vec<PromptMint> = match std::fs::read(file(data_dir)) {
        Ok(b) => serde_json::from_slice(&b)
            .map_err(|_| "Your saved NFTs could not be read, so nothing was sent.".to_owned())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("Your saved NFTs could not be read ({e}).")),
    };
    let at = all
        .iter()
        .position(|m| m.config == config && m.words == words)
        .unwrap_or_else(|| {
            all.push(PromptMint {
                config: config.to_owned(),
                words: words.to_owned(),
                ..Default::default()
            });
            all.len() - 1
        });
    change(&mut all[at]);
    let out = all[at].clone();
    let bytes = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
    write_private_atomic(&file(data_dir), &bytes)?;
    Ok(out)
}

fn saved(data_dir: &Path, config: &str, words: &str) -> Option<PromptMint> {
    load(data_dir)
        .into_iter()
        .find(|m| m.config == config && m.words == words)
}

/// Whose the words are, as their account on chain says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    Nobody,
    Copy { holding: String, number: u64 },
}

/// Reads `words_pda(config, words)`: version 1, config, holding, number (u64 LE).
pub fn owner_with<F>(mint: &str, config: &str, words: &str, mut view: F) -> Result<Owner, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let account = collections::words_pda(mint, config, words)?;
    match view(&account, mint)?.filter(|raw| !raw.is_empty()) {
        None => Ok(Owner::Nobody),
        // Anything there is taken, also when it doesn't read.
        Some(raw) => Ok(match raw.len() == 73 && raw[0] == 1 {
            true => Owner::Copy {
                holding: bs58::encode(&raw[33..65]).into_string(),
                number: u64::from_le_bytes(raw[65..73].try_into().unwrap_or_default()),
            },
            false => Owner::Copy {
                holding: String::new(),
                number: 0,
            },
        }),
    }
}

/// An account's nonce on chain (0 for one the chain doesn't know). None: not readable now.
pub(crate) fn nonce_of(cfg: &NetworkConfig, account: &str) -> Option<u64> {
    nonce_within(cfg, account, Duration::from_secs(10))
}

pub(crate) fn nonce_within(cfg: &NetworkConfig, account: &str, within: Duration) -> Option<u64> {
    let v =
        crate::rpc::raw_rpc_call_within(&cfg.rpc, "getAccount", json!([account]), within).ok()?;
    if v.is_null() {
        return Some(0);
    }
    let n = &v["nonce"];
    n.as_u64()
        .or_else(|| n.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Whether an unseen send of `m` can't land any more: its holding's nonce is used.
fn nonce_used(cfg: &NetworkConfig, m: &PromptMint) -> bool {
    m.sent_ms > 0
        && now_ms().saturating_sub(m.sent_ms) >= SETTLES_AFTER_MS
        && m.holding_nonce
            .is_some_and(|before| nonce_of(cfg, &m.holding).is_some_and(|now| now > before))
}

/// The answer the asking app gets.
fn answer(ok: bool, state: &str, message: &str, m: &PromptMint) -> Value {
    json!({
        "ok": ok,
        "state": state,
        "message": message,
        "config": m.config,
        "prompt": m.prompt,
        "words": m.words,
        "holding": m.holding,
        "number": m.number,
        "tx": m.tx
    })
}

fn landed_words(m: &PromptMint) -> String {
    format!("You own {} #{}.", m.name, m.number)
}

fn landed_answer(m: &PromptMint) -> Value {
    answer(true, LANDED, &landed_words(m), m)
}

fn refusal(state: &str, message: &str, m: &PromptMint) -> Value {
    json!({ "ok": false, "message": message, "answer": answer(false, state, message, m) })
}

/// A request that can go on, or how it ends.
struct Checked {
    collection: VerifiedCollection,
    mint: PromptMint,
}

/// Every check that needs no wallet: the prompt, the collection and the words. `Err` is the
/// reply that ends the request.
fn check<F>(
    data_dir: &Path,
    cfg: &NetworkConfig,
    args: &Value,
    mut view: F,
) -> Result<Checked, Value>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let prompt = args["prompt"].as_str().unwrap_or_default();
    let mut m = PromptMint {
        config: args["config"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned(),
        prompt: prompt.to_owned(),
        ..Default::default()
    };
    let program = cfg.mint_program_v5.trim();
    if program.is_empty() {
        return Err(refusal(REFUSED, OFF, &m));
    }
    let Some(words) = mintable_words(prompt) else {
        return Err(refusal(REFUSED, PROMPT_WORDS, &m));
    };
    m.words = words;
    let mut unread = false;
    let collection = match collections::verify_prompt_collection_with(cfg, &m.config, |a, p| {
        view(a, p).inspect_err(|_| unread = true)
    }) {
        Ok(c) => c,
        Err(_) if unread => return Err(refusal(REFUSED, NO_CHAIN, &m)),
        Err(e) => return Err(refusal(REFUSED, &e, &m)),
    };
    m.config = collection.config.clone();
    m.mint_program = program.to_owned();
    m.definition = collection.definition.clone();
    m.name = collection.name.clone();
    m.uri = collection.uri.clone();
    let earlier = saved(data_dir, &m.config, &m.words);
    // Read before the owner: free words after it mean that the send ended without the copy.
    let ended = earlier.as_ref().is_some_and(|e| nonce_used(cfg, e));
    match owner_with(program, &m.config, &m.words, &mut view) {
        Err(_) => return Err(refusal(REFUSED, NO_CHAIN, &m)),
        Ok(Owner::Copy { holding, number }) => {
            let ours = earlier.filter(|e| !holding.is_empty() && e.holding == holding);
            // Made here, and no longer in the account it was made into: sent away (0.9.0).
            let sent = ours.is_some()
                && matches!(
                    collections::check_claim_holding_with(
                        cfg.nft_program.trim(),
                        &holding,
                        &m.definition,
                        &mut view
                    ),
                    Ok(collections::HoldingCheck::Empty)
                )
                && view(&holding, cfg.nft_program.trim())
                    .is_ok_and(|raw| raw.is_some_and(|r| !r.is_empty()));
            return Err(match ours {
                Some(_) if sent => refusal(STATE_TAKEN, SENT_AWAY, &m),
                Some(_) => match land(data_dir, &m, &holding, number) {
                    Ok(done) => json!({ "ok": true, "already": true, "state": LANDED,
                        "message": landed_words(&done), "answer": landed_answer(&done) }),
                    Err(e) => refusal(REFUSED, &e, &m),
                },
                None => refusal(STATE_TAKEN, TAKEN, &m),
            });
        }
        Ok(Owner::Nobody) => {}
    }
    if let Some(e) = earlier {
        // Its holding is used again, so the same words are never claimed into two.
        m.holding = e.holding;
        if e.sent_ms > 0 && !ended {
            m.tx = e.tx;
            m.sent_ms = e.sent_ms;
            m.unsure = e.unsure;
            m.holding_nonce = e.holding_nonce;
            // It may land yet, with the prompt as it was typed then.
            m.prompt = e.prompt;
        }
        // Claimed again only on the person's own second yes (`again`), or after a while: a send
        // nobody sees any more must not keep the words for ever.
        if m.sent_ms > 0
            && args["again"] != json!(true)
            && now_ms().saturating_sub(m.sent_ms) < RESEND_AFTER_MS
        {
            let words = m.on_its_way();
            return Err(json!({ "ok": true, "already": true, "state": WORKING,
                "maybe_sent": m.unsure, "message": words,
                "answer": answer(true, WORKING, words, &m) }));
        }
    }
    if collection.sold_out {
        return Err(refusal(REFUSED, SOLD_OUT, &m));
    }
    Ok(Checked {
        collection,
        mint: m,
    })
}

/// Records that the claim of these words landed in `holding`. The prompt is the one saved before
/// the send (as it is on chain).
fn land(data_dir: &Path, m: &PromptMint, holding: &str, number: u64) -> Result<PromptMint, String> {
    save(data_dir, &m.config, &m.words, |s| {
        let prompt = if s.prompt.is_empty() {
            m.prompt.clone()
        } else {
            s.prompt.clone()
        };
        *s = PromptMint {
            prompt,
            holding: holding.to_owned(),
            number,
            tx: s.tx.clone(),
            block: s.block,
            landed: true,
            sent_ms: 0,
            unsure: false,
            holding_nonce: None,
            ..m.clone()
        };
    })
}

/// (what the account must hold, about what it pays) at base fees `exec` and `stor`: the first
/// with a quarter more, as the fees may climb before the send.
#[must_use]
pub fn costs(prompt_len: usize, exec: u64, stor: u64) -> (u128, u128) {
    let (exec, stor, len) = (u128::from(exec), u128::from(stor), prompt_len as u128);
    let most = CLAIM_GAS_LIMIT * exec + (CLAIM_BYTES_LIMIT + len) * stor;
    (
        most * 5 / 4,
        CLAIM_CYCLES * exec + (CLAIM_BYTES + len) * stor,
    )
}

/// `mint("quote", {config, prompt})`: what the sheet shows. Pays and saves nothing.
pub fn quote(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &Value,
) -> Value {
    let c = match check(data_dir, cfg, args, |a, p| {
        collections::read_actor_state(&cfg.rpc, a, p)
    }) {
        Ok(c) => c,
        Err(done) => return done,
    };
    let later = |words: &str| {
        let mut r = refusal(REFUSED, words, &c.mint);
        r["retry_soon"] = json!(true);
        r
    };
    if !helper_supports_prompts(data_dir, helper_override) {
        return later(HELPER);
    }
    let Ok(accounts) = wallet::accounts_now(data_dir, cfg, helper_override) else {
        return later(NO_WALLET);
    };
    let (Some((exec, stor)), Ok(balance)) = (
        jobs::base_fees_now(cfg),
        collections::read_native_balance(&cfg.rpc, &accounts.public),
    ) else {
        return refusal(REFUSED, NO_CHAIN, &c.mint);
    };
    let (total, likely) = costs(c.mint.prompt.len(), exec, stor);
    json!({
        "ok": true,
        "account": accounts.public,
        "balance": balance.to_string(),
        "enough": balance >= total,
        "total": total.to_string(),
        "likely": likely.to_string(),
        "prompt": c.mint.prompt,
        "words": c.mint.words,
        // An earlier claim of these words may still land (0.8.3): claiming now is a second yes.
        "maybe_sent": c.mint.sent_ms > 0,
        "collection": {
            "config": c.collection.config,
            "definition": c.collection.definition,
            "name": c.collection.name,
            "uri": c.collection.uri,
            "description": c.collection.description,
            "minted": c.collection.minted,
            "copies": c.collection.copies
        }
    })
}

/// The claim itself, run as the background job `prompt_claim`. Gives the job's result and its
/// words, or the words it failed with (and the answer for the asking app).
pub(crate) fn claim(
    store: &JobStore,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &Value,
    say: impl Fn(&str, &str),
) -> Result<(PromptMint, &'static str), (String, Value)> {
    let dir = store.data_dir().to_path_buf();
    let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    let end = |r: Value| {
        let words = r["message"].as_str().unwrap_or(FAILED).to_owned();
        (words, r["answer"].clone())
    };
    let m = match check(&dir, cfg, args, view) {
        Ok(c) => c.mint,
        Err(r) if r["already"] == json!(true) => {
            let words = r["answer"]["words"].as_str().unwrap_or_default();
            let config = r["answer"]["config"].as_str().unwrap_or_default();
            let state = if r["state"] == json!(LANDED) {
                LANDED
            } else {
                WORKING
            };
            return saved(&dir, config, words)
                .map(|m| (m, state))
                .ok_or_else(|| end(r));
        }
        Err(r) => return Err(end(r)),
    };
    let fail = |state: &str, words: &str, m: &PromptMint| {
        Err((words.to_owned(), answer(false, state, words, m)))
    };

    // The account that will hold it is saved, with the prompt, before anything is sent. So is
    // that a send is due (0.8.3): the app may be closed or killed from here on, and the helper
    // can go on without it.
    let holding = if m.holding.is_empty() {
        match wallet::new_public_account(&dir, cfg, helper_override, None) {
            Ok(h) => h,
            Err(_) => return fail(REFUSED, NO_WALLET, &m),
        }
    } else {
        m.holding.clone()
    };
    let holding_nonce = nonce_of(cfg, &holding);
    let earlier = m.clone();
    let m = match save(&dir, &m.config, &m.words, |s| {
        *s = PromptMint {
            holding,
            sent_ms: now_ms(),
            unsure: true,
            holding_nonce,
            ..m.clone()
        };
    }) {
        Ok(m) => m,
        Err(e) => return fail(REFUSED, &e, &m),
    };
    say("claiming", "Claiming your NFT…");
    let limits: StepLimits = store.step_limits();
    let out = wallet::prompt_claim(
        &dir,
        cfg,
        helper_override,
        &m,
        limits.holding_open,
        limits.tx_wait,
    );
    let sent = out.may_have_sent();
    // Nothing more can come of this claim: only what an earlier one left stays.
    let ended = |s: &mut PromptMint, still: &PromptMint| {
        s.tx = still.tx.clone();
        s.sent_ms = still.sent_ms;
        s.unsure = still.unsure;
        s.holding_nonce = still.holding_nonce;
    };
    let nothing_left = PromptMint::default();
    // Whatever the helper said, the words' account says who owns them.
    let owner = owner_with(&m.mint_program, &m.config, &m.words, view);
    if let Ok(Owner::Copy { holding, number }) = &owner {
        if *holding != m.holding {
            let _ = save(&dir, &m.config, &m.words, |s| ended(s, &nothing_left));
            return fail(STATE_TAKEN, TAKEN, &m);
        }
        let (tx, block) = match &out.result {
            Ok(r) => (
                r["tx"].as_str().unwrap_or_default().to_owned(),
                r["block"].as_u64().unwrap_or(0),
            ),
            Err(CliError::NotSeenYet { hash, .. }) => (hash.clone(), 0),
            Err(_) => Default::default(),
        };
        let _ = save(&dir, &m.config, &m.words, |s| {
            if !tx.is_empty() {
                s.tx = tx;
                s.block = block;
            }
        });
        return match land(&dir, &m, holding, *number) {
            Ok(m) => Ok((m, LANDED)),
            Err(e) => fail(WORKING, &e, &m),
        };
    }
    let raw = match &out.result {
        Ok(_) => String::new(),
        Err(e) => e.message().to_ascii_lowercase(),
    };
    let hash = match &out.result {
        Ok(r) => r["tx"].as_str().unwrap_or_default().to_owned(),
        Err(CliError::NotSeenYet { hash, .. }) => hash.clone(),
        Err(_) => String::new(),
    };
    // It ended on chain without the copy (a revert): it can't land any more.
    let reverted = raw.contains("revert");
    if (sent || !hash.is_empty()) && !reverted {
        let kept = save(&dir, &m.config, &m.words, |s| {
            s.unsure = hash.is_empty();
            s.tx = hash;
            s.sent_ms = now_ms();
        });
        return Ok((kept.unwrap_or(m), WORKING));
    }
    // Reverted: its nonce is used, so no earlier send can land either. Else nothing was sent now.
    let still = if reverted { &nothing_left } else { &earlier };
    let _ = save(&dir, &m.config, &m.words, |s| ended(s, still));
    // The helper of a claim that was cut off still has the wallet.
    if raw == wallet::HELPER_BUSY_WORDS.to_ascii_lowercase() {
        return fail(REFUSED, wallet::HELPER_BUSY_WORDS, &m);
    }
    if raw.contains("not enough lez") {
        return fail(REFUSED, SHORT, &m);
    }
    if raw.contains("nothing was sent") {
        return fail(REFUSED, NO_CHAIN, &m);
    }
    if raw.contains("copies are taken") {
        return fail(REFUSED, SOLD_OUT, &m);
    }
    fail(REFUSED, FAILED, &m)
}

/// The words a finished claim shows.
#[must_use]
pub fn done_words(m: &PromptMint, state: &str) -> String {
    if state == LANDED {
        landed_words(m)
    } else {
        m.on_its_way().to_owned()
    }
}

/// A finished claim's answer for the asking app.
#[must_use]
pub fn done_answer(m: &PromptMint, state: &str) -> Value {
    if state == LANDED {
        landed_answer(m)
    } else {
        answer(true, WORKING, m.on_its_way(), m)
    }
}

/// Claims that were sent, or may have been, and aren't on chain yet (0.8.3), for "Your copies":
/// `{prompt, sent_ms, maybe}`. Each leaves the list when it lands or after [`RESEND_AFTER_MS`].
/// Read after [`copies_with`], which finds the ones that landed.
pub fn on_their_way(data_dir: &Path, now: u64) -> Vec<Value> {
    load(data_dir)
        .iter()
        .filter(|m| !m.landed && m.sent_ms > 0)
        .filter(|m| now.saturating_sub(m.sent_ms) < RESEND_AFTER_MS)
        .map(|m| json!({ "prompt": m.prompt, "sent_ms": m.sent_ms, "maybe": m.unsure }))
        .collect()
}

/// This wallet's copies for "Your copies", each read on chain again; a claim that landed after
/// the app stopped waiting for it is found here.
pub fn copies_with<F>(data_dir: &Path, cfg: &NetworkConfig, view: F) -> Vec<Value>
where
    F: Fn(&str, &str) -> Result<Option<Vec<u8>>, String> + Sync,
{
    let all = load(data_dir);
    crate::collections::in_parallel(&all, |m| {
        let mut m = m.clone();
        if !m.landed && !m.holding.is_empty() {
            if let Ok(Owner::Copy { holding, number }) =
                owner_with(&m.mint_program, &m.config, &m.words, &view)
            {
                if holding == m.holding {
                    m = land(data_dir, &m, &holding, number).unwrap_or(m);
                }
            }
        }
        if !m.landed {
            return Vec::new();
        }
        let rec = m.held_copy();
        let mut shown = collections::verify_held_copies_with(cfg.nft_program.trim(), &[rec], &view);
        for s in &mut shown {
            s["prompt"] = json!(m.prompt);
        }
        shown
    })
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(test)]
#[path = "mints_tests.rs"]
mod tests;
