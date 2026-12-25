// SPDX-License-Identifier: MIT OR Apache-2.0
//! Finisher NFTs (0.7.2): the `lez.game.finish` claim.
//!
//! LNS Browser hands Logos Pioneers a finished run (`lns-game-replay/1`). Pioneers checks it,
//! stores it on ChunkTech from the room account, opens an NFT holding for the game's Finisher
//! collection in a fresh public account of this wallet, and asks the referee (on the faucet:
//! `POST <faucet>/finisher`) to print a copy into that holding. The referee replays the run with
//! its own engine and prints only for a win; it is also the collection's minter (mint v3), so
//! Pioneers never claims a Finisher copy itself.
//!
//! What was paid for is saved per game in `finisher_state.json` before the next step starts, so
//! a retry reuses a stored run record and an opened holding instead of paying again.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::config::{parse_account_b58, validate_faucet_url, write_private_atomic};

/// The intent Logos Pioneers provides (metadata.json `provides`).
pub const INTENT: &str = "lez.game.finish";
/// The only intent version this app answers.
pub const INTENT_VERSION: &str = "1";
/// Most characters in a run record handed over by the intent (Basecamp's string limit).
pub const MAX_REPLAY_CHARS: usize = 65_536;
pub const REPLAY_FORMAT: &str = "lns-game-replay/1";
/// Most games read from the referee's list.
pub const MAX_FINISHER_GAMES: usize = 50;
const MAX_ROOTS_PER_GAME: usize = 32;
const MAX_TEXT_CHARS: usize = 64;
const MAX_ROOT_CHARS: usize = 128;
const MAX_MESSAGE_CHARS: usize = 300;

pub const STATE_FILE: &str = "finisher_state.json";
/// Folder (in the data folder) for each game's run record and upload progress.
pub const FINISHER_DIR: &str = "finisher";

/// Fee estimates for the approval sheet (shown as "about"): storing a run record (a manifest and
/// one or two pieces) and opening a holding (one public transaction and a new account). They
/// cover the fee each transaction reserves (its max_fee), not only what it pays: the wallet
/// needs the reserve in the account before it sends. Measured 2026-12-24 on testnet 0.4.1: a
/// manifest declares about 10,100 gas, a piece about 7,500 + 0.21 per byte of run record, a
/// holding about 52,000, at 13 to 17 LEZ a gas; the estimates assume 25. A 15,633-byte record
/// and a new holding reserved 1,003,535 and paid 500,824.
pub const STORE_OVERHEAD_ESTIMATE: u128 = 600_000;
pub const STORE_PER_BYTE_ESTIMATE: u128 = 8;
pub const HOLDING_ESTIMATE: u128 = 1_400_000;

const GAMES_TIMEOUT: Duration = Duration::from_secs(8);
/// The referee answers a claim within about 30 s (it fetches and replays the run).
const POST_TIMEOUT: Duration = Duration::from_secs(45);
const STATUS_TIMEOUT: Duration = Duration::from_secs(10);

// ── Words ───────────────────────────────────────────────────────────────────

pub const NOT_A_GAME_WORDS: &str =
    "This game doesn't give a Finisher NFT, so there is nothing to claim.";
/// The referee's list lacks a game this claim was started for (0.7.2): only its own refusal of
/// a claim (NOT_ALLOWED_GAME) ends a claim for good, never one short list.
pub const GAME_NOT_LISTED_WORDS: &str = "The referee's list doesn't show this game just now. Press Try again in Logos Pioneers → Collections in a few minutes: your run is kept.";
pub const WRONG_ROOT_WORDS: &str = "This copy of the game isn't one the referee knows. Open the game by its LNS name in LNS Browser and finish it there.";
pub const GAMES_UNREACHABLE_WORDS: &str =
    "Could not reach the referee's list of games. Check your connection and try again.";
pub const NO_ANSWER_WORDS: &str = "No clear answer from the referee. Press Try again in Logos Pioneers → Collections: it asks the referee first, so nothing is claimed or paid twice.";
pub const ANOTHER_CLAIM_WORDS: &str =
    "Logos Pioneers is already busy with a Finisher claim. Let it finish, then try again.";
/// A second request for a claim that is already running (0.7.2): nothing new is started.
pub const ALREADY_WORKING_WORDS: &str =
    "Logos Pioneers is already working on this claim. See Logos Pioneers → Collections.";
