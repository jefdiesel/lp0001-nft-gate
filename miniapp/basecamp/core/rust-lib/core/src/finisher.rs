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
//!
//! Completion NFTs (0.8.1): a game may also list a Completion collection (mint v4), whose copies
//! the referee prints only for a run with no Continue, with a note about the run. Which NFT a
//! claim is for is the collection its holding is opened for; the claim saves it (`completion`).
//! One run earns one NFT.
//!
//! Game NFTs with labelled rows (0.9.0, first user: Parallel Shelf's darts): a game's row may
//! name, beside its plain `collection`/`config` (kept for 0.8.x), a `finisher` collection that
//! 0.9 claims into instead, under mint v3 or v4. A mint v4 copy's note (v2) carries `rows`, a
//! label and a value each, that the app shows as they are. `min_pioneers` names the first
//! Logos Pioneers that may claim a game's NFT.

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
/// its piece) and opening a holding. They cover the fee each transaction reserves, not only what
/// it pays: since 0.8.2 the helper refuses before the first send unless the account holds the
/// reserve of every send at its fixed limit (helper 0.3.3, `network.rs` there), at the base fees
/// of the moment. At 25 LEZ a gas (base fees were 8 on 2026-12-26, 13 to 17 on 2026-12-24):
/// - a holding reserves 62,500 gas and at most 1,233 bytes: 1,593,325;
/// - a manifest reserves 17,500 gas and at most 1,607 bytes, a piece 7,600 + 2,350 a KiB (one
///   KiB more for rounding) and its bytes plus 1,245: 757,550 plus about 82 a byte of the piece;
/// - a piece is the run record in zstd: Santa Run's 16,815-byte run took 2,535 bytes (6.6 times
///   smaller). 24 a byte of run record covers a record that compresses at least 3.4 times; one
///   that compresses less may be refused by the helper's own check, before anything is sent.
pub const STORE_OVERHEAD_ESTIMATE: u128 = 760_000;
pub const STORE_PER_BYTE_ESTIMATE: u128 = 24;
pub const HOLDING_ESTIMATE: u128 = 1_600_000;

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

/// The Logos Pioneers release this core ships in: the app's `metadata.json` version (a test keeps
/// them the same). A game whose `min_pioneers` is newer isn't offered for claims (0.9.0).
pub const PIONEERS_APP_VERSION: &str = "0.9.0";
/// A game that needs a newer Logos Pioneers (`min_pioneers`): on the sheet and in Collections.
pub const UPDATE_TO_CLAIM_WORDS: &str = "Update Logos Pioneers to claim this game's NFT.";

/// A version as the referee writes `min_pioneers`: three whole numbers of 1 to 3 digits each
/// ("0.9.0"). Anything else is None, and such a `min_pioneers` is ignored.
pub fn parse_app_version(raw: &str) -> Option<(u32, u32, u32)> {
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut n = [0u32; 3];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || p.len() > 3 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        n[i] = p.parse().ok()?;
    }
    Some((n[0], n[1], n[2]))
}

/// Whether `min` (a `min_pioneers`) names a newer release than `app`. An unreadable `min` asks
/// for nothing.
pub fn needs_newer_app(min: &str, app: &str) -> bool {
    match (parse_app_version(min.trim()), parse_app_version(app)) {
        (Some(min), Some(app)) => min > app,
        _ => false,
    }
}

/// The NFT's name in every sentence: "Finisher" (mint v3) or "Completion" (mint v4, 0.8.1).
pub fn nft_word(completion: bool) -> &'static str {
    if completion {
        "Completion"
    } else {
        "Finisher"
    }
}

fn landed_words(title: &str, number: u64, completion: bool) -> String {
    let what = nft_word(completion);
    if number > 0 {
        format!("Your {what} NFT #{number} for {title} is in Logos Pioneers → Collections.")
    } else {
        format!("Your {what} NFT for {title} is in Logos Pioneers → Collections.")
    }
}

