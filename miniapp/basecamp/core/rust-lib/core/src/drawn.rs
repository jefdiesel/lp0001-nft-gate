// SPDX-License-Identifier: MIT OR Apache-2.0
//! Claiming from a random collection (core 0.10.0): the intent `lez.nft.mint` with no prompt
//! (`{version, config}`) claims a copy of a mint v6 collection. The copy is the person's when its
//! block is there; which piece it is comes out about three minutes later (`draws.rs`).
//!
//! A wallet may claim as many as it likes, so each claim is kept by the account it goes into
//! (`drawn-mints.json`), saved before anything is sent. The helper never claims twice into one
//! account, so a claim whose end nobody saw is tried again with the same one.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::collections;
use crate::config::{parse_account_b58, write_private_atomic, NetworkConfig};
use crate::draws::{self, Place};
use crate::jobs::{self, now_ms, JobStore};
use crate::mints::{
    nonce_of, FAILED, LANDED, MAYBE_SENT, NO_CHAIN, NO_WALLET, ON_ITS_WAY, REFUSED,
    RESEND_AFTER_MS, SETTLES_AFTER_MS, SHORT, SOLD_OUT, WORKING,
};
use crate::prover::helper_supports_draws;
use crate::v6;
use crate::wallet::{self, CliError};

/// What the claim declares at most (helper 0.7.0, `client/src/network.rs`), and about what it
/// uses: real claims on the testnet paid 1.31 to 1.33 million LEZ, both base fees being 8.
const CLAIM_GAS_LIMIT: u128 = 306_000;
const CLAIM_CYCLES: u128 = 164_000;
const CLAIM_BYTES_LIMIT: u128 = 1_500;
const CLAIM_BYTES: u128 = 1_350;
/// How long a landed claim waits for its draw before it is answered without: a new one has three
/// blocks to wait for, and only one that landed long since is there at once.
const DRAW_WITHIN: Duration = Duration::from_secs(5);
/// A claim the chain no longer has is shown as being drawn for this long.
const GONE_FOR_MS: u64 = 12 * 3_600_000;

/// A claim that landed, while its draw isn't out.
pub const DRAWING: &str = "Your mint is on chain. Making sure it stays there…";
const NOT_DRAWN: &str =
    "Your mint is on chain. Making sure it stays there before yours is shown: usually about 3 minutes.";
pub const HELPER: &str =
    "This needs the helper that comes with Logos Pioneers 0.12.0. Update or reopen Logos Pioneers.";
pub const HAS_PRICE: &str =
    "This collection has a price, and this version of Logos Pioneers claims free ones only. Nothing was sent.";
pub const HAS_LIST: &str =
    "Only wallets on this collection's list can claim, and this version of Logos Pioneers can't do that yet. Nothing was sent.";
pub const HAS_LIMIT: &str =
    "This collection has a limit for each wallet, and this version of Logos Pioneers can't claim from it yet. Nothing was sent.";

/// True for a request that names no prompt, on a network with random collections.
#[must_use]
pub fn is_asked(cfg: &NetworkConfig, args: &Value) -> bool {
    !cfg.mint_program_v6.trim().is_empty() && args["prompt"].as_str().unwrap_or_default().is_empty()
}

/// One claim of this wallet.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DrawnMint {
    pub mint_program: String,
    pub config: String,
    pub definition: String,
    pub name: String,
    pub uri: String,
    pub holding: String,
    pub number: u64,
    pub tx: String,
    pub block: u64,
    /// When a send went out, or was due, that nobody saw land (0: none).
    pub sent_ms: u64,
    /// `sent_ms` is set, but no answer said that it went out.
    pub unsure: bool,
    /// The holding's nonce before that send: past it, the claim can't land any more.
    pub holding_nonce: Option<u64>,
    pub landed: bool,
    /// The name of its piece, and the row that name is for ("": not read yet).
    pub piece: String,
    pub piece_row: Option<u32>,
    /// When the chain was first seen without this landed claim: its block was replaced, and the
    /// claim isn't in another one yet (0: it is there).
    pub gone_ms: u64,
}