/// The answer LNS Browser gets when the claim is still running at the answer deadline.
/// A sheet left (Cancel, Close, unanswered) for a claim already paid for in part (0.7.2).
/// Judged per game (0.7.2): an earlier run's stored run record counts too.
pub const LEFT_PAID_WORDS: &str = "Your claim is waiting in Logos Pioneers: part of it is already paid for. Go on from Logos Pioneers → Collections: nothing is paid twice.";
/// Leaving the sheet for a new run of a game whose earlier run the referee refused for good
/// (0.7.2): there is no Try again in Collections for it, so the words say how to claim with it.
pub const LEFT_NEW_RUN_WORDS: &str = "You left before claiming with this run, so nothing more was paid. To claim with it, press claim again on the game's finish screen in LNS Browser.";
/// The referee no longer has an accepted claim, and it can't be sent again by itself (0.7.2).
pub const CLAIM_LOST_WORDS: &str = "The referee no longer has your claim. Press Try again: your run record and NFT holding are already paid for, so nothing is paid again.";
/// A claim the referee lost, sent again for [`GIVE_UP_AFTER`] without the referee taking it back
/// (0.7.2): no longer "on its way".
pub const REFEREE_UNREACHABLE_WORDS: &str = "The referee couldn't be reached to take your claim back. Press Try again in a few minutes: your run record and NFT holding are already paid for, so nothing is paid again.";
/// How long a claim the referee lost is sent again before Logos Pioneers stops and offers Try
/// again (0.7.2). Under the app's 15 minutes of watching.
pub const GIVE_UP_AFTER: Duration = Duration::from_secs(9 * 60);
pub const STILL_WORKING_WORDS: &str =
    "Logos Pioneers is still working on your claim. See Logos Pioneers → Collections for how it ends.";
/// The run record names its game copy as `cid://…` (or with spaces): the referee compares the
/// listed root strings exactly, so it would refuse it after the run record was paid for.
pub const REPLAY_ROOT_FORM_WORDS: &str = "This run record names its copy of the game in a form the referee doesn't take, so it can't be claimed. Nothing was paid. Update LNS Browser, finish the game again and claim from the finish screen.";

fn landed_words(title: &str, number: u64) -> String {
    if number > 0 {
        format!("Your Finisher NFT #{number} for {title} is in Logos Pioneers → Collections.")
    } else {
        format!("Your Finisher NFT for {title} is in Logos Pioneers → Collections.")
    }
}

/// What the person reads once the referee has accepted (or printed) the claim.
pub fn accepted_words(title: &str, state: &str, number: Option<u64>) -> String {
    let n = number.filter(|n| *n > 0);
    if state == "landed" {
        return landed_words(title, n.unwrap_or(0));
    }
    match n {
        Some(n) => format!(
            "Verified. Your Finisher NFT #{n} is on its way: see Logos Pioneers → Collections."
        ),
        None => "Verified. Your Finisher NFT is on its way: see Logos Pioneers → Collections."
            .to_owned(),
    }
}

/// The copy number a referee message mentions ("… (#12)"), if any.
pub fn number_in(message: &str) -> Option<u64> {
    let at = message.find('#')?;
    let digits: String = message[at + 1..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok().filter(|n| *n > 0)
}

/// One plain sentence for each referee error code. `number` is the copy already held, if known.
pub fn refusal_words(code: &str, message: &str, number: Option<u64>) -> String {
    match code {
        "ALREADY_CLAIMED" => match number.or_else(|| number_in(message)) {
            Some(n) => format!("You already have this game's Finisher NFT (#{n})."),
            None => "You already have this game's Finisher NFT.".to_owned(),
        },
        "NOT_WON" => "The referee replayed your run and it did not finish the game, so it can't earn a Finisher NFT. Finish the whole game in LNS Browser and claim again.".to_owned(),
        "REPLAY_REFUSED" => "The referee could not use this run record. Play the game again in LNS Browser, finish it, and claim from the finish screen.".to_owned(),
        "REPLAY_USED" => "This run was already used for a Finisher NFT. Finish the game again for a new run.".to_owned(),
        "NOT_ALLOWED_GAME" => NOT_A_GAME_WORDS.to_owned(),
        "REPLAY_FETCH" => "The referee could not read your stored run yet. Press Try again in Logos Pioneers → Collections in a minute: your run is kept, so nothing is paid twice.".to_owned(),
        "NO_HOLDING" => "The referee can't see your new NFT holding yet. Press Try again in Logos Pioneers → Collections in a minute.".to_owned(),
        "RATE_LIMITED" => "The referee has had many claims just now. Press Try again in Logos Pioneers → Collections in a few minutes.".to_owned(),
        "BUSY" => "The referee is busy. Press Try again in Logos Pioneers → Collections in a minute.".to_owned(),
        "BAD_REQUEST" => "The referee could not read what Logos Pioneers sent. Update Logos Pioneers, then press Try again in Logos Pioneers → Collections: nothing is paid twice.".to_owned(),
        "UNAVAILABLE" => "The referee isn't running on this faucet yet. Try again later: your run is kept in Logos Pioneers → Collections.".to_owned(),
        _ => {
            let clean = clean_text(message, MAX_MESSAGE_CHARS);
            if clean.is_empty() {
                format!("The referee refused this claim ({}).", clean_text(code, 40))
            } else {
                format!("The referee refused this claim: {clean}")
            }
        }
    }
}

/// Codes after which this run record can never earn a copy (a new run is needed).
pub fn replay_is_spent(code: &str) -> bool {
    matches!(
        code,
        "NOT_WON" | "REPLAY_REFUSED" | "REPLAY_USED" | "NOT_ALLOWED_GAME"
    )
}

/// Codes after which pressing Try again can work.
pub fn retry_may_work(code: &str) -> bool {
    matches!(
        code,
        "REPLAY_FETCH"
            | "NO_HOLDING"
            | "RATE_LIMITED"
            | "BUSY"
            | "UNAVAILABLE"
            | "BAD_REQUEST"
            | ""
    )
}

/// Right-to-left and other direction controls: a title or app name with them could show
/// reversed or mixed into the words around it (0.7.2).
pub fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

pub fn clean_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control() && !is_bidi_control(*c))
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn is_hex32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A root list CID as compared: without `cid://`, trimmed.
pub fn root_key(raw: &str) -> String {
    raw.trim().trim_start_matches("cid://").to_owned()
}