/// What the person reads once the referee has accepted (or printed) the claim.
pub fn accepted_words(title: &str, state: &str, number: Option<u64>, completion: bool) -> String {
    let n = number.filter(|n| *n > 0);
    if state == "landed" {
        return landed_words(title, n.unwrap_or(0), completion);
    }
    let what = nft_word(completion);
    match n {
        Some(n) => {
            format!(
                "Verified. Your {what} NFT #{n} is on its way: see Logos Pioneers → Collections."
            )
        }
        None => {
            format!("Verified. Your {what} NFT is on its way: see Logos Pioneers → Collections.")
        }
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

/// The referee found Continue in a run sent for a Completion NFT (0.8.1: Logos Pioneers checks
/// the run first, so this should not come back). Nothing more is paid; the holding stays for a
/// run without Continue.
pub const USED_CONTINUE_WORDS: &str = "The referee found that this run used Continue, so it can't earn the Completion NFT. Nothing more was paid, and your stored run record is kept. Finish the game again without Continue, starting again from level 1 when your lives run out, and claim from its finish screen: your NFT holding is kept, so it isn't paid for again.";

/// One plain sentence for each referee error code. `number` is the copy already held, if known;
/// `completion`: the claim is for the Completion NFT (0.8.1), else the Finisher NFT.
pub fn refusal_words(code: &str, message: &str, number: Option<u64>, completion: bool) -> String {
    let what = nft_word(completion);
    match code {
        "ALREADY_CLAIMED" => match number.or_else(|| number_in(message)) {
            Some(n) => format!("You already claimed this game's {what} NFT (#{n})."),
            None => format!("You already claimed this game's {what} NFT."),
        },
        "NOT_WON" => format!("The referee replayed your run and it did not finish the game, so it can't earn a {what} NFT. Finish the whole game in LNS Browser and claim again."),
        "REPLAY_REFUSED" => "The referee could not use this run record. Play the game again in LNS Browser, finish it, and claim from the finish screen.".to_owned(),
        "REPLAY_USED" if completion => "This run was already used for an NFT. Finish the game again for a new run.".to_owned(),
        "REPLAY_USED" => "This run was already used for a Finisher NFT. Finish the game again for a new run.".to_owned(),
        "USED_CONTINUE" => USED_CONTINUE_WORDS.to_owned(),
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

/// Codes after which this run record can never earn a copy (a new run is needed). USED_CONTINUE
/// (0.8.1) comes only for a Completion claim, whose holding then waits for a run without Continue.
pub fn replay_is_spent(code: &str) -> bool {
    matches!(
        code,
        "NOT_WON" | "REPLAY_REFUSED" | "REPLAY_USED" | "NOT_ALLOWED_GAME" | "USED_CONTINUE"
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
    /// No step of the run used Continue ([`run_has_no_continue`]): only such a run can earn a
    /// Completion NFT (0.8.1).
    pub clean_run: bool,
}

/// The `runs` marker for Continue: 512 "continue in this level", acted on only at game over. The
/// referee refuses a Completion NFT when a Continue it acted on comes after the latest start over
/// from level 1 (1024): a start over is clean. Which markers took effect shows only by replaying
/// the run, so here any 512 at all counts as Continue, and a 1024 never clears one: a run called
/// clean here is clean for the referee too.
pub const CONTINUE_MARKERS: u64 = 512;

/// Whether a run record's `runs` show no Continue: every entry is `[input, count]` with a whole
/// input of 0 to 2047 (JSON `514.0` is 514, as the referee reads it), and no input carries a
/// [`CONTINUE_MARKERS`] bit. A list it can't read counts as one with Continue: such a run can
/// still earn the Finisher NFT, and the referee refuses it whole if it is malformed.
pub fn run_has_no_continue(run: &Value) -> bool {
    let Some(runs) = run.get("runs").and_then(Value::as_array) else {
        return false;
    };
    if runs.is_empty() {
        return false;
    }
    runs.iter().all(|entry| {
        let Some(pair) = entry.as_array().filter(|p| p.len() == 2) else {
            return false;
        };
        let input = match pair[0].as_u64() {
            Some(n) => n,
            None => match pair[0].as_f64() {
                Some(f) if f.is_finite() && f >= 0.0 && f.fract() == 0.0 && f <= 2047.0 => f as u64,
                _ => return false,
            },
        };
        input <= 2047 && input & CONTINUE_MARKERS == 0
    })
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
        clean_run: run_has_no_continue(&run),
    })
}

/// Whether the run record text `replay` shows no Continue (an unreadable one counts as one with).
pub fn replay_text_has_no_continue(replay: &str) -> bool {
    serde_json::from_str::<Value>(replay)
        .ok()
        .is_some_and(|run| run_has_no_continue(&run))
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
    /// The game's Completion collection (mint v4, 0.8.1), when the referee lists one under the
    /// network's mint v4 program: printed only for a run with no Continue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion: Option<CompletionGame>,
    /// The Finisher collection 0.9 claims into (`finisher` on its row, 0.9.0), when the referee
    /// lists one beside the plain `collection`/`config`, which stay for 0.8.x. Checked on chain
    /// under mint v3 or v4; when it doesn't pass, the plain one counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finisher: Option<FinisherTarget>,
    /// The first Logos Pioneers that may claim this game's NFT ("" = any; 0.9.0).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub min_pioneers: String,
}

/// The `finisher` object on a game's row (0.9.0): the collection 0.9 claims into. The
/// referee's `mint_program` beside it is not read: the chain says which program holds it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FinisherTarget {
    /// Its NFT definition.
    pub collection: String,
    /// Its config (mint v3 or v4).
    pub config: String,
}

/// A game's Completion collection as the referee lists it (`completion` on its row, 0.8.1).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompletionGame {
    /// Its NFT definition.
    pub collection: String,
    /// Its mint v4 config.
    pub config: String,
    /// The referee's name for its rule ("three-lives"), informational.
    #[serde(default)]
    pub rule: String,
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

    /// The Finisher collection as listed, before the chain check: the `finisher` one when the row
    /// gives one (0.9.0), else the plain one. What a landed Finisher claim is compared with.
    pub fn listed_finisher(&self) -> &str {
        self.finisher
            .as_ref()
            .map_or(self.collection.as_str(), |f| f.collection.as_str())
    }

    /// The collection the game lists now for its Completion (`completion`) or Finisher NFT.
    pub fn listed_collection(&self, completion: bool) -> Option<&str> {
        if completion {
            self.completion.as_ref().map(|c| c.collection.as_str())
        } else {
            Some(self.listed_finisher())
        }
    }

    /// Whether this game's NFT needs a newer Logos Pioneers (`min_pioneers`, 0.9.0).
    pub fn needs_newer_app(&self) -> bool {
        needs_newer_app(&self.min_pioneers, PIONEERS_APP_VERSION)
    }
}

/// A row's `finisher` object (0.9.0): its two ids parse, differ, and share none with the plain
/// pair (a different collection has a different config). Anything else is None: the plain
/// collection counts.
pub fn parse_finisher_target(row: &Value, plain: (&str, &str)) -> Option<FinisherTarget> {
    let f = row.get("finisher").filter(|f| f.is_object())?;
    let collection = parse_account_b58(param_str(f, "collection")).ok()?;
    let config = parse_account_b58(param_str(f, "config")).ok()?;
    let (plain_collection, plain_config) = plain;
    let ids = [collection.as_str(), config.as_str()];
    if collection == config || ids.contains(&plain_collection) || ids.contains(&plain_config) {
        return None;
    }
    Some(FinisherTarget { collection, config })
}

fn u64_field(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .unwrap_or(0)
}

/// A row's `completion` object (0.8.1), kept only when its `mint_program` is the network's mint
/// v4 program (`mint_v4`, empty: none is) and its two ids parse and are not the Finisher's own.
/// Anything else leaves the game a plain Finisher game.
pub fn parse_completion(
    row: &Value,
    mint_v4: &str,
    finisher: (&str, &str),
) -> Option<CompletionGame> {
    let c = row.get("completion").filter(|c| c.is_object())?;
    let want = parse_account_b58(mint_v4).ok()?;
    let program = parse_account_b58(param_str(c, "mint_program")).ok()?;
    if program != want {
        return None;
    }
    let collection = parse_account_b58(param_str(c, "collection")).ok()?;
    let config = parse_account_b58(param_str(c, "config")).ok()?;
    let (fin_collection, fin_config) = finisher;
    let ids = [collection.as_str(), config.as_str()];
    if collection == config || ids.contains(&fin_collection) || ids.contains(&fin_config) {
        return None;
    }
    Some(CompletionGame {
        collection,
        config,
        rule: clean_text(param_str(c, "rule"), 32),
    })
}

/// The well-formed entries of a `GET /finisher/games` answer (untrusted: each collection is
/// still checked on chain before it is shown). `mint_v4` is the network's mint v4 program: a
/// row's `completion` is read only under it ([`parse_completion`]).
pub fn parse_games(body: &Value, mint_v4: &str) -> Vec<FinisherGame> {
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
        let completion = parse_completion(g, mint_v4, (&collection, &config));
        // A `finisher` collection that is also the Completion one is no Finisher collection.
        let finisher = parse_finisher_target(g, (&collection, &config)).filter(|f| {
            completion.as_ref().is_none_or(|c| {
                let ids = [c.collection.as_str(), c.config.as_str()];
                !ids.contains(&f.collection.as_str()) && !ids.contains(&f.config.as_str())
            })
        });
        // Read only as "0.9.0"-like text; anything else asks for no newer app.
        let min_pioneers = g
            .get("min_pioneers")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| parse_app_version(v).is_some())
            .unwrap_or_default()
            .to_owned();
        out.push(FinisherGame {
            game_id,
            name: clean_text(param_str(g, "name"), MAX_TEXT_CHARS),
            title: clean_text(param_str(g, "title"), MAX_TEXT_CHARS),
            roots,
            collection,
            config,
            minted: u64_field(&g["minted"]),
            completion,
            finisher,
            min_pioneers,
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
/// caller treats as "no Finisher games". `mint_v4`: see [`parse_games`].
pub fn get_games(base_url: &str, mint_v4: &str) -> Result<Vec<FinisherGame>, String> {
    let url = route(base_url, "/finisher/games")?;
    let resp = agent(GAMES_TIMEOUT).get(&url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("HTTP {code}"),
        ureq::Error::Transport(t) => t.to_string(),
    })?;
    let body: Value = resp
        .into_json()
        .map_err(|_| "unreadable games list".to_owned())?;
    Ok(parse_games(&body, mint_v4))
}

// ── The referee's list of printed copies (0.8.1) ──────────────────────────────

/// Most copies one `GET /finisher/copies` answer may list: a longer list is not read at all.
pub const MAX_LISTED_COPIES: usize = 1_000;
/// Most copies a list may say were printed.
pub const MAX_PRINTED: u64 = 1_000_000_000;

pub const COPIES_BAD_GAME_WORDS: &str =
    "This collection names no valid game, so its printed copies can't be listed.";
pub const COPIES_UNREACHABLE_WORDS: &str = "The referee's list of printed copies couldn't be reached just now. Check your connection and press Refresh.";
pub const COPIES_UNREADABLE_WORDS: &str = "The referee's list of printed copies couldn't be read. Press Refresh to try again in a minute.";
/// Highest block a list may say a copy was printed in (a sane cap: the testnet is near 32,000).
pub const MAX_LISTED_BLOCK: u64 = 1_000_000_000_000;

/// One printed copy as the referee lists it, checked with the note's own rules: a Completion copy
/// (list version 1) or a game NFT with labelled rows (list version 2, 0.9.0).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrintedCopy {
    pub number: u64,
    /// The account it was printed to (it may have changed hands since).
    pub holding: String,
    pub character: String,
    pub picture: String,
    pub score: u64,
    pub time_ms: u64,
    pub lives_lost: u64,
    /// The optional traits it lists (collections.rs `NOTE_TRAITS`), as plain text.
    pub traits: Vec<(&'static str, String)>,
    /// Version 2: its labelled rows (collections.rs `note_rows`), at least one.
    pub rows: Vec<(String, String)>,
    /// The block the referee saw it printed in (0: not given, or not a block; 0.9.0).
    pub block: u64,
}

/// A game's printed Completion copies, from the referee's list (untrusted).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintedCopies {
    /// The Completion collection's NFT definition.
    pub collection: String,
    pub printed: u64,
    pub copies: Vec<PrintedCopy>,
    /// Entries left out because they failed a check (or repeat a number or holding).
    pub dropped: usize,
}

impl PrintedCopy {
    /// What the app shows: every number as a string, the time as m:ss.cc. A copy with rows
    /// (0.9.0) shows its number, holding and rows; `block` is there when the list gave one.
    pub fn view(&self) -> Value {
        let mut view = if self.rows.is_empty() {
            self.v1_view()
        } else {
            json!({
                "number": self.number.to_string(),
                "holding": self.holding,
                "rows": crate::collections::rows_view(&self.rows)
            })
        };
        if self.block > 0 {
            view["block"] = json!(self.block.to_string());
        }
        view
    }

    fn v1_view(&self) -> Value {
        let mut view = json!({
            "number": self.number.to_string(),
            "holding": self.holding,
            "character": self.character,
            "picture": self.picture,
            "score": self.score.to_string(),
            "time": crate::collections::run_time_words(self.time_ms),
            "time_ms": self.time_ms.to_string(),
            "lives_lost": self.lives_lost.to_string()
        });
        crate::collections::insert_traits(&mut view, &self.traits);
        view
    }
}

/// A bare base58 id of 32 to 44 characters that is 32 bytes (no `Public/`, no spaces).
fn bare_b58_id(v: &Value) -> Option<String> {
    let s = v.as_str()?;
    let base58 = |b: u8| b.is_ascii_alphanumeric() && !matches!(b, b'0' | b'O' | b'I' | b'l');
    if !(32..=44).contains(&s.len()) || !s.bytes().all(base58) {
        return None;
    }
    parse_account_b58(s).ok()
}

/// A list entry's `block` (0.9.0): a whole number from 1 to [`MAX_LISTED_BLOCK`]; anything else
/// is 0 (the entry still counts).
fn listed_block(c: &Value) -> u64 {
    c.get("block")
        .and_then(Value::as_u64)
        .filter(|b| (1..=MAX_LISTED_BLOCK).contains(b))
        .unwrap_or(0)
}

fn printed_copy(c: &Value, printed: u64, version: u64) -> Option<PrintedCopy> {
    use crate::collections::{
        note_cid, note_number, note_text, NOTE_MAX_CHARACTER_CHARS, NOTE_MAX_LIVES, NOTE_MAX_SCORE,
        NOTE_MAX_TIME_MS,
    };
    let number = c
        .get("number")?
        .as_u64()
        .filter(|n| (1..=printed).contains(n))?;
    let holding = bare_b58_id(c.get("holding")?)?;
    let block = listed_block(c);
    if version == 2 {
        // A game NFT with labelled rows: an entry with no row that reads is left out.
        let rows = crate::collections::note_rows(c.get("rows")?);
        if rows.is_empty() {
            return None;
        }
        return Some(PrintedCopy {
            number,
            holding,
            rows,
            block,
            ..Default::default()
        });
    }
    Some(PrintedCopy {
        number,
        holding,
        character: note_text(c.get("character")?, NOTE_MAX_CHARACTER_CHARS)?,
        picture: note_cid(c.get("picture")?)?,
        score: note_number(c.get("score")?, NOTE_MAX_SCORE)?,
        time_ms: note_number(c.get("time_ms")?, NOTE_MAX_TIME_MS)?,
        lives_lost: note_number(c.get("lives_lost")?, NOTE_MAX_LIVES)?,
        traits: crate::collections::note_traits(c.as_object()?),
        rows: Vec::new(),
        block,
    })
}

/// Reads a `GET /finisher/copies?game=…` answer for `game_id` (32 lowercase hex). The list as a
/// whole must be version 1 of a Completion collection, or version 2 of a Finisher collection
/// whose copies have labelled rows (0.9.0), for that game, with at most [`MAX_PRINTED`] printed
/// and [`MAX_LISTED_COPIES`] listed; otherwise it is not read at all. Each copy is checked as a
/// note is (version 1: character, picture, score, time, lives lost; version 2: its rows) and its
/// number must be 1 to `printed`; a copy that fails, or repeats a number or holding, is left out
/// and counted in `dropped`. A copy's `block` is read when it is a block number (both versions).
pub fn parse_copies(body: &Value, game_id: &str) -> Result<PrintedCopies, String> {
    let o = body.as_object().ok_or("not an object")?;
    let version = o.get("version").and_then(Value::as_u64);
    let nft = o.get("nft").and_then(Value::as_str);
    let version = match (version, nft) {
        (Some(1), Some("completion")) => 1,
        (Some(2), Some("finisher")) => 2,
        (Some(1 | 2), _) => return Err("not a list this app reads".to_owned()),
        _ => return Err("unknown version".to_owned()),
    };
    if o.get("game").and_then(Value::as_str) != Some(game_id) {
        return Err("another game".to_owned());
    }
    let collection = o
        .get("collection")
        .and_then(bare_b58_id)
        .ok_or("bad collection")?;
    let printed = o
        .get("printed")
        .and_then(Value::as_u64)
        .filter(|p| *p <= MAX_PRINTED)
        .ok_or("bad printed count")?;
    let list = o
        .get("copies")
        .and_then(Value::as_array)
        .ok_or("no copies list")?;
    if list.len() > MAX_LISTED_COPIES {
        return Err("too many copies".to_owned());
    }
    let mut copies: Vec<PrintedCopy> = Vec::new();
    let mut dropped = 0;
    for c in list {
        match printed_copy(c, printed, version) {
            Some(p)
                if !copies
                    .iter()
                    .any(|o| o.number == p.number || o.holding == p.holding) =>
            {
                copies.push(p)
            }
            _ => dropped += 1,
        }
    }
    Ok(PrintedCopies {
        collection,
        printed,
        copies,
        dropped,
    })
}

/// The `finisher` op `copies` (args `{game_id}`): `GET <faucet>/finisher/copies?game=<id>`, read
/// with [`parse_copies`]. Answers `{ok: true, game_id, collection, printed, copies, dropped}`
/// (numbers as strings), `{ok: true, copies: [], none: true}` when the referee lists none for
/// the game (404), or `{ok: false, message}` in plain words.
pub fn copies_answer(base_url: &str, args: &Value) -> Value {
    copies_answer_for(None, base_url, args)
}

/// [`copies_answer`]; with `data_dir`, a held copy of the listed collection printed to a listed
/// holding takes the list's `block` when it has none and the chain can't give it (0.9.0).
pub fn copies_answer_for(data_dir: Option<&Path>, base_url: &str, args: &Value) -> Value {
    let game_id = param_str(args, "game_id").trim().to_ascii_lowercase();
    if !is_hex32(&game_id) {
        return json!({ "ok": false, "message": COPIES_BAD_GAME_WORDS });
    }
    let url = match route(base_url, &format!("/finisher/copies?game={game_id}")) {
        Ok(u) => u,
        Err(e) => return json!({ "ok": false, "message": e }),
    };
    let text = match agent(GAMES_TIMEOUT).get(&url).call() {
        Ok(resp) => resp.into_string().ok(),
        Err(ureq::Error::Status(404, _)) => {
            return json!({ "ok": true, "game_id": game_id, "copies": [], "none": true })
        }
        Err(_) => return json!({ "ok": false, "message": COPIES_UNREACHABLE_WORDS }),
    };
    let parsed = text
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|body| parse_copies(&body, &game_id).ok());
    if let (Some(dir), Some(list)) = (data_dir, parsed.as_ref()) {
        crate::collections::fill_blocks_from_list(dir, &list.collection, &list.copies);
    }
    match parsed {
        Some(list) => json!({
            "ok": true,
            "game_id": game_id,
            "collection": list.collection,
            "printed": list.printed.to_string(),
            "copies": list.copies.iter().map(PrintedCopy::view).collect::<Vec<_>>(),
            "dropped": list.dropped.to_string()
        }),
        None => json!({ "ok": false, "message": COPIES_UNREADABLE_WORDS }),
    }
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
    /// The claim is for the game's Completion NFT (mint v4, 0.8.1); false: its Finisher NFT, as
    /// every claim saved before 0.8.1.
    #[serde(default)]
    pub completion: bool,
    /// Whether the run record saved for this claim shows no Continue (0.8.1); None: not checked
    /// (saved before 0.8.1), then read from its file when it matters.
    #[serde(default)]
    pub clean_run: Option<bool>,
    /// Runs (SHA-256 of their run records) that already earned this game an NFT here, kept when
    /// a Completion claim takes the place of a landed Finisher one (0.8.1): never claimed again.
    #[serde(default)]
    pub earned_runs: Vec<String>,
    /// The mint program its collection's config is under, as checked on chain (0.9.0: a
    /// Finisher collection may be mint v3 or v4). "": as before 0.9.0, mint v4 for a Completion
    /// claim and mint v3 for a Finisher one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mint_program: String,
}