impl DrawnMint {
    /// This copy as it is sent: by the name of its piece, which everyone sees, never by the
    /// claim's number.
    pub(crate) fn copy_to_send(&self) -> collections::HeldCopyRecord {
        let mut copy = self.held_copy();
        copy.copy_number = 0;
        if !self.piece.is_empty() {
            copy.name = self.piece.clone();
        }
        copy
    }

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
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("drawn-mints.json")
}

#[must_use]
pub fn load(data_dir: &Path) -> Vec<DrawnMint> {
    std::fs::read(file(data_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Saves the claim into `m.holding`. A file that is there and can't be read is never written over.
fn save(data_dir: &Path, m: &DrawnMint) -> Result<(), String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all: Vec<DrawnMint> = match std::fs::read(file(data_dir)) {
        Ok(b) => serde_json::from_slice(&b)
            .map_err(|_| "Your saved NFTs could not be read, so nothing was sent.".to_owned())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("Your saved NFTs could not be read ({e}).")),
    };
    match all.iter_mut().find(|s| s.holding == m.holding) {
        // A landed claim stays landed, whoever saves late.
        Some(s) if s.landed && !m.landed => {}
        Some(s) => *s = m.clone(),
        None => all.push(m.clone()),
    }
    let bytes = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
    write_private_atomic(&file(data_dir), &bytes)
}

/// The number the chain gives the claim into `m.holding` (None: not there).
fn number_on_chain<F>(m: &DrawnMint, mut view: F) -> Result<Option<u64>, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let account = collections::copy_pda(&m.mint_program, &m.config, &m.holding)?;
    Ok(view(&account, &m.mint_program)?
        .and_then(|raw| collections::decode_copy_record(&raw, &m.config, &m.holding)))
}

fn land(data_dir: &Path, m: &DrawnMint, number: u64) -> DrawnMint {
    let m = DrawnMint {
        number,
        landed: true,
        sent_ms: 0,
        unsure: false,
        holding_nonce: None,
        ..m.clone()
    };
    // Not saved: the next look at the chain finds it again.
    let _ = save(data_dir, &m);
    m
}

/// The name of the piece a claim got, saved once it is read. None: not drawn yet.
fn name_piece(
    data_dir: &Path,
    cfg: &NetworkConfig,
    m: &mut DrawnMint,
    row: Option<u32>,
) -> Option<String> {
    let row = row?;
    if m.piece.is_empty() || m.piece_row != Some(row) {
        let read = crate::art::piece_name(cfg, &m.uri, &m.name, row);
        m.piece_row = read.is_some().then_some(row);
        m.piece = read.unwrap_or_else(|| crate::parts::numbered(&m.name, row));
        // Not saved: read again next time.
        let _ = save(data_dir, m);
    }
    Some(m.piece.clone())
}

/// How a landed claim stands on the chain as it is now, `m` corrected with it: a block that isn't
/// final can be replaced, and then the claim is in another one, drawn again, maybe with another
/// number. The flag: the chain doesn't have the claim just now.
fn current<F>(data_dir: &Path, cfg: &NetworkConfig, m: &mut DrawnMint, view: F) -> (Place, bool)
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let before = m.clone();
    let mut at = draws::place(data_dir, cfg, &m.config, m.number);
    let mut gone = false;
    if !at.settled {
        match number_on_chain(m, view) {
            Ok(Some(n)) => {
                m.gone_ms = 0;
                if n != m.number {
                    m.number = n;
                    at = draws::place(data_dir, cfg, &m.config, n);
                }
            }
            // A piece that is shown stays: a server that is behind doesn't have the claim yet, and
            // `draws` takes the piece back when its block is replaced.
            Ok(None) if at.row.is_none() => {
                gone = true;
                if m.gone_ms == 0 {
                    m.gone_ms = now_ms();
                }
            }
            Ok(None) => {}
            Err(_) => {}
        }
    }
    if at.block > 0 && !at.reading {
        m.block = at.block;
    }
    if at.row.is_none() && at.state == "drawing" && !at.reading {
        // Drawn again: what it was is no longer true.
        m.piece.clear();
        m.piece_row = None;
    }
    if *m != before {
        let _ = save(data_dir, m);
    }
    (at, gone)
}