fn valid_root(raw: &str) -> bool {
    let k = root_key(raw);
    !k.is_empty()
        && raw.trim().len() <= MAX_ROOT_CHARS
        && k.bytes().all(|b| b.is_ascii_alphanumeric())
}

// ── The intent's params ───────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishRequest {
    pub game_id: String,
    /// The game root LNS Browser named (`game_root`, `cid://` allowed).
    pub root: String,
    /// The run record's own `root`, exactly as written in it: the referee compares it with the
    /// roots it lists, character for character.
    pub replay_root: String,
    pub name: String,
    pub title: String,
    pub replay: String,
    pub replay_sha256: String,
    pub replay_chars: u64,
}

fn param_str<'a>(params: &'a Value, key: &str) -> &'a str {
    params.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Checks the intent's params and the run record against them (nothing is read or paid). A
/// refusal is one plain sentence.
pub fn check_finish_params(params: &Value) -> Result<FinishRequest, String> {
    if !params.is_object() {
        return Err("LNS Browser sent nothing Logos Pioneers can read.".to_owned());
    }
    if param_str(params, "version").trim() != INTENT_VERSION {
        return Err("LNS Browser asked in a way this Logos Pioneers doesn't know. Update Logos Pioneers and LNS Browser, then try again.".to_owned());
    }
    let game_id = param_str(params, "game_id").trim().to_ascii_lowercase();
    if !is_hex32(&game_id) {
        return Err("LNS Browser sent no valid game id.".to_owned());
    }
    let root = param_str(params, "game_root").trim().to_owned();
    if !valid_root(&root) {
        return Err("LNS Browser sent no valid game root.".to_owned());
    }
    let name = clean_text(param_str(params, "name"), MAX_TEXT_CHARS);
    let title = clean_text(param_str(params, "title"), MAX_TEXT_CHARS);
    let replay = param_str(params, "replay");
    let chars = replay.chars().count();
    if chars == 0 {
        return Err("LNS Browser sent no run record.".to_owned());
    }
    if chars > MAX_REPLAY_CHARS {
        return Err(format!(
            "This run record is {chars} characters, over the {MAX_REPLAY_CHARS} Logos Pioneers can take, so it can't be claimed. A shorter run of the game can."
        ));
    }
    let run: Value = serde_json::from_str(replay)
        .map_err(|_| "The run record from LNS Browser isn't readable.".to_owned())?;
    if !run.is_object() || run["format"].as_str() != Some(REPLAY_FORMAT) {
        return Err("That is not a game run record Logos Pioneers knows.".to_owned());
    }
    if run["game_id"].as_str().map(str::trim) != Some(game_id.as_str()) {
        return Err(
            "The run record is for a different game than LNS Browser named, so it can't be claimed."
                .to_owned(),
        );
    }
    if run["root"].as_str().map(root_key) != Some(root_key(&root)) {
        return Err(
            "The run record is for a different copy of the game than LNS Browser named, so it can't be claimed."
                .to_owned(),
        );
    }
    if run["end"]["status"].as_str() != Some("WON") {
        return Err(
            "This run did not finish the game, so it can't earn a Finisher NFT.".to_owned(),
        );
    }
    let replay_sha256 = hex::encode(Sha256::digest(replay.as_bytes()));
    let replay_root = run["root"].as_str().unwrap_or_default().to_owned();
    Ok(FinishRequest {
        game_id,
        root,
        replay_root,
        name,
        title,
        replay: replay.to_owned(),
        replay_sha256,
        replay_chars: chars as u64,
    })
}

// ── The referee's list of games ───────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FinisherGame {
    pub game_id: String,
    pub name: String,
    pub title: String,
    pub roots: Vec<String>,
    /// The Finisher collection's NFT definition.
    pub collection: String,
    /// Its mint v3 config.
    pub config: String,
    pub minted: u64,
}

impl FinisherGame {
    pub fn knows_root(&self, root: &str) -> Option<&str> {
        let want = root_key(root);
        self.roots
            .iter()
            .find(|r| root_key(r) == want)
            .map(String::as_str)
    }

    /// Whether `replay_root` is one of the listed roots, exactly (bare `z…`, no `cid://`, no
    /// spaces): the referee compares the strings as they are (0.7.2).
    pub fn lists_root_exactly(&self, replay_root: &str) -> bool {
        !replay_root.starts_with("cid://") && self.roots.iter().any(|r| r == replay_root)
    }