/// Most runs kept in [`FinisherClaim::earned_runs`].
const MAX_EARNED_RUNS: usize = 16;

impl FinisherClaim {
    pub fn accepted(&self) -> bool {
        matches!(self.state.as_str(), "verified" | "sent" | "landed")
    }

    /// "Finisher" or "Completion".
    pub fn nft_word(&self) -> &'static str {
        nft_word(self.completion)
    }

    /// Whether the run `sha256` earned this game an NFT here already, or is this accepted
    /// claim's own run (0.8.1: one run earns one NFT).
    pub fn earned(&self, sha256: &str) -> bool {
        !sha256.is_empty()
            && (self.earned_runs.iter().any(|r| r == sha256)
                || (self.accepted() && self.replay_sha256 == sha256))
    }

    /// Whether its holding is bound to its collection: opened for it, or a send opening it may
    /// have gone out. From then on the claim's NFT can't change (0.8.1).
    pub fn holding_bound(&self) -> bool {
        !self.holding.is_empty() && (self.holding_open || self.holding_maybe_sent || self.submitted)
    }

    /// The mint program of its collection: as checked (0.9.0), else v4 for a Completion claim
    /// and v3 for a Finisher one (claims saved before 0.9.0).
    pub fn mint_program<'a>(&'a self, mint_v3: &'a str, mint_v4: &'a str) -> &'a str {
        if !self.mint_program.trim().is_empty() {
            self.mint_program.trim()
        } else if self.completion {
            mint_v4.trim()
        } else {
            mint_v3.trim()
        }
    }

    /// A claim not accepted yet whose holding is bound to another collection than `listed`, the
    /// one the game lists now for its NFT (0.9.0: darts' Finisher NFT moved to mint v4). Its run
    /// record is kept; a new holding is opened for the listed collection.
    pub fn holding_moved(&self, listed: &str) -> bool {
        let had = self.definition.trim();
        !self.accepted()
            && self.holding_bound()
            && !had.is_empty()
            && !listed.trim().is_empty()
            && listed.trim() != had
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
        // The Completion collection too (0.8.2), and the Finisher one (0.9.0): a claim start
        // decides from them whether a landed NFT is still this game's ([`nft_moved`]).
        let completion = g.completion.as_ref().map_or("", |c| c.collection.as_str());
        names.insert(
            g.game_id.clone(),
            json!({
                "name": g.name,
                "title": g.title,
                "completion": completion,
                "finisher": g.listed_finisher()
            }),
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
/// The Completion collection (NFT definition) the referee's list last gave `game_id`, if any.
pub fn remembered_completion(data_dir: &Path, game_id: &str) -> Option<String> {
    remembered_collection(data_dir, game_id, true)
}

/// The collection (NFT definition) the referee's list last gave `game_id` for its Completion
/// (`completion`) or Finisher NFT (0.9.0; a list remembered before 0.9.0 gives no Finisher one).
pub fn remembered_collection(data_dir: &Path, game_id: &str, completion: bool) -> Option<String> {
    let all = std::fs::read_to_string(data_dir.join(FINISHER_DIR).join(GAME_NAMES_FILE)).ok()?;
    let all: Value = serde_json::from_str(&all).ok()?;
    let key = if completion { "completion" } else { "finisher" };
    let def = all.get(game_id)?.get(key)?.as_str()?.trim();
    (!def.is_empty() && def.len() <= MAX_ROOT_CHARS).then(|| def.to_owned())
}

/// A landed NFT of a collection that is no longer the game's collection for that NFT. `listed`
/// is the collection the referee lists now (its Completion one for a Completion claim, else its
/// Finisher one). Its copy stays in Your copies, but it doesn't stand for the game's NFT any
/// more: a new run may claim the one listed now, once. 0.8.2: Santa Run's Completion NFT moved
/// to a new collection; 0.9.0: darts' Finisher NFT moved to one under mint v4.
pub fn nft_moved(c: &FinisherClaim, listed: Option<&str>) -> bool {
    let had = c.definition.trim();
    c.state == STATE_LANDED
        && !had.is_empty()
        && listed
            .map(str::trim)
            .is_some_and(|now| !now.is_empty() && now != had)
}

/// [`nft_moved`] for a landed Completion claim only (0.8.2).
pub fn completion_moved(c: &FinisherClaim, listed: Option<&str>) -> bool {
    c.completion && nft_moved(c, listed)
}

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

/// Whether the run record saved for `c` shows no Continue (0.8.1): as saved, else (a claim saved
/// before 0.8.1) read from its file when that is still this claim's run. Unknown: it may have.
pub fn stored_run_clean(data_dir: &Path, c: &FinisherClaim) -> bool {
    if let Some(clean) = c.clean_run {
        return clean;
    }
    std::fs::read(replay_path(data_dir, &c.game_id))
        .ok()
        .filter(|bytes| hex::encode(Sha256::digest(bytes)) == c.replay_sha256)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .is_some_and(|text| replay_text_has_no_continue(&text))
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
        return Plan::Spent(refusal_words(&c.last_code, &c.message, None, c.completion));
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
        c.clean_run = Some(req.clean_run);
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

/// What a claim likely pays (0.7.0 core): the cycles and bytes its sends were measured to use
/// (2026-12-26, `client/src/network.rs`), at the chain's base fees now. The estimate above is
/// what the sends reserve ("at most"); a claim is charged only what it uses, about a fifth.
/// - a piece: 5,050 cycles + 1,562 a KiB of the piece, and its bytes + 45 + 440;
/// - a manifest: 8,211 cycles, and 407 + 440 bytes;
/// - opening a holding: 41,488 cycles, and 33 + 751 bytes.
///
/// The piece is the run record in zstd; a sixth of the record's size covers Santa Run's (6.6
/// times smaller). Santa Run at base fees of 8: about 515,000 (paid: 504,000 to 513,000).
pub const PIECE_CYCLES_BASE: u128 = 5_050;
pub const PIECE_CYCLES_PER_KIB: u128 = 1_562;
pub const PIECE_EXTRA_BYTES: u128 = 45 + 440;
pub const MANIFEST_CYCLES: u128 = 8_211;
pub const MANIFEST_BYTES: u128 = 407 + 440;
pub const HOLDING_CYCLES: u128 = 41_488;
pub const HOLDING_BYTES: u128 = 33 + 751;
pub const RUN_RECORD_SQUEEZE: u64 = 6;

/// About what the claim likely pays at base fees `exec` (a cycle) and `stor` (a byte), as
/// (storage, holding), for the same parts as [`estimate_costs`].
pub fn likely_costs(
    replay_bytes: u64,
    reuse_replay: bool,
    holding_open: bool,
    exec: u64,
    stor: u64,
) -> (u128, u128) {
    let (exec, stor) = (u128::from(exec), u128::from(stor));
    let storage = if reuse_replay {
        0
    } else {
        let piece = u128::from(replay_bytes.div_ceil(RUN_RECORD_SQUEEZE).max(1));
        let kib = piece.div_ceil(1024);
        (PIECE_CYCLES_BASE + PIECE_CYCLES_PER_KIB * kib + MANIFEST_CYCLES) * exec
            + (piece + PIECE_EXTRA_BYTES + MANIFEST_BYTES) * stor
    };
    let holding = if holding_open {
        0
    } else {
        HOLDING_CYCLES * exec + HOLDING_BYTES * stor
    };
    (storage, holding)
}

// ── Which NFT a run is claimed for (0.8.1) ──────────────────────────────────

/// A run with Continue handed over while this game's claim for the Completion NFT waits with its
/// holding opened (or maybe opened) for it: it can't go with that claim.
pub const CONTINUE_WAITS_WORDS: &str = "This run used Continue, so it can't go on with your claim for this game's Completion NFT. Finish without Continue, starting again from level 1 when your lives run out, and claim from the finish screen: your NFT holding is kept, so it isn't paid for again.";
/// A claim for the Completion NFT whose game the referee's list no longer shows with one.
pub const COMPLETION_NOT_LISTED_WORDS: &str = "The referee's list doesn't show this game's Completion NFT just now. Press Try again in Logos Pioneers → Collections in a few minutes: your run is kept.";
/// A run that already earned this game an NFT here (one run earns one NFT).
pub const RUN_EARNED_WORDS: &str =
    "This run already earned this game's Finisher NFT. Finish the game again for a new run.";
/// What was approved on the sheet no longer fits when the claim starts (nothing was paid).
pub const CLAIM_CHANGED_WORDS: &str = "This claim changed while the sheet was open, so nothing was claimed or paid. Press claim again on the game's finish screen in LNS Browser.";
/// Completion NFTs need the network's mint v4 program.
pub const COMPLETION_OFF_WORDS: &str = "Completion NFTs aren't on this network yet.";

/// Why the sheet offers the NFT it does (`reason` in the quote; the app has the words).
pub const REASON_NONE: &str = "";
/// No Continue: the Completion NFT.
pub const REASON_COMPLETION: &str = "completion";
/// This run used Continue: the Finisher NFT.
pub const REASON_CONTINUE: &str = "continue";
/// The game's Finisher NFT is held already, and this run used no Continue: the Completion NFT.
pub const REASON_UPGRADE: &str = "upgrade";
/// This run used no Continue, but the game's Finisher claim is already under way with its
/// holding: it goes on with that claim.
pub const REASON_EARLIER_FINISHER: &str = "earlier_finisher";
/// An earlier run of this game is stored already and goes on; it isn't one without Continue (or
/// wasn't checked), so the claim is for the Finisher NFT.
pub const REASON_STORED_EARLIER: &str = "stored_earlier";
/// This run used Continue, but an earlier run without it is stored already and goes on for the
/// Completion NFT.
pub const REASON_EARLIER_CLEAN: &str = "earlier_clean";
/// The game's Finisher NFT moved to a new collection (0.9.0): you hold one of the earlier
/// collection, and this run may claim the one listed now.
pub const REASON_MOVED: &str = "moved";
/// The claim's NFT holding was opened for the game's earlier collection (0.9.0): a new one is
/// opened for the collection listed now, and the stored run record is kept.
pub const REASON_NEW_HOLDING: &str = "new_holding";
/// The same, for a run other than the one whose record is stored (0.9.0): its record is stored
/// and paid for as usual, so the sheet doesn't say it is kept.
pub const REASON_NEW_HOLDING_NEW_RUN: &str = "new_holding_new_run";

/// What a claim whose holding was opened for the game's earlier collection says when it goes on
/// with a new holding (0.9.0).
pub const NEW_HOLDING_WORDS: &str = "This game's NFT moved to a new collection, so Logos Pioneers opens a new NFT holding for it. Your stored run record is kept, so it isn't paid for again.";
/// [`NEW_HOLDING_WORDS`] without the stored-record sentence: for a new run, and as the claim's
/// step line (true either way).
pub const NEW_HOLDING_NEW_RUN_WORDS: &str =
    "This game's NFT moved to a new collection, so Logos Pioneers opens a new NFT holding for it.";

/// Which NFT a run handed over now is claimed for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KindChoice {
    /// The saved claim answers by itself (on its way, or landed): nothing new.
    Already,
    /// Claim it for the Completion NFT (`completion`) or the Finisher NFT. `fresh`: a new claim
    /// takes the place of the game's landed Finisher one (its run is kept in `earned_runs`).
    Claim {
        completion: bool,
        reason: &'static str,
        fresh: bool,
    },
    /// Refused before anything is paid: one plain sentence.
    Refuse(String),
}

/// Decides which NFT `req` is claimed for, before anything is paid (0.8.1). `has_completion`:
/// the game offers a Completion NFT (listed under mint v4 and checked on chain). `saved`: this
/// game's saved claim. `sends_stored`: the claim goes on with the run record already saved for
/// it (stored, or its unconfirmed upload finished) instead of `req`'s; `stored_clean`: that
/// record shows no Continue.
///
/// - A holding opened (or maybe opened) for one NFT keeps the claim on that NFT. A Completion
///   one takes only a run without Continue.
/// - Otherwise the run that is sent decides: no Continue and a Completion collection, the
///   Completion NFT; else the Finisher NFT.
/// - A landed Finisher claim makes way for a Completion claim of a new run without Continue; a
///   landed Completion claim, or one on its way, answers by itself.
pub fn choose_kind(
    has_completion: bool,
    saved: Option<&FinisherClaim>,
    req: &FinishRequest,
    sends_stored: bool,
    stored_clean: bool,
) -> KindChoice {
    let clean = req.clean_run;
    let Some(c) = saved else {
        let completion = has_completion && clean;
        let reason = match (has_completion, clean) {
            (true, true) => REASON_COMPLETION,
            (true, false) => REASON_CONTINUE,
            _ => REASON_NONE,
        };
        return KindChoice::Claim {
            completion,
            reason,
            fresh: false,
        };
    };
    if c.accepted() {
        let upgrade = c.state == STATE_LANDED
            && !c.completion
            && has_completion
            && clean
            && !c.earned(&req.replay_sha256);
        return if upgrade {
            KindChoice::Claim {
                completion: true,
                reason: REASON_UPGRADE,
                fresh: true,
            }
        } else {
            KindChoice::Already
        };
    }
    if c.earned_runs.iter().any(|r| *r == req.replay_sha256) {
        return KindChoice::Refuse(RUN_EARNED_WORDS.to_owned());
    }
    let sent_clean = if sends_stored { stored_clean } else { clean };
    if c.holding_bound() {
        if !c.completion {
            let reason = match (has_completion, clean) {
                (true, true) => REASON_EARLIER_FINISHER,
                (true, false) => REASON_CONTINUE,
                _ => REASON_NONE,
            };
            return KindChoice::Claim {
                completion: false,
                reason,
                fresh: false,
            };
        }
        if !sent_clean {
            return KindChoice::Refuse(CONTINUE_WAITS_WORDS.to_owned());
        }
        if !has_completion {
            return KindChoice::Refuse(COMPLETION_NOT_LISTED_WORDS.to_owned());
        }
        return KindChoice::Claim {
            completion: true,
            reason: if clean {
                REASON_COMPLETION
            } else {
                REASON_EARLIER_CLEAN
            },
            fresh: false,
        };
    }
    let completion = has_completion && sent_clean;
    let reason = match (has_completion, completion, clean) {
        (false, _, _) => REASON_NONE,
        (true, true, true) => REASON_COMPLETION,
        (true, true, false) => REASON_EARLIER_CLEAN,
        (true, false, true) => REASON_STORED_EARLIER,
        (true, false, false) => REASON_CONTINUE,
    };
    KindChoice::Claim {
        completion,
        reason,
        fresh: false,
    }
}

/// The claim a Completion claim of a new run starts from when it takes the place of the game's
/// landed Finisher claim (0.8.1): only the game's names and the runs that earned an NFT stay.
pub fn fresh_after_landed(c: &FinisherClaim) -> FinisherClaim {
    let mut earned = c.earned_runs.clone();
    if !c.replay_sha256.is_empty() && !earned.contains(&c.replay_sha256) {
        earned.push(c.replay_sha256.clone());
    }
    let over = earned.len().saturating_sub(MAX_EARNED_RUNS);
    earned.drain(..over);
    FinisherClaim {
        game_id: c.game_id.clone(),
        name: c.name.clone(),
        title: c.title.clone(),
        earned_runs: earned,
        ..Default::default()
    }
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
        let words = accepted_words(&c.shown_title(), &c.state, Some(c.number), c.completion);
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
/// What Logos Pioneers 0.8.1 saved on a game claim that stopped for want of its proving tools.
/// Since 0.8.2 a game claim doesn't need them, so the claims card shows [`TOOLS_NOT_NEEDED_WORDS`]
/// (or [`TOOLS_NOT_NEEDED_PAID_WORDS`]) in their place, and Try again goes on without them.
pub const OLD_PROVER_WORDS: [&str; 5] = [
    "Logos Pioneers' proving tools aren't installed, so the claim can't be sent. Nothing was paid. Install them, then press Try again in Logos Pioneers → Collections.",
    "Logos Pioneers' proving tools aren't installed, so the claim can't go on. Install them, then press Try again in Logos Pioneers → Collections: what was paid is kept, so nothing is paid twice.",
    "Logos Pioneers' proving tools are missing or out of date, so your run record can't be stored. Install them, then press Try again in Logos Pioneers → Collections: what was sent is checked first, so nothing is paid twice.",
    "Logos Pioneers' proving tools are missing or out of date, so your NFT holding can't be opened. Nothing was paid for it. Install them, then press Try again in Logos Pioneers → Collections: nothing is paid twice.",
    "Logos Pioneers' proving tools are missing or out of date, so your NFT holding can't be opened. Install them, then press Try again in Logos Pioneers → Collections: the holding is checked first, so it is never paid for twice.",
];
pub const TOOLS_NOT_NEEDED_WORDS: &str = "This claim stopped because the proving tools weren't installed. A game NFT claim doesn't need them any more: press Try again. Nothing was paid.";
pub const TOOLS_NOT_NEEDED_PAID_WORDS: &str = "This claim stopped because the proving tools weren't installed. A game NFT claim doesn't need them any more: press Try again. What was paid is kept, so nothing is paid twice.";

/// The claim's words as the claims card shows them ([`OLD_PROVER_WORDS`] replaced).
pub fn shown_message(c: &FinisherClaim) -> &str {
    if !OLD_PROVER_WORDS.contains(&c.message.as_str()) {
        c.message.as_str()
    } else if anything_started(c) {
        TOOLS_NOT_NEEDED_PAID_WORDS
    } else {
        TOOLS_NOT_NEEDED_WORDS
    }
}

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
        "message": shown_message(c),
        "note": if c.state == "landed" { "" } else { c.note.as_str() },
        // Which NFT the claim is for (0.8.1): "Completion" or "Finisher".
        "completion": c.completion,
        "nft": c.nft_word(),
        "can_retry": can_retry(c),
        // On its way, but the referee no longer has it (sent again) or didn't answer the last
        // check (0.7.2).
        "lost": c.accepted() && c.lost_ms > 0,
        "unreachable": c.accepted() && c.unreachable_ms > 0,
        "answer": saved_answer(c),
        "updated_ms": c.updated_ms
    })
}