/// `current` and the piece's name for the claim into `holding`, before it is sent.
pub(crate) fn correct<F>(data_dir: &Path, cfg: &NetworkConfig, holding: &str, view: F)
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let mut mine = load(data_dir).into_iter();
    if let Some(mut m) = mine.find(|m| m.landed && m.holding == holding) {
        let (at, _) = current(data_dir, cfg, &mut m, view);
        name_piece(data_dir, cfg, &mut m, at.row);
    }
}

/// Starts reading the collections this wallet has claims of.
pub fn warm(data_dir: &Path, cfg: &NetworkConfig) {
    let mine = load(data_dir).into_iter().filter(|m| m.landed);
    let configs: std::collections::BTreeSet<String> = mine.map(|m| m.config).collect();
    for config in configs {
        draws::warm(data_dir, cfg, &config);
    }
}

/// `mint("claimed", {config, holding})`: a landed claim as it stands now, for the sheet that
/// shows it or shares it. `settled`: it can't change any more; `rereading`: a read under way may
/// change it.
pub fn claimed(data_dir: &Path, cfg: &NetworkConfig, args: &Value) -> Value {
    let (config, holding) = (args["config"].as_str(), args["holding"].as_str());
    let mine = load(data_dir).into_iter().find(|m| {
        m.landed && Some(m.holding.as_str()) == holding && Some(m.config.as_str()) == config
    });
    let Some(mut m) = mine else {
        return json!({ "ok": false, "error": "This wallet has no such claim." });
    };
    let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    let (at, _) = current(data_dir, cfg, &mut m, view);
    let (_, answer) = told(data_dir, cfg, m, at.row);
    json!({ "ok": true, "answer": answer, "draw": at.state, "settled": at.settled,
        "rereading": at.reading && !at.settled })
}

/// How a landed claim is told: (its words, the answer).
fn told(
    data_dir: &Path,
    cfg: &NetworkConfig,
    mut m: DrawnMint,
    row: Option<u32>,
) -> (String, Value) {
    let piece = name_piece(data_dir, cfg, &mut m, row);
    let words = match &piece {
        Some(name) => format!("You got {name}."),
        None => NOT_DRAWN.to_owned(),
    };
    let mut a = answer(true, LANDED, &words, &m, row);
    a["piece"] = json!(piece);
    (words, a)
}

/// The answer the asking app gets. `row` is null until it is drawn.
fn answer(ok: bool, state: &str, message: &str, m: &DrawnMint, row: Option<u32>) -> Value {
    json!({
        "ok": ok,
        "state": state,
        "message": message,
        "config": m.config,
        "holding": m.holding,
        "number": m.number,
        "row": row,
        "piece": Value::Null,
        "tx": m.tx
    })
}

fn refusal(message: &str, m: &DrawnMint) -> Value {
    json!({ "ok": false, "message": message, "answer": answer(false, REFUSED, message, m, None) })
}

/// Why a claim from this collection isn't made.
fn refused(c: &v6::Config) -> Option<&'static str> {
    if c.price > 0 {
        Some(HAS_PRICE)
    } else if c.allowlist {
        Some(HAS_LIST)
    } else if c.wallet_limit > 0 {
        Some(HAS_LIMIT)
    } else if c.minted >= c.copies() {
        Some(SOLD_OUT)
    } else {
        None
    }
}