    /// Why a run record with this `root` can't be claimed for this game, before anything is
    /// paid; None when the referee will take it.
    pub fn replay_root_refusal(&self, replay_root: &str) -> Option<&'static str> {
        if self.lists_root_exactly(replay_root) {
            None
        } else if self.knows_root(replay_root).is_some() {
            Some(REPLAY_ROOT_FORM_WORDS)
        } else {
            Some(WRONG_ROOT_WORDS)
        }
    }

    /// The name people know the game by.
    pub fn shown_title(&self) -> String {
        if !self.title.is_empty() {
            self.title.clone()
        } else if !self.name.is_empty() {
            self.name.clone()
        } else {
            "this game".to_owned()
        }
    }
}

fn u64_field(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .unwrap_or(0)
}

/// The well-formed entries of a `GET /finisher/games` answer (untrusted: each collection is
/// still checked on chain before it is shown).
pub fn parse_games(body: &Value) -> Vec<FinisherGame> {
    let Some(list) = body.get("games").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out: Vec<FinisherGame> = Vec::new();
    for g in list.iter().take(MAX_FINISHER_GAMES) {
        let game_id = param_str(g, "game_id").trim().to_ascii_lowercase();
        let (Ok(collection), Ok(config)) = (
            parse_account_b58(param_str(g, "collection")),
            parse_account_b58(param_str(g, "config")),
        ) else {
            continue;
        };
        if !is_hex32(&game_id) || out.iter().any(|o| o.game_id == game_id) {
            continue;
        }
        let roots: Vec<String> = g
            .get("roots")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .filter(|r| valid_root(r))
                    .take(MAX_ROOTS_PER_GAME)
                    .map(|r| r.trim().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if roots.is_empty() {
            continue;
        }
        out.push(FinisherGame {
            game_id,
            name: clean_text(param_str(g, "name"), MAX_TEXT_CHARS),
            title: clean_text(param_str(g, "title"), MAX_TEXT_CHARS),
            roots,
            collection,
            config,
            minted: u64_field(&g["minted"]),
        });
    }
    out
}

fn route(base_url: &str, suffix: &str) -> Result<String, String> {
    let base = validate_faucet_url(base_url)?;
    Ok(format!("{}{suffix}", base.trim_end_matches('/')))
}

fn agent(read: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(read)
        .timeout_write(Duration::from_secs(10))
        .build()
}

/// `GET <faucet>/finisher/games`. Any failure (an older faucet answers 404/405) is an error the
/// caller treats as "no Finisher games".
pub fn get_games(base_url: &str) -> Result<Vec<FinisherGame>, String> {
    let url = route(base_url, "/finisher/games")?;
    let resp = agent(GAMES_TIMEOUT).get(&url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("HTTP {code}"),
        ureq::Error::Transport(t) => t.to_string(),
    })?;
    let body: Value = resp
        .into_json()
        .map_err(|_| "unreadable games list".to_owned())?;
    Ok(parse_games(&body))
}

// ── The referee's answers ─────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefereeReply {
    /// `verified` (the run won), `sent` (the print is on its way) or `landed` (printed).
    Accepted {
        state: String,
        number: Option<u64>,
        collection: String,
        message: String,
    },
    Refused {
        code: String,
        message: String,
        status: u16,
    },
    /// `/status`: the referee has no claim for this game and account.
    NotFound,
    /// No clear answer (no connection, a timeout, an unreadable answer).
    NoAnswer(String),
}

/// Reads one referee answer (`status` 0 = no HTTP answer at all).
pub fn parse_reply(status: u16, body: &str) -> RefereeReply {
    let v: Option<Value> = serde_json::from_str(body).ok();
    let code = v
        .as_ref()
        .and_then(|v| v.get("code"))
        .and_then(Value::as_str)
        .map(|c| clean_text(c, 40))
        .unwrap_or_default();
    let message = v
        .as_ref()
        .and_then(|v| v.get("message").or_else(|| v.get("error")))
        .and_then(Value::as_str)
        .map(|m| clean_text(m, MAX_MESSAGE_CHARS))
        .unwrap_or_default();
    if status == 200 {
        let Some(v) = v.as_ref().filter(|v| v["ok"].as_bool() == Some(true)) else {
            return RefereeReply::NoAnswer("unreadable answer".to_owned());
        };
        let state = v["state"].as_str().unwrap_or_default();
        if !matches!(state, "verified" | "sent" | "landed") {
            return RefereeReply::NoAnswer(format!("unknown state {}", clean_text(state, 20)));
        }
        return RefereeReply::Accepted {
            state: state.to_owned(),
            number: v["number"].as_u64().filter(|n| *n > 0),
            collection: v["collection"]
                .as_str()
                .and_then(|c| parse_account_b58(c).ok())
                .unwrap_or_default(),
            message,
        };
    }
    if status == 404 && code == "NOT_FOUND" {
        return RefereeReply::NotFound;
    }
    if !code.is_empty() && (400..600).contains(&status) {
        return RefereeReply::Refused {
            code,
            message,
            status,
        };
    }
    let fallback = match status {
        404 | 405 | 501 => "UNAVAILABLE",
        429 => "RATE_LIMITED",
        503 => "BUSY",
        _ => "",
    };
    if fallback.is_empty() {
        let why = if status == 0 {
            "no connection".to_owned()
        } else {
            format!("HTTP {status}")
        };
        return RefereeReply::NoAnswer(why);
    }
    RefereeReply::Refused {
        code: fallback.to_owned(),
        message,
        status,
    }
}