/// The collection on chain, its name and picture the same in the NFT program's own words.
fn collection<F>(cfg: &NetworkConfig, config: &str, mut view: F) -> Result<v6::Config, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let program = cfg.mint_program_v6.trim();
    let raw = view(config, program)
        .map_err(|_| NO_CHAIN.to_owned())?
        .filter(|r| !r.is_empty())
        .ok_or_else(|| draws::NOT_FOUND.to_owned())?;
    let c = v6::decode_config(&raw, program, config)?;
    let def = view(&c.definition, cfg.nft_program.trim())
        .map_err(|_| NO_CHAIN.to_owned())?
        .and_then(|raw| collections::decode_nft_definition(&raw).ok().flatten());
    match def {
        Some(d) if d.name == c.name && d.uri == c.uri && d.printable_supply == c.supply => Ok(c),
        _ => Err("This collection doesn't match its NFTs on chain.".to_owned()),
    }
}

/// How a request stands before anything is sent.
enum Checked {
    /// It can go on: the collection, and the claim with the account of an earlier one that never
    /// landed.
    Ready(Box<v6::Config>, DrawnMint),
    /// An earlier claim landed meanwhile.
    Landed(DrawnMint),
    /// An earlier claim may land yet.
    Waiting(DrawnMint),
    Refused(Value),
}

fn check<F>(data_dir: &Path, cfg: &NetworkConfig, args: &Value, mut view: F) -> Checked
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let asked = args["config"].as_str().unwrap_or_default();
    let mut m = DrawnMint {
        config: asked.trim().to_owned(),
        mint_program: cfg.mint_program_v6.trim().to_owned(),
        ..Default::default()
    };
    m.config = match parse_account_b58(asked) {
        Ok(c) => c,
        Err(e) => return Checked::Refused(refusal(&e, &m)),
    };
    let c = match collection(cfg, &m.config, &mut view) {
        Ok(c) => c,
        Err(e) => return Checked::Refused(refusal(&e, &m)),
    };
    m.definition = c.definition.clone();
    m.name = c.name.clone();
    m.uri = c.uri.clone();
    let open = load(data_dir)
        .into_iter()
        .find(|e| !e.landed && e.config == m.config && e.mint_program == m.mint_program);
    if let Some(e) = open {
        // The nonce first: no record after it is used means that the send ended without a copy.
        let ended = e.sent_ms > 0
            && now_ms().saturating_sub(e.sent_ms) >= SETTLES_AFTER_MS
            && e.holding_nonce
                .is_some_and(|was| nonce_of(cfg, &e.holding).is_some_and(|now| now > was));
        match number_on_chain(&e, &mut view) {
            Err(_) => return Checked::Refused(refusal(NO_CHAIN, &m)),
            Ok(Some(n)) => return Checked::Landed(land(data_dir, &e, n)),
            Ok(None) => {}
        }
        m.holding = e.holding.clone();
        if e.sent_ms > 0 && !ended {
            let recent = now_ms().saturating_sub(e.sent_ms) < RESEND_AFTER_MS;
            if recent && args["again"] != json!(true) {
                return Checked::Waiting(e);
            }
            m.sent_ms = e.sent_ms;
            m.unsure = e.unsure;
            m.holding_nonce = e.holding_nonce;
            m.tx = e.tx;
        }
    }
    if let Some(why) = refused(&c) {
        return Checked::Refused(refusal(why, &m));
    }
    Checked::Ready(Box::new(c), m)
}

fn waiting_words(m: &DrawnMint) -> &'static str {
    if m.unsure {
        MAYBE_SENT
    } else {
        ON_ITS_WAY
    }
}

/// (what the account must hold, about what it pays) at base fees `exec` and `stor`.
fn costs(exec: u64, stor: u64) -> (u128, u128) {
    let (exec, stor) = (u128::from(exec), u128::from(stor));
    (
        (CLAIM_GAS_LIMIT * exec + CLAIM_BYTES_LIMIT * stor) * 5 / 4,
        CLAIM_CYCLES * exec + CLAIM_BYTES * stor,
    )
}

/// `mint("quote", {config})`: what the sheet shows. Pays nothing.
pub fn quote(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &Value,
) -> Value {
    let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    let (c, m) = match check(data_dir, cfg, args, view) {
        Checked::Ready(c, m) => (c, m),
        Checked::Refused(r) => return r,
        Checked::Landed(m) => {
            let row = draws::row_soon(data_dir, cfg, &m.config, m.number, Duration::ZERO);
            let (words, answer) = told(data_dir, cfg, m, row);
            return json!({ "ok": true, "already": true, "state": LANDED,
                "message": words, "answer": answer });
        }
        Checked::Waiting(m) => {
            let words = waiting_words(&m);
            return json!({ "ok": true, "already": true, "state": WORKING,
                "maybe_sent": m.unsure, "message": words,
                "answer": answer(true, WORKING, words, &m, None) });
        }
    };
    let later = |words: &str| {
        let mut r = refusal(words, &m);
        r["retry_soon"] = json!(true);
        r
    };
    if !helper_supports_draws(data_dir, helper_override) {
        return later(HELPER);
    }
    let Ok(accounts) = wallet::accounts_now(data_dir, cfg, helper_override) else {
        return later(NO_WALLET);
    };
    let (Some((exec, stor)), Ok(balance)) = (
        jobs::base_fees_now(cfg),
        collections::read_native_balance(&cfg.rpc, &accounts.public),
    ) else {
        return refusal(NO_CHAIN, &m);
    };
    let (total, likely) = costs(exec, stor);
    json!({
        "ok": true,
        "random": true,
        "account": accounts.public,
        "balance": balance.to_string(),
        "enough": balance >= total,
        "total": total.to_string(),
        "likely": likely.to_string(),
        "maybe_sent": m.sent_ms > 0,
        "collection": {
            "config": m.config,
            "definition": c.definition,
            "name": c.name,
            "uri": c.uri,
            "description": c.description,
            "minted": c.minted,
            "copies": c.copies()
        }
    })
}

/// The claim, run as the background job `prompt_claim`: (ended well, its words, the answer).
pub(crate) fn claim(
    store: &JobStore,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    args: &Value,
    say: impl Fn(&str, &str),
) -> (bool, String, Value, DrawnMint) {
    let dir = store.data_dir().to_path_buf();
    let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    let fail = |words: &str, m: DrawnMint| {
        let a = answer(false, REFUSED, words, &m, None);
        (false, words.to_owned(), a, m)
    };
    let landed = |m: DrawnMint| {
        say("drawing", DRAWING);
        let row = draws::row_soon(&dir, cfg, &m.config, m.number, DRAW_WITHIN);
        let (words, a) = told(&dir, cfg, m.clone(), row);
        (true, words, a, m)
    };
    let waiting = |m: DrawnMint| {
        let words = waiting_words(&m);
        let a = answer(true, WORKING, words, &m, None);
        (true, words.to_owned(), a, m)
    };
    let mut m = match check(&dir, cfg, args, view) {
        Checked::Ready(_, m) => m,
        Checked::Landed(m) => return landed(m),
        Checked::Waiting(m) => return waiting(m),
        Checked::Refused(r) => {
            let words = r["message"].as_str().unwrap_or(FAILED).to_owned();
            return (false, words, r["answer"].clone(), DrawnMint::default());
        }
    };
    if m.holding.is_empty() {
        m.holding = match wallet::new_public_account(&dir, cfg, helper_override, None) {
            Ok(h) => h,
            Err(_) => return fail(NO_WALLET, m),
        };
    }
    // Saved before anything is sent, with that a send is due: the app may be closed from here on.
    let earlier = m.clone();
    m.holding_nonce = nonce_of(cfg, &m.holding);
    m.sent_ms = now_ms();
    m.unsure = true;
    if let Err(e) = save(&dir, &m) {
        return fail(&e, m);
    }
    say("claiming", "Claiming your NFT…");
    let limits = store.step_limits();
    let out = wallet::draw_claim(
        &dir,
        cfg,
        helper_override,
        &m,
        limits.holding_open,
        limits.tx_wait,
    );
    match &out.result {
        Ok(r) => {
            m.tx = r["tx"].as_str().unwrap_or_default().to_owned();
            m.block = r["block"].as_u64().unwrap_or(0);
        }
        Err(CliError::NotSeenYet { hash, .. }) => m.tx = hash.clone(),
        Err(_) => {}
    }
    // Whatever the helper said, the copy's record says whether it landed.
    if let Ok(Some(number)) = number_on_chain(&m, view) {
        return landed(land(&dir, &m, number));
    }
    let raw = match &out.result {
        Ok(_) => String::new(),
        Err(e) => e.message().to_ascii_lowercase(),
    };
    let reverted = raw.contains("revert");
    if (out.may_have_sent() || !m.tx.is_empty()) && !reverted {
        m.unsure = m.tx.is_empty();
        m.sent_ms = now_ms();
        let _ = save(&dir, &m);
        return waiting(m);
    }
    // Nothing more can come of this claim: only what an earlier one left stays. A revert used the
    // account's nonce, so no earlier one can land either.
    let still = if reverted {
        DrawnMint {
            sent_ms: 0,
            unsure: false,
            holding_nonce: None,
            tx: String::new(),
            ..earlier
        }
    } else {
        earlier
    };
    let _ = save(&dir, &still);
    let words = if raw == wallet::HELPER_BUSY_WORDS.to_ascii_lowercase() {
        wallet::HELPER_BUSY_WORDS
    } else if raw.contains("not enough lez") {
        SHORT
    } else if raw.contains("nothing was sent") {
        NO_CHAIN
    } else if raw.contains("copies are taken") {
        SOLD_OUT
    } else {
        FAILED
    };
    fail(words, still)
}