fn reply_of(result: Result<ureq::Response, ureq::Error>) -> RefereeReply {
    match result {
        Ok(r) => {
            let status = r.status();
            parse_reply(status, &r.into_string().unwrap_or_default())
        }
        Err(ureq::Error::Status(code, r)) => {
            parse_reply(code, &r.into_string().unwrap_or_default())
        }
        Err(ureq::Error::Transport(t)) => RefereeReply::NoAnswer(t.to_string()),
    }
}

/// `POST <faucet>/finisher {game_id, root, replay_cid, account}`.
pub fn post_finish(
    base_url: &str,
    game_id: &str,
    root: &str,
    replay_cid: &str,
    account: &str,
) -> RefereeReply {
    let url = match route(base_url, "/finisher") {
        Ok(u) => u,
        Err(e) => return RefereeReply::NoAnswer(e),
    };
    reply_of(
        agent(POST_TIMEOUT)
            .post(&url)
            .set("Content-Type", "application/json")
            .send_json(json!({
                "game_id": game_id,
                "root": root,
                "replay_cid": replay_cid,
                "account": account
            })),
    )
}

/// `GET <faucet>/finisher/status?game_id=…&account=…`.
pub fn get_status(base_url: &str, game_id: &str, account: &str) -> RefereeReply {
    if !is_hex32(game_id) || parse_account_b58(account).is_err() {
        return RefereeReply::NoAnswer("bad status query".to_owned());
    }
    let url = match route(
        base_url,
        &format!("/finisher/status?game_id={game_id}&account={account}"),
    ) {
        Ok(u) => u,
        Err(e) => return RefereeReply::NoAnswer(e),
    };
    reply_of(agent(STATUS_TIMEOUT).get(&url).call())
}

// ── Saved claims ──────────────────────────────────────────────────────────────

/// One game's claim, saved before each paid step so a retry pays for nothing twice.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FinisherClaim {
    pub game_id: String,
    pub root: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub config: String,
    #[serde(default)]
    pub definition: String,
    #[serde(default)]
    pub collection_name: String,
    #[serde(default)]
    pub uri: String,
    /// The run record's own `root` (what the referee is sent and compares exactly).
    #[serde(default)]
    pub replay_root: String,
    /// SHA-256 of the run record in `finisher/<game_id>/replay.json`.
    #[serde(default)]
    pub replay_sha256: String,
    #[serde(default)]
    pub replay_chars: u64,
    /// The stored run record (`cid://…`); empty until it is stored.
    #[serde(default)]
    pub replay_cid: String,
    /// Storing the run record was started (saved before the first piece is sent, 0.7.2): from
    /// then on LEZ may have been spent, so LNS Browser is never told the claim was refused.
    #[serde(default)]
    pub upload_started: bool,
    /// Something was paid for an earlier run of this game (its run record, or storing it was
    /// started), kept when a new run takes its place: what was paid is judged per game (0.7.2).
    #[serde(default)]
    pub paid_earlier: bool,
    /// When a claim the referee lost was last sent again (ms; 0 = never), so it is sent at most
    /// once every few minutes (0.7.2).
    #[serde(default)]
    pub resubmitted_ms: u64,
    /// When the referee was first seen without this accepted claim (ms; 0 = it has it), so
    /// sending it again stops after [`GIVE_UP_AFTER`] (0.7.2).
    #[serde(default)]
    pub lost_ms: u64,
    /// When a check of this accepted claim last got no answer from the referee (ms; 0 = it
    /// answered since), so the app says so instead of "on its way" (0.7.2).
    #[serde(default)]
    pub unreachable_ms: u64,
    /// The public account the copy goes to, chosen and saved before anything is sent.
    #[serde(default)]
    pub holding: String,
    #[serde(default)]
    pub holding_open: bool,
    #[serde(default)]
    pub holding_tx: String,
    /// A send opening the holding may have gone out and was never seen in a block (0.7.2): it
    /// may still land, so a later try that sends nothing never says nothing was paid for it.
    #[serde(default)]
    pub holding_maybe_sent: bool,
    /// The referee was asked at least once.
    #[serde(default)]
    pub submitted: bool,
    /// "" (not accepted) | verified | sent | landed
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub number: u64,
    /// The referee's last refusal code ("" = none).
    #[serde(default)]
    pub last_code: String,
    /// The last plain sentence shown for this claim.
    #[serde(default)]
    pub message: String,
    /// The referee's own sentence while the copy is on its way ("… is waiting for its funds."):
    /// it has no failed state, so a print that keeps failing stays verified with its reason here.
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub updated_ms: u64,
}

impl FinisherClaim {
    pub fn accepted(&self) -> bool {
        matches!(self.state.as_str(), "verified" | "sent" | "landed")
    }

    pub fn shown_title(&self) -> String {
        if !self.title.is_empty() {
            self.title.clone()
        } else if !self.name.is_empty() {
            self.name.clone()
        } else if !self.collection_name.is_empty() {
            self.collection_name.clone()
        } else {
            "this game".to_owned()
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FinisherLocalState {
    #[serde(default)]
    pub claims: Vec<FinisherClaim>,
}

static STATE_LOCK: Mutex<()> = Mutex::new(());

impl FinisherLocalState {
    pub fn load(data_dir: &Path) -> Self {
        std::fs::read_to_string(data_dir.join(STATE_FILE))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save(&self, data_dir: &Path) -> Result<(), String> {
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| format!("encode finisher state: {e}"))?;
        write_private_atomic(&data_dir.join(STATE_FILE), &bytes)
    }

    pub fn get(&self, game_id: &str) -> Option<&FinisherClaim> {
        self.claims.iter().find(|c| c.game_id == game_id)
    }

    /// Loads, changes one game's claim and saves, under one lock.
    pub fn update_claim<R>(
        data_dir: &Path,
        game_id: &str,
        change: impl FnOnce(&mut Option<FinisherClaim>) -> R,
    ) -> Result<R, String> {
        let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut st = Self::load(data_dir);
        let idx = st.claims.iter().position(|c| c.game_id == game_id);
        let mut slot = idx.map(|i| st.claims[i].clone());
        let out = change(&mut slot);
        match (idx, slot) {
            (Some(i), Some(mut c)) => {
                c.updated_ms = crate::jobs::now_ms();
                st.claims[i] = c;
            }
            (Some(i), None) => {
                st.claims.remove(i);
            }
            (None, Some(mut c)) => {
                c.updated_ms = crate::jobs::now_ms();
                st.claims.push(c);
            }
            (None, None) => return Ok(out),
        }
        st.save(data_dir)?;
        Ok(out)
    }
}

/// The referee's names for its games, as last read from its list (`finisher/games.json`), so a
/// claim saved before the job reads the list again is named by the referee too (0.7.2).
const GAME_NAMES_FILE: &str = "games.json";
/// Most game names kept from the referee's lists (the newest list's always among them).
const MAX_REMEMBERED_GAMES: usize = 4 * MAX_FINISHER_GAMES;

/// Keeps the referee's name and title of each listed game, beside the names it gave before (a
/// short list just after a restart forgets no name, 0.7.2).
pub fn remember_game_names(data_dir: &Path, games: &[FinisherGame]) {
    let path = data_dir.join(FINISHER_DIR).join(GAME_NAMES_FILE);
    // The quote and a claim job may both write it: one at a time.
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut names = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    for g in games {
        names.insert(
            g.game_id.clone(),
            json!({ "name": g.name, "title": g.title }),
        );
    }
    // Kept small: games the newest list leaves out go first.
    let listed: std::collections::HashSet<&str> =
        games.iter().map(|g| g.game_id.as_str()).collect();
    let extra: Vec<String> = names
        .keys()
        .filter(|id| !listed.contains(id.as_str()))
        .cloned()
        .collect();
    let over = names.len().saturating_sub(MAX_REMEMBERED_GAMES);
    for id in extra.iter().take(over) {
        names.remove(id);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&Value::Object(names)) {
        let _ = write_private_atomic(&path, &bytes);
    }
}

/// Each remembered game's title (or name), by game id: what a sheet with no price calls the game
/// before its quote (0.7.2).
pub fn remembered_titles(data_dir: &Path) -> serde_json::Map<String, Value> {
    let Some(all) = std::fs::read_to_string(data_dir.join(FINISHER_DIR).join(GAME_NAMES_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
    else {
        return serde_json::Map::new();
    };
    all.iter()
        .filter_map(|(id, g)| {
            let title = clean_text(param_str(g, "title"), MAX_TEXT_CHARS);
            let shown = if title.is_empty() {
                clean_text(param_str(g, "name"), MAX_TEXT_CHARS)
            } else {
                title
            };
            (is_hex32(id) && !shown.is_empty()).then(|| (id.clone(), json!(shown)))
        })
        .take(MAX_REMEMBERED_GAMES)
        .collect()
}

/// The referee's `(name, title)` for a game, from the list it last gave.
pub fn remembered_game_name(data_dir: &Path, game_id: &str) -> Option<(String, String)> {
    let text = std::fs::read_to_string(data_dir.join(FINISHER_DIR).join(GAME_NAMES_FILE)).ok()?;
    let all: Value = serde_json::from_str(&text).ok()?;
    let g = all.get(game_id)?;
    Some((
        clean_text(param_str(g, "name"), MAX_TEXT_CHARS),
        clean_text(param_str(g, "title"), MAX_TEXT_CHARS),
    ))
}

pub fn game_dir(data_dir: &Path, game_id: &str) -> PathBuf {
    data_dir.join(FINISHER_DIR).join(game_id)
}

pub fn replay_path(data_dir: &Path, game_id: &str) -> PathBuf {
    game_dir(data_dir, game_id).join("replay.json")
}

pub fn upload_progress_path(data_dir: &Path, game_id: &str) -> PathBuf {
    game_dir(data_dir, game_id).join("upload-progress.json")
}

/// An earlier run whose run record was being stored, never confirmed, when `req` (another run of
/// the same game, naming the same root) is handed over (0.7.2). Its record may be on chain and
/// paid for already, so it is finished instead of a second record being paid for: any won run
/// of the game earns the copy. The same root means it passes the referee's root check as `req`
/// just did. Its run record must also still be on disk ([`stored_run_is`]).
pub fn finishes_earlier_upload(c: &FinisherClaim, req: &FinishRequest) -> bool {
    c.upload_started
        && c.replay_cid.is_empty()
        && !c.accepted()
        && !replay_is_spent(&c.last_code)
        && !c.replay_sha256.is_empty()
        && c.replay_sha256 != req.replay_sha256
        && !c.replay_root.is_empty()
        && c.replay_root == req.replay_root
}

/// Whether `finisher/<game_id>/replay.json` holds the run record `c` was saved for.
pub fn stored_run_is(data_dir: &Path, c: &FinisherClaim) -> bool {
    std::fs::read(replay_path(data_dir, &c.game_id))
        .is_ok_and(|bytes| hex::encode(Sha256::digest(&bytes)) == c.replay_sha256)
}

/// What a new hand-over of a run means for this game's saved claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// The referee already accepted a claim for this game: nothing new to do or pay.
    Accepted(FinisherClaim),
    /// The same run record was already refused for good: nothing is paid again.
    Spent(String),
    /// Go on: reuse the stored run record and/or the opened holding where they exist.
    Claim {
        reuse_replay: bool,
        reuse_holding: bool,
    },
}

/// Decides how a run handed over now relates to `saved`. A stored run record is reused when it
/// is for the same game root and the referee hasn't refused it for good (any won run of this
/// game earns the copy, so a new run never pays to be stored again); a holding is always kept.
pub fn plan_claim(saved: Option<&FinisherClaim>, req: &FinishRequest) -> Plan {
    let Some(c) = saved else {
        return Plan::Claim {
            reuse_replay: false,
            reuse_holding: false,
        };
    };
    if c.accepted() {
        return Plan::Accepted(c.clone());
    }
    let spent = replay_is_spent(&c.last_code);
    if spent && c.replay_sha256 == req.replay_sha256 {
        return Plan::Spent(refusal_words(&c.last_code, &c.message, None));
    }
    let reuse_replay =
        !spent && !c.replay_cid.is_empty() && root_key(&c.root) == root_key(&req.root);
    Plan::Claim {
        reuse_replay,
        reuse_holding: !c.holding.is_empty(),
    }
}

/// The claim to save when a run is handed over (approved) under `plan`.
pub fn claim_for(
    saved: Option<&FinisherClaim>,
    req: &FinishRequest,
    reuse_replay: bool,
) -> FinisherClaim {
    let mut c = saved.cloned().unwrap_or_default();
    // Whatever was paid for this game stays paid for, whichever run goes on (0.7.2).
    c.paid_earlier = anything_started(&c);
    c.game_id = req.game_id.clone();
    // The game's name is the referee's (set by the job from its list, or from the list the quote
    // read), never the asking app's words (0.7.2).
    c.lost_ms = 0;
    c.unreachable_ms = 0;
    if !reuse_replay {
        // The same run handed over again keeps what its upload already sent (0.7.2).
        let same_run =
            c.replay_sha256 == req.replay_sha256 && root_key(&c.root) == root_key(&req.root);
        c.root = req.root.clone();
        c.replay_root = req.replay_root.clone();
        c.replay_sha256 = req.replay_sha256.clone();
        c.replay_chars = req.replay_chars;
        c.replay_cid = String::new();
        if !same_run {
            c.upload_started = false;
        }
    } else if c.replay_root.is_empty() {
        c.replay_root = req.replay_root.clone();
    }
    c.last_code = String::new();
    c.message = String::new();
    c.submitted = false;
    c
}

/// About what the claim costs the room account: storing the run record (unless stored) and
/// opening the holding (unless open).
pub fn estimate_costs(replay_bytes: u64, reuse_replay: bool, holding_open: bool) -> (u128, u128) {
    let storage = if reuse_replay {
        0
    } else {
        STORE_OVERHEAD_ESTIMATE + STORE_PER_BYTE_ESTIMATE * u128::from(replay_bytes)
    };
    let holding = if holding_open { 0 } else { HOLDING_ESTIMATE };
    (storage, holding)
}

// ── The answer LNS Browser reads ─────────────────────────────────────────────

/// Answer states (0.7.2, agreed with LNS Browser). An `ok: true` answer is one of the first
/// four: once anything was spent or sent (the run record's upload started, the holding opened,
/// the referee asked), the claim is never reported as refused, so a retry from LNS Browser can't
/// pay for a second run record.
pub const STATE_WORKING: &str = "working";
pub const STATE_VERIFIED: &str = "verified";
pub const STATE_SENT: &str = "sent";
pub const STATE_LANDED: &str = "landed";
/// `ok: false`: nothing was started (a refusal before paying, too little LEZ, a run too long,
/// a game without Finisher NFTs).
pub const STATE_REFUSED: &str = "refused";
/// `ok: false`: the person cancelled; nothing was sent or paid.
pub const STATE_CANCELLED: &str = "cancelled";

/// The intent's answer object for LNS Browser: `{ok, state, message, replay_cid, number}`.
/// Every field but `ok` is a string (the copy number too, "" when not known).
pub fn answer(ok: bool, state: &str, message: &str, replay_cid: &str, number: u64) -> Value {
    json!({
        "ok": ok,
        "state": state,
        "message": message,
        "replay_cid": replay_cid,
        "number": if number > 0 { number.to_string() } else { String::new() }
    })
}

/// A refusal before anything was started.
pub fn refused_answer(message: &str) -> Value {
    answer(false, STATE_REFUSED, message, "", 0)
}

/// Whether anything was spent or sent for this claim: from then on it is `ok: true`.
pub fn anything_started(c: &FinisherClaim) -> bool {
    c.upload_started
        || c.paid_earlier
        || !c.replay_cid.is_empty()
        || c.holding_open
        || c.submitted
        || c.accepted()
}

/// Whether pressing Try again on this claim can work.
pub fn can_retry(c: &FinisherClaim) -> bool {
    !c.accepted()
        && !(replay_is_spent(&c.last_code))
        && c.last_code != "ALREADY_CLAIMED"
        && (c.replay_cid.is_empty() || retry_may_work(&c.last_code) || !c.submitted)
}

/// What a saved claim answers by itself, with no network (0.7.2): its own state and copy number
/// once the referee accepted it, "working" once anything was paid for this game, else None (a
/// game with nothing paid, which may be told to wait).
pub fn saved_answer(c: &FinisherClaim) -> Option<Value> {
    if c.accepted() {
        let words = accepted_words(&c.shown_title(), &c.state, Some(c.number));
        return Some(claim_answer(c, &words));
    }
    anything_started(c).then(|| claim_answer(c, &waiting_words(c)))
}

/// The words for a claim paid for in part that waits (asked while busy): it goes on
/// from Logos Pioneers → Collections, unless Try again can't work there (the referee refused
/// that run for good), when its own reason says what to do (0.7.2).
pub fn waiting_words(c: &FinisherClaim) -> String {
    if can_retry(c) || c.message.trim().is_empty() {
        LEFT_PAID_WORDS.to_owned()
    } else {
        c.message.clone()
    }
}

/// Words that say "Nothing was paid", for an answer once something was paid for the game's claim
/// (0.7.2): they speak of one step at most, so the sentence goes.
fn without_nothing_paid(words: &str) -> String {
    let mut out = words.to_owned();
    for said in ["Nothing was paid for it.", "Nothing was paid."] {
        out = out.replace(said, "");
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The answer for a saved claim, with `message` as its words: its own state once the referee
/// accepted, "working" once anything was started (a failure then says where to go on), else a
/// refusal.
pub fn claim_answer(c: &FinisherClaim, message: &str) -> Value {
    let number = c.number;
    if c.accepted() {
        return answer(true, &c.state, message, &c.replay_cid, number);
    }
    if anything_started(c) {
        let message = without_nothing_paid(message);
        let message = message.as_str();
        let words = if !can_retry(c) || message.contains("Logos Pioneers → Collections") {
            message.to_owned()
        } else if says_nothing_paid_twice(message) {
            // Said once (0.7.2).
            format!("{message} Go on from Logos Pioneers → Collections.")
        } else {
            format!("{message} Go on from Logos Pioneers → Collections: nothing is paid twice.")
        };
        return answer(true, STATE_WORKING, words.trim(), &c.replay_cid, number);
    }
    refused_answer(message)
}

/// Whether words already say that nothing is paid twice (or again).
fn says_nothing_paid_twice(words: &str) -> bool {
    words.contains("paid twice") || words.contains("paid for twice") || words.contains("paid again")
}

/// A saved claim as the app shows it. `answer` is what LNS Browser is told about this game while
/// Logos Pioneers is busy with another (null: nothing was paid for it).
pub fn claim_view(c: &FinisherClaim) -> Value {
    json!({
        "game_id": c.game_id,
        "title": c.shown_title(),
        "name": c.name,
        "config": c.config,
        "definition": c.definition,
        "collection_name": c.collection_name,
        "uri": c.uri,
        "replay_cid": c.replay_cid,
        "holding": c.holding,
        "holding_open": c.holding_open,
        "state": c.state,
        "number": c.number,
        "code": c.last_code,
        "message": c.message,
        "note": if c.state == "landed" { "" } else { c.note.as_str() },
        "can_retry": can_retry(c),
        // On its way, but the referee no longer has it (sent again) or didn't answer the last
        // check (0.7.2).
        "lost": c.accepted() && c.lost_ms > 0,
        "unreachable": c.accepted() && c.unreachable_ms > 0,
        "answer": saved_answer(c),
        "updated_ms": c.updated_ms
    })
}