/// Claims that were sent, or may have been, and aren't on chain yet, as `mints::on_their_way`
/// lists them: the collection's name stands for the prompt.
pub fn on_their_way(data_dir: &Path, now: u64) -> Vec<Value> {
    load(data_dir)
        .iter()
        .filter(|m| !m.landed && m.sent_ms > 0)
        .filter(|m| now.saturating_sub(m.sent_ms) < RESEND_AFTER_MS)
        .map(|m| json!({ "prompt": m.name, "random": true, "sent_ms": m.sent_ms, "maybe": m.unsure }))
        .collect()
}

/// This wallet's copies for "Your copies", each read on chain again, with its `row` and
/// `piece` (its name; both null while it is being drawn), `draw` ("drawn", or why not), and
/// whether its row is `settled` or being read again (`rereading`).
pub fn copies_with<F>(data_dir: &Path, cfg: &NetworkConfig, view: F) -> Vec<Value>
where
    F: Fn(&str, &str) -> Result<Option<Vec<u8>>, String> + Sync,
{
    collections::in_parallel(&load(data_dir), |m| {
        let mut m = m.clone();
        if !m.landed {
            if let Ok(Some(n)) = number_on_chain(&m, &view) {
                m = land(data_dir, &m, n);
            }
        }
        if !m.landed {
            return Vec::new();
        }
        let copy = [m.held_copy()];
        let mut shown = collections::verify_held_copies_with(cfg.nft_program.trim(), &copy, &view);
        let missing = shown.is_empty();
        if missing && !matches!(number_on_chain(&m, &view), Ok(None)) {
            // Its record is there: it was sent to somebody else.
            return shown;
        }
        let (at, gone) = current(data_dir, cfg, &mut m, &view);
        if missing && (!gone || now_ms().saturating_sub(m.gone_ms) < GONE_FOR_MS) {
            shown.push(collections::held_view(&m.held_copy(), false, !gone));
        }
        for s in &mut shown {
            s["copy_number"] = json!(m.number);
            s["block"] = json!(m.block);
            s["random"] = json!(true);
            s["row"] = json!(at.row);
            s["draw"] = json!(at.state);
            s["settled"] = json!(at.settled);
            s["rereading"] = json!(at.reading && !at.settled);
            s["piece"] = json!(name_piece(data_dir, cfg, &mut m, at.row));
        }
        shown
    })
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(test)]
#[path = "drawn_tests.rs"]
mod tests;
