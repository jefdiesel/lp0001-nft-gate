// SPDX-License-Identifier: MIT OR Apache-2.0
//! On-chain verification, Borsh decoders, and persisted local state for Pioneers Collections.
//!
//! Treats the faucet's `/collections` list as untrusted: caps at 200 entries and re-reads every
//! collection's `MintState`, `NftState::Definition`, PDA consistency, and creator's room
//! `ActorMarker` directly on chain via `getAccountView`, dropping any entry that fails.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::config::{parse_account_b58, write_private_atomic, NetworkConfig};
use crate::faucet;
use crate::rpc;

pub const MAX_LISTED_COLLECTIONS: usize = 200;
pub const MAX_COLLECTION_COPIES: u128 = 11_111;
/// Most copies of a mint v3 collection with a minter (a Finisher collection: one copy per
/// finisher, printed by the referee) that the app lists. The 11,111 cap is for faucet-paid
/// collections; a minter collection costs the faucet nothing per copy.
pub const MAX_MINTER_COLLECTION_COPIES: u128 = 1_000_000;
/// Longest mint v3 description, in UTF-8 bytes (the program's `MAX_DESCRIPTION_LEN`).
pub const MAX_COLLECTION_DESCRIPTION_BYTES: usize = 280;
pub const MAX_COLLECTION_NAME_BYTES: usize = 64;
pub const MAX_COLLECTION_URI_BYTES: usize = 256;
pub const MAX_COLLECTION_CREATORS_BYTES: usize = 256;

const LEE_PDA_PREFIX: &[u8] = b"/LEE/v0.2/AccountId/PDA/\0\0\0\0\0\0\0\0";
const DOMAIN_MINT_CONFIG: &[u8] = b"lp0001/pioneers/mint/config/v1:";
const DOMAIN_MINT_DEFINITION: &[u8] = b"lp0001/pioneers/mint/definition/v1:";
const DOMAIN_MINT_MASTER: &[u8] = b"lp0001/pioneers/mint/master/v1:";
const DOMAIN_MINT_COPY: &[u8] = b"lp0001/pioneers/mint/copy/v1:";
const COPY_RECORD_VERSION: u8 = 1;
const COPY_RECORD_LEN: usize = 1 + 32 + 32 + 8;
/// Mint v4's copy record ("copy record v2", 0.8.1): the version 1 fields, then the minter's note
/// (Borsh `Vec<u8>`: u32 LE length, then the bytes).
const COPY_RECORD_V2_VERSION: u8 = 2;
/// Longest note on a mint v4 copy, in bytes (the program's `MAX_NOTE_LEN`).
pub const MAX_COPY_NOTE_BYTES: usize = 1024;
const DOMAIN_ROOM_ACTOR: &[u8] = b"lp0001/pioneers/room/actor/v1:";

const MINT_STATE_VERSION: u8 = 1;
const MINT_STATE_V3_VERSION: u8 = 3;
const MARKER_VERSION: u8 = 1;
const NATIVE_TOKEN_PROGRAM_B58: &str = "11111111111111111111111111111111";

// ── PDA derivations ──────────────────────────────────────────────────────────

fn decode_b58_32(text: &str) -> Result<[u8; 32], String> {
    let clean = parse_account_b58(text)?;
    let raw = bs58::decode(&clean)
        .into_vec()
        .map_err(|_| "invalid base58 ID".to_owned())?;
    let arr: [u8; 32] = raw
        .try_into()
        .map_err(|_| "expected 32-byte account ID".to_owned())?;
    Ok(arr)
}

fn sha256_parts(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

pub(crate) fn derive_pda(program: &[u8; 32], seed: &[u8; 32]) -> String {
    let raw = sha256_parts(&[LEE_PDA_PREFIX, program, seed]);
    bs58::encode(raw).into_string()
}

/// Mint v5's account of a prompt's words (`mint_core::words_pda`).
pub fn words_pda(mint_program: &str, config: &str, words: &str) -> Result<String, String> {
    let seed = sha256_parts(&[
        b"lp0001/pioneers/mint/words/v1:",
        &decode_b58_32(config)?,
        words.as_bytes(),
    ]);
    Ok(derive_pda(&decode_b58_32(mint_program)?, &seed))
}

pub fn config_pda(
    mint_program: &str,
    salt: &[u8; 32],
    staging: &[u8; 32],
) -> Result<String, String> {
    let mp = decode_b58_32(mint_program)?;
    let seed = sha256_parts(&[DOMAIN_MINT_CONFIG, salt, staging]);
    Ok(derive_pda(&mp, &seed))
}

pub fn definition_pda(
    mint_program: &str,
    salt: &[u8; 32],
    staging: &[u8; 32],
) -> Result<String, String> {
    let mp = decode_b58_32(mint_program)?;
    let seed = sha256_parts(&[DOMAIN_MINT_DEFINITION, salt, staging]);
    Ok(derive_pda(&mp, &seed))
}

pub fn master_pda(
    mint_program: &str,
    salt: &[u8; 32],
    staging: &[u8; 32],
) -> Result<String, String> {
    let mp = decode_b58_32(mint_program)?;
    let seed = sha256_parts(&[DOMAIN_MINT_MASTER, salt, staging]);
    Ok(derive_pda(&mp, &seed))
}

/// Mint v2: the account where the copy printed to `holding` from collection `config` records its
/// number (`copy_pda` in programs/mint/core).
pub fn copy_pda(mint_program: &str, config: &str, holding: &str) -> Result<String, String> {
    let mp = decode_b58_32(mint_program)?;
    let cfg = decode_b58_32(config)?;
    let hold = decode_b58_32(holding)?;
    let seed = sha256_parts(&[DOMAIN_MINT_COPY, &cfg, &hold]);
    Ok(derive_pda(&mp, &seed))
}

/// The copy number in a mint v2 copy record (Borsh `{version u8, config, holding, number u64}`),
/// if the record is for this collection and holding. Anything else is None, never a panic. A
/// mint v4 record (version 2) reads the same way, its note left out.
pub fn decode_copy_record(bytes: &[u8], config: &str, holding: &str) -> Option<u64> {
    decode_copy_record_with_note(bytes, config, holding).map(|(number, _)| number)
}

/// A copy record of mint v2/v3 (version 1, no note) or of mint v4 (version 2: `{version, config,
/// holding, number u64, note Vec<u8>}`, the note at most [`MAX_COPY_NOTE_BYTES`]) for this
/// collection and holding: `(number, note)`. The length must be exact; anything else is None.
pub fn decode_copy_record_with_note(
    bytes: &[u8],
    config: &str,
    holding: &str,
) -> Option<(u64, Vec<u8>)> {
    let note = match *bytes.first()? {
        COPY_RECORD_VERSION if bytes.len() == COPY_RECORD_LEN => Vec::new(),
        COPY_RECORD_V2_VERSION => {
            let len_bytes: [u8; 4] = bytes
                .get(COPY_RECORD_LEN..COPY_RECORD_LEN + 4)?
                .try_into()
                .ok()?;
            let len = u32::from_le_bytes(len_bytes) as usize;
            if len > MAX_COPY_NOTE_BYTES || bytes.len() != COPY_RECORD_LEN + 4 + len {
                return None;
            }
            bytes[COPY_RECORD_LEN + 4..].to_vec()
        }
        _ => return None,
    };
    let cfg = decode_b58_32(config).ok()?;
    let hold = decode_b58_32(holding).ok()?;
    if bytes[1..33] != cfg || bytes[33..65] != hold {
        return None;
    }
    let number = u64::from_le_bytes(bytes[65..73].try_into().ok()?);
    (number > 0).then_some((number, note))
}

/// Reads the copy record `mint_program` keeps for `holding`'s copy of `config`: its number and
/// note (None if absent or not one).
pub fn read_copy_record_with<F>(
    mint_program: &str,
    config: &str,
    holding: &str,
    mut view: F,
) -> Option<(u64, Vec<u8>)>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let addr = copy_pda(mint_program, config, holding).ok()?;
    let raw = view(&addr, mint_program).ok()??;
    decode_copy_record_with_note(&raw, config, holding)
}

// ── Completion notes (mint v4, 0.8.1) ─────────────────────────────────────────

/// Highest score a note may give (the engine keeps the score in 32 bits).
pub const NOTE_MAX_SCORE: u64 = i32::MAX as u64;
/// Longest run a note may give: the referee replays at most 2 hours.
pub const NOTE_MAX_TIME_MS: u64 = 2 * 60 * 60 * 1000;
/// Most lives (left, or lost) a note may give.
pub const NOTE_MAX_LIVES: u64 = 100_000;
pub(crate) const NOTE_MAX_CHARACTER_CHARS: usize = 40;
const NOTE_MAX_GAME_CHARS: usize = 64;
const NOTE_MAX_CID_CHARS: usize = 128;

/// What the referee wrote on a Completion copy (note v1: `{"v":1, "game", "character", "picture",
/// "score", "time_ms", "lives", "lives_lost", "replay"}`), checked field by field. The note is
/// untrusted bytes: a note that fails any check shows nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionNote {
    /// The game's LNS name ("" when the note gives none).
    pub game: String,
    /// The character played, as plain text.
    pub character: String,
    /// The character's picture: `cid://` and a well-formed ChunkTech CID.
    pub picture: String,
    pub score: u64,
    pub time_ms: u64,
    pub lives: Option<u64>,
    pub lives_lost: u64,
    /// The run record (`cid://…`; "" when the note gives none).
    pub replay: String,
    /// The optional traits it gives ([`NOTE_TRAITS`] order), as plain text.
    pub traits: Vec<(&'static str, String)>,
}

pub(crate) fn note_text(v: &Value, max_chars: usize) -> Option<String> {
    let raw = v.as_str()?;
    if raw.chars().count() > max_chars {
        return None;
    }
    let clean = crate::finisher::clean_text(raw, max_chars);
    (!clean.is_empty()).then_some(clean)
}

/// A note's `cid://…`: written with `cid://`, at most 128 characters, and a ChunkTech CID.
pub(crate) fn note_cid(v: &Value) -> Option<String> {
    let raw = v.as_str()?;
    if raw.len() > NOTE_MAX_CID_CHARS || !raw.starts_with("cid://") {
        return None;
    }
    let (_, canonical) = crate::art::decode_cid(raw).ok()?;
    Some(format!("cid://{canonical}"))
}

/// A whole number from 0 to `cap` (JSON floats, negatives, strings and bigger numbers are not).
pub(crate) fn note_number(v: &Value, cap: u64) -> Option<u64> {
    v.as_u64().filter(|n| *n <= cap)
}

// ── Optional traits (0.8.2) ─────────────────────────────────────────────────

/// How an optional trait reads: short text, or a whole number from 1 to the cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraitKind {
    Text,
    Number(u64),
}

/// Most characters of a text trait: longer text is cut there.
pub const NOTE_MAX_TRAIT_CHARS: usize = 48;
/// Highest picture number (`no`) a copy may give.
pub const NOTE_MAX_PICTURE_NO: u64 = 100_000;

/// A Completion copy's optional traits, in the order the app shows them: each may be in the
/// referee's note and in its list of printed copies. A new trait is one more line here and one
/// in collections_ui.mjs (`NOTE_TRAITS`).
pub const NOTE_TRAITS: &[(&str, TraitKind)] = &[
    ("scene", TraitKind::Text),
    ("hat", TraitKind::Text),
    ("outfit", TraitKind::Text),
    ("no", TraitKind::Number(NOTE_MAX_PICTURE_NO)),
];

/// One trait as text: plain text without control or direction characters, cut to
/// [`NOTE_MAX_TRAIT_CHARS`]; a number from 1 to its cap. None when it can't be read or is empty.
pub(crate) fn note_trait(v: &Value, kind: TraitKind) -> Option<String> {
    match kind {
        TraitKind::Text => {
            let clean = crate::finisher::clean_text(v.as_str()?, NOTE_MAX_TRAIT_CHARS);
            (!clean.is_empty()).then_some(clean)
        }
        TraitKind::Number(cap) => v
            .as_u64()
            .filter(|n| (1..=cap).contains(n))
            .map(|n| n.to_string()),
    }
}

/// The traits a note or list entry gives, in [`NOTE_TRAITS`] order. A trait that is missing or
/// can't be read is left out on its own: the copy and its other traits still show.
pub(crate) fn note_traits(o: &serde_json::Map<String, Value>) -> Vec<(&'static str, String)> {
    NOTE_TRAITS
        .iter()
        .filter_map(|(key, kind)| Some((*key, note_trait(o.get(*key)?, *kind)?)))
        .collect()
}

/// Puts the traits a copy gives in its view, as text; a trait it doesn't give isn't there (an
/// older copy's view is as before 0.8.2).
pub(crate) fn insert_traits(view: &mut Value, traits: &[(&'static str, String)]) {
    if let Some(obj) = view.as_object_mut() {
        for (key, text) in traits {
            obj.insert((*key).to_owned(), json!(text));
        }
    }
}

// ── Labelled rows (note v2, 0.9.0) ────────────────────────────────────────────

/// Most rows a note (or a list entry) may give: more are left out.
pub const NOTE_MAX_ROWS: usize = 6;
/// Most characters of a row's label, after cleaning.
pub const NOTE_MAX_ROW_LABEL_CHARS: usize = 24;
/// Most characters of a row's value, after cleaning.
pub const NOTE_MAX_ROW_VALUE_CHARS: usize = 48;

/// One row's text: control and direction characters gone, trimmed, then 1 to `max` characters.
/// Longer text is not cut (a cut value could read as another one): the row is left out.
fn row_text(v: &Value, max: usize) -> Option<String> {
    let clean = crate::finisher::clean_text(v.as_str()?, usize::MAX);
    let n = clean.chars().count();
    (1..=max).contains(&n).then_some(clean)
}

/// A note's (or a list entry's) `rows`: each a `[label, value]` pair of strings, checked on its
/// own ([`NOTE_MAX_ROW_LABEL_CHARS`], [`NOTE_MAX_ROW_VALUE_CHARS`]). A row that fails is left
/// out, the first [`NOTE_MAX_ROWS`] that read are kept; none read: no rows.
pub fn note_rows(v: &Value) -> Vec<(String, String)> {
    let Some(list) = v.as_array() else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|row| {
            let pair = row.as_array().filter(|p| p.len() == 2)?;
            Some((
                row_text(&pair[0], NOTE_MAX_ROW_LABEL_CHARS)?,
                row_text(&pair[1], NOTE_MAX_ROW_VALUE_CHARS)?,
            ))
        })
        .take(NOTE_MAX_ROWS)
        .collect()
}

/// The labelled rows of a note v2 (a game NFT's copy, 0.9.0: `{"v":2, "rows": [[label, value],
/// …], …}`, at most [`MAX_COPY_NOTE_BYTES`] of UTF-8 JSON; other fields are not read). Empty when
/// it is no v2 note, can't be read or has no row that reads.
pub fn parse_note_rows(bytes: &[u8]) -> Vec<(String, String)> {
    if bytes.is_empty() || bytes.len() > MAX_COPY_NOTE_BYTES {
        return Vec::new();
    }
    let Some(v) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(t).ok())
    else {
        return Vec::new();
    };
    if v.get("v").and_then(Value::as_u64) != Some(2) {
        return Vec::new();
    }
    note_rows(&v["rows"])
}

/// Rows as the app gets them: `[[label, value], …]`.
pub fn rows_view(rows: &[(String, String)]) -> Value {
    Value::Array(rows.iter().map(|(l, v)| json!([l, v])).collect())
}

/// Reads a Completion copy's note (at most [`MAX_COPY_NOTE_BYTES`] of UTF-8 JSON, version 1).
/// Every field is checked and capped, text loses control and direction characters, and both
/// CIDs must be well formed; anything that fails gives None.
pub fn parse_completion_note(bytes: &[u8]) -> Option<CompletionNote> {
    if bytes.is_empty() || bytes.len() > MAX_COPY_NOTE_BYTES {
        return None;
    }
    let v: Value = serde_json::from_str(std::str::from_utf8(bytes).ok()?).ok()?;
    let o = v.as_object()?;
    if o.get("v")?.as_u64()? != 1 {
        return None;
    }
    let lives = match o.get("lives") {
        None => None,
        Some(l) => Some(note_number(l, NOTE_MAX_LIVES)?),
    };
    let replay = match o.get("replay") {
        None => String::new(),
        Some(r) => note_cid(r)?,
    };
    let game = match o.get("game") {
        None => String::new(),
        Some(g) => note_text(g, NOTE_MAX_GAME_CHARS)?,
    };
    Some(CompletionNote {
        game,
        character: note_text(o.get("character")?, NOTE_MAX_CHARACTER_CHARS)?,
        picture: note_cid(o.get("picture")?)?,
        score: note_number(o.get("score")?, NOTE_MAX_SCORE)?,
        time_ms: note_number(o.get("time_ms")?, NOTE_MAX_TIME_MS)?,
        lives,
        lives_lost: note_number(o.get("lives_lost")?, NOTE_MAX_LIVES)?,
        replay,
        traits: note_traits(o),
    })
}

/// A run's time as m:ss.cc (`512250` ms is `8:32.25`), as LNS Browser's finish screen shows it.
pub fn run_time_words(ms: u64) -> String {
    let hundredths = ms / 10;
    format!(
        "{}:{:02}.{:02}",
        hundredths / 6000,
        (hundredths / 100) % 60,
        hundredths % 100
    )
}

impl CompletionNote {
    /// What the app shows: every number as a string (QML has no 64-bit integers).
    pub fn view(&self) -> Value {
        let mut view = json!({
            "game": self.game,
            "character": self.character,
            "picture": self.picture,
            "score": self.score.to_string(),
            "time": run_time_words(self.time_ms),
            "time_ms": self.time_ms.to_string(),
            "lives": self.lives.map(|l| l.to_string()).unwrap_or_default(),
            "lives_lost": self.lives_lost.to_string(),
            "replay": self.replay
        });
        insert_traits(&mut view, &self.traits);
        view
    }
}

/// Reads the copy number mint v2 recorded for `holding`'s copy of `config` (None if absent).
pub fn read_copy_number_with<F>(
    mint_program: &str,
    config: &str,
    holding: &str,
    mut view: F,
) -> Option<u64>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let addr = copy_pda(mint_program, config, holding).ok()?;
    let raw = view(&addr, mint_program).ok()??;
    decode_copy_record(&raw, config, holding)
}

pub fn actor_marker_pda(room_program: &str, actor: &str) -> Result<String, String> {
    let rp = decode_b58_32(room_program)?;
    let act = decode_b58_32(actor)?;
    let seed = sha256_parts(&[DOMAIN_ROOM_ACTOR, &act]);
    Ok(derive_pda(&rp, &seed))
}

// ── Borsh decoders ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MintStateDecoded {
    pub version: u8,
    pub salt: [u8; 32],
    pub staging_bytes: [u8; 32],
    pub staging: String,
    pub definition: String,
    pub master: String,
    pub price: u128,
    pub treasury: String,
    pub name: String,
    pub uri: String,
    pub supply: u128,
    pub minted: u64,
    /// Mint v3: the only account that may claim (prints to accounts it chooses). None for v1/v2
    /// and for v3 configs anyone claims from.
    pub minter: Option<String>,
    /// Mint v3: plain text about the collection (empty for v1/v2).
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NftDefinitionDecoded {
    pub name: String,
    pub printable_supply: u128,
    pub uri: String,
    pub creators: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NftCopyDecoded {
    pub definition_id: String,
    pub owned: bool,
}

pub(crate) fn read_exact<'a>(
    bytes: &'a [u8],
    pos: &mut usize,
    n: usize,
    label: &str,
) -> Result<&'a [u8], String> {
    let end = pos
        .checked_add(n)
        .ok_or_else(|| format!("overflow reading {label}"))?;
    let slice = bytes
        .get(*pos..end)
        .ok_or_else(|| format!("truncated {label}"))?;
    *pos = end;
    Ok(slice)
}

pub(crate) fn read_str(
    bytes: &[u8],
    pos: &mut usize,
    max_len: usize,
    label: &str,
) -> Result<String, String> {
    let len_b: [u8; 4] = read_exact(bytes, pos, 4, label)?
        .try_into()
        .expect("4 bytes");
    let len = u32::from_le_bytes(len_b) as usize;
    if len > max_len {
        return Err(format!("{label} length {len} exceeds {max_len}"));
    }
    let raw = read_exact(bytes, pos, len, label)?;
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| format!("{label} is not valid UTF-8"))
}

pub fn decode_mint_state(bytes: &[u8]) -> Result<Option<MintStateDecoded>, String> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let mut pos = 0;
    let version = read_exact(bytes, &mut pos, 1, "version")?[0];
    if version != MINT_STATE_VERSION && version != MINT_STATE_V3_VERSION {
        return Err(format!("unsupported MintState version {version}"));
    }
    let salt: [u8; 32] = read_exact(bytes, &mut pos, 32, "salt")?
        .try_into()
        .expect("32 bytes");
    let staging_bytes: [u8; 32] = read_exact(bytes, &mut pos, 32, "staging")?
        .try_into()
        .expect("32 bytes");
    let def_bytes = read_exact(bytes, &mut pos, 32, "definition")?;
    let master_bytes = read_exact(bytes, &mut pos, 32, "master")?;
    let price_b: [u8; 16] = read_exact(bytes, &mut pos, 16, "price")?
        .try_into()
        .expect("16 bytes");
    let treasury_bytes = read_exact(bytes, &mut pos, 32, "treasury")?;
    let name = read_str(bytes, &mut pos, MAX_COLLECTION_NAME_BYTES, "name")?;
    let uri = read_str(bytes, &mut pos, MAX_COLLECTION_URI_BYTES, "uri")?;
    let supply_b: [u8; 16] = read_exact(bytes, &mut pos, 16, "supply")?
        .try_into()
        .expect("16 bytes");
    let minted_b: [u8; 8] = read_exact(bytes, &mut pos, 8, "minted")?
        .try_into()
        .expect("8 bytes");
    // Mint v3 (version 3): `minter: Option<AccountId>` and `description: String` follow.
    let (minter, description) = if version == MINT_STATE_V3_VERSION {
        let minter = match read_exact(bytes, &mut pos, 1, "minter tag")?[0] {
            0 => None,
            1 => Some(bs58::encode(read_exact(bytes, &mut pos, 32, "minter")?).into_string()),
            other => return Err(format!("invalid minter option tag {other}")),
        };
        let description = read_str(
            bytes,
            &mut pos,
            MAX_COLLECTION_DESCRIPTION_BYTES,
            "description",
        )?;
        (minter, description)
    } else {
        (None, String::new())
    };
    if pos != bytes.len() {
        return Err("MintState has trailing bytes".to_owned());
    }
    Ok(Some(MintStateDecoded {
        version,
        salt,
        staging_bytes,
        staging: bs58::encode(staging_bytes).into_string(),
        definition: bs58::encode(def_bytes).into_string(),
        master: bs58::encode(master_bytes).into_string(),
        price: u128::from_le_bytes(price_b),
        treasury: bs58::encode(treasury_bytes).into_string(),
        name,
        uri,
        supply: u128::from_le_bytes(supply_b),
        minted: u64::from_le_bytes(minted_b),
        minter,
        description,
    }))
}

pub fn decode_nft_definition(bytes: &[u8]) -> Result<Option<NftDefinitionDecoded>, String> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let mut pos = 0;
    let tag = read_exact(bytes, &mut pos, 1, "nft state tag")?[0];
    if tag != 0 {
        return Err("account is not an NFT definition".to_owned());
    }
    let name = read_str(bytes, &mut pos, MAX_COLLECTION_NAME_BYTES, "name")?;
    let supply_b: [u8; 16] = read_exact(bytes, &mut pos, 16, "printable_supply")?
        .try_into()
        .expect("16 bytes");
    let std_tag = read_exact(bytes, &mut pos, 1, "metadata standard")?[0];
    if std_tag != 0 && std_tag != 1 {
        return Err("invalid NFT metadata standard".to_owned());
    }
    let uri = read_str(bytes, &mut pos, MAX_COLLECTION_URI_BYTES, "uri")?;
    let creators = read_str(bytes, &mut pos, MAX_COLLECTION_CREATORS_BYTES, "creators")?;
    if pos != bytes.len() {
        return Err("NFT definition has trailing bytes".to_owned());
    }
    Ok(Some(NftDefinitionDecoded {
        name,
        printable_supply: u128::from_le_bytes(supply_b),
        uri,
        creators,
    }))
}

/// Decodes Borsh `NftState::Copy { definition_id: AccountId, owned: bool }` (tag 2, 34 bytes).
pub fn decode_nft_copy(bytes: &[u8]) -> Result<Option<NftCopyDecoded>, String> {
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes[0] != 2 {
        return Ok(None);
    }
    if bytes.len() != 34 {
        return Err(format!("invalid NftState::Copy length {}", bytes.len()));
    }
    let def_id = bs58::encode(&bytes[1..33]).into_string();
    let owned = match bytes[33] {
        0 => false,
        1 => true,
        other => return Err(format!("invalid NftCopy bool {other}")),
    };
    Ok(Some(NftCopyDecoded {
        definition_id: def_id,
        owned,
    }))
}

pub fn decode_actor_marker_valid(bytes: &[u8]) -> bool {
    bytes.len() == 41 && bytes[0] == MARKER_VERSION
}

// ── RPC readers ──────────────────────────────────────────────────────────────

pub fn read_actor_state(
    rpc_url: &str,
    account_id: &str,
    program_id: &str,
) -> Result<Option<Vec<u8>>, String> {
    let params = actor_state_params(account_id, program_id);
    let account = rpc::raw_rpc_call(rpc_url, "getAccountView", params)?;
    Ok(actor_state_in(&account, program_id))
}

/// [`read_actor_state`] that gives up after `within`.
pub fn read_actor_state_within(
    rpc_url: &str,
    account_id: &str,
    program_id: &str,
    within: Duration,
) -> Result<Option<Vec<u8>>, String> {
    let params = actor_state_params(account_id, program_id);
    let account = rpc::raw_rpc_call_within(rpc_url, "getAccountView", params, within)?;
    Ok(actor_state_in(&account, program_id))
}

fn actor_state_params(account_id: &str, program_id: &str) -> Value {
    json!([{
        "account_id": account_id,
        "program_account_id": program_id
    }])
}

/// `program_id`'s state in a `getAccountView` answer (None: absent, empty or not bytes).
fn actor_state_in(account: &Value, program_id: &str) -> Option<Vec<u8>> {
    let raw = account.get("data")?.get("actor_states")?.get(program_id)?;
    let bytes = raw
        .as_array()?
        .iter()
        .map(|n| n.as_u64().and_then(|n| u8::try_from(n).ok()))
        .collect::<Option<Vec<u8>>>()?;
    (!bytes.is_empty()).then_some(bytes)
}

/// Account reads for one Collections call: they share a time budget, and a failed read is tried
/// once more while there is time.
struct BudgetReader {
    rpc_url: String,
    deadline: Instant,
}

/// The time one Collections call may spend (the app waits 25 s for its answer).
pub const READ_BUDGET: Duration = Duration::from_secs(15);
/// The most one read may take, so a stuck one leaves time for its second try.
const READ_TIMEOUT: Duration = Duration::from_secs(6);
const READ_RETRY_PAUSE: Duration = Duration::from_millis(250);
/// Account reads in flight at once.
const READS_AT_ONCE: usize = 8;

impl BudgetReader {
    fn new(cfg: &NetworkConfig, budget: Duration) -> Self {
        Self {
            rpc_url: cfg.rpc.trim().to_owned(),
            deadline: Instant::now() + budget,
        }
    }

    fn time_left(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    fn read(&self, acct: &str, prog: &str) -> Result<Option<Vec<u8>>, String> {
        if self.rpc_url.is_empty() || prog.is_empty() {
            return Err("No network is configured.".to_owned());
        }
        let mut failure = "Reading the network took too long.".to_owned();
        for attempt in 0..2 {
            if attempt > 0 {
                std::thread::sleep(READ_RETRY_PAUSE.min(self.time_left()));
            }
            let left = self.time_left();
            if left.is_zero() {
                break;
            }
            let params = actor_state_params(acct, prog);
            let within = left.min(READ_TIMEOUT);
            match rpc::raw_rpc_call_within(&self.rpc_url, "getAccountView", params, within) {
                Ok(account) => return Ok(actor_state_in(&account, prog)),
                Err(e) => failure = e,
            }
        }
        Err(failure)
    }
}

/// Runs `work` on every item, at most [`READS_AT_ONCE`] at a time, taking them in order.
/// Results come back in the items' order.
pub fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|scope| {
        for _ in 0..items.len().min(READS_AT_ONCE) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let result = work(item);
                done.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((i, result));
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(|e| e.into_inner());
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, result)| result).collect()
}

pub fn read_native_balance(rpc_url: &str, account_id: &str) -> Result<u128, String> {
    let raw = read_actor_state(rpc_url, account_id, NATIVE_TOKEN_PROGRAM_B58)?;
    let Some(bytes) = raw else {
        return Ok(0);
    };
    if bytes.len() < 16 {
        return Ok(0);
    }
    let arr: [u8; 16] = bytes[..16].try_into().expect("16 bytes");
    Ok(u128::from_le_bytes(arr))
}

// ── On-chain verification of listed collections ──────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedCollection {
    pub config: String,
    /// The mint program the config was found under (`mint_program` or `mint_program_v2`).
    pub mint_program: String,
    /// Mint v2: each claim records its copy number on chain, so a picture list (artlist.rs) can
    /// show one picture per copy. Claims need `--record-copy` and helper 0.3.0.
    pub records_copies: bool,
    pub definition: String,
    pub master: String,
    pub creator: String,
    pub name: String,
    pub uri: String,
    pub copies: u64,
    pub supply: String,
    pub minted: u64,
    pub sold_out: bool,
    pub listed_at: String,
    /// Mint v3: the only account that claims from it ("" = anyone claims). The app never claims
    /// from a collection with a minter.
    #[serde(default)]
    pub minter: String,
    /// Mint v3: plain text about the collection ("" for v1/v2).
    #[serde(default)]
    pub description: String,
    /// A Finisher collection (from the referee's games list): the game it is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finisher: Option<FinisherInfo>,
}

/// The game a Finisher collection is for (shown instead of a Claim button).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FinisherInfo {
    pub game_id: String,
    pub name: String,
    pub title: String,
    /// The game's Completion collection (mint v4, 0.8.1): earned by a run with no Continue.
    #[serde(default)]
    pub completion: bool,
    /// A Finisher collection under mint v4 (0.9.0): its copies keep the referee's note, with
    /// labelled rows, and the referee lists them (`/finisher/copies`, version 2).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub noted: bool,
    /// The game needs a newer Logos Pioneers to claim its NFT (`min_pioneers`, 0.9.0).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub update_needed: bool,
    /// The game's earlier Finisher collection (0.9.0): no longer the one it lists to claim from,
    /// shown only because this wallet holds a copy of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub earlier: bool,
}

/// Refusal for a claim from a collection with a minter (its copies are printed by the minter).
pub const MINTER_COLLECTION_WORDS: &str =
    "Copies of this collection are printed by its minter, so it can't be claimed here.";

/// Copies a collection may have: 11,111 unless only its minter claims (mint v3).
fn copies_cap(ms: &MintStateDecoded) -> u128 {
    if ms.minter.is_some() {
        MAX_MINTER_COLLECTION_COPIES
    } else {
        MAX_COLLECTION_COPIES
    }
}

/// The checks every listed collection passes once its config was read under `mint_prog`: the
/// layout matches the program, its PDAs, price 0, supply, name, and its NFT definition.
fn check_mint_state<F>(
    cfg: &NetworkConfig,
    config_id: &str,
    mint_prog: &str,
    mint_raw: &[u8],
    view: &mut F,
) -> Result<MintStateDecoded, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let ms =
        decode_mint_state(mint_raw)?.ok_or_else(|| "Mint config account is empty.".to_owned())?;
    // Mint v4 keeps v3's config layout and version byte (0.8.1): the program tells them apart.
    let v3 = [
        cfg.mint_program_v3.trim(),
        cfg.mint_program_v4.trim(),
        cfg.mint_program_v5.trim(),
    ]
    .iter()
    .any(|m| !m.is_empty() && *m == mint_prog);
    if v3 != (ms.version == MINT_STATE_V3_VERSION) {
        return Err("Mint config layout does not match its mint program.".to_owned());
    }
    let exp_cfg = config_pda(mint_prog, &ms.salt, &ms.staging_bytes)?;
    let exp_def = definition_pda(mint_prog, &ms.salt, &ms.staging_bytes)?;
    let exp_master = master_pda(mint_prog, &ms.salt, &ms.staging_bytes)?;
    if config_id != exp_cfg || ms.definition != exp_def || ms.master != exp_master {
        return Err("Collection PDAs do not match the Pioneers mint program.".to_owned());
    }
    if !cfg.collection.trim().is_empty() && ms.definition == cfg.collection.trim() {
        return Err("Logos Pioneers main collection is excluded.".to_owned());
    }
    if ms.price != 0 {
        return Err("Collection is not free (price != 0).".to_owned());
    }
    if ms.supply < 2 || ms.supply - 1 > copies_cap(&ms) {
        return Err("Collection supply is out of bounds.".to_owned());
    }
    if ms.name.trim().is_empty() || ms.name.chars().any(char::is_control) {
        return Err("Collection name is invalid.".to_owned());
    }
    let def_raw = view(&ms.definition, cfg.nft_program.trim())?
        .ok_or_else(|| "Collection NFT definition was not found on chain.".to_owned())?;
    let def = decode_nft_definition(&def_raw)?
        .ok_or_else(|| "Collection NFT definition is empty.".to_owned())?;
    if def.name != ms.name || def.uri != ms.uri || def.printable_supply != ms.supply {
        return Err("Collection NFT definition does not match MintState.".to_owned());
    }
    Ok(ms)
}

fn verified_from(
    cfg: &NetworkConfig,
    config_id: String,
    mint_prog: &str,
    ms: MintStateDecoded,
    listed_at: &str,
) -> VerifiedCollection {
    let copies = (ms.supply - 1) as u64;
    let records_copies = [
        cfg.mint_program_v2.trim(),
        cfg.mint_program_v3.trim(),
        cfg.mint_program_v4.trim(),
        cfg.mint_program_v5.trim(),
    ]
    .iter()
    .any(|m| !m.is_empty() && *m == mint_prog);
    VerifiedCollection {
        config: config_id,
        mint_program: mint_prog.to_owned(),
        records_copies,
        definition: ms.definition,
        master: ms.master,
        creator: ms.treasury,
        name: ms.name,
        uri: ms.uri,
        copies,
        supply: ms.supply.to_string(),
        minted: ms.minted,
        sold_out: ms.minted >= copies,
        listed_at: listed_at.trim().to_owned(),
        minter: ms.minter.unwrap_or_default(),
        description: ms.description,
        finisher: None,
    }
}

/// Checks a Finisher collection from the referee's games list on chain: its config is a mint v3
/// or (0.9.0) mint v4 PDA with a minter, its definition is the one the list names, and it passes
/// every check a listed collection does except the creator's room entry (the referee prints the
/// copies; the faucet that lists the game runs it).
///
/// The row's `finisher` collection (0.9.0) comes first; when it doesn't pass (not when the chain
/// couldn't be read), the plain one counts, so a bad `finisher` object never breaks a claim.
pub fn verify_finisher_game_with<F>(
    cfg: &NetworkConfig,
    game: &crate::finisher::FinisherGame,
    mut view: F,
) -> Result<VerifiedCollection, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    if let Some(target) = game.finisher.as_ref() {
        let mut read_failed = false;
        let got =
            verify_finisher_pair_with(cfg, game, &target.config, &target.collection, |a, p| {
                view(a, p).inspect_err(|_| read_failed = true)
            });
        match got {
            Ok(col) => return Ok(col),
            Err(e) if read_failed => return Err(e),
            Err(_) => {}
        }
    }
    verify_game_collection_with(cfg, game, false, view)
}

/// Checks one Finisher pair (`config`, `definition`) of `game` on chain, under mint v3 or v4.
pub fn verify_finisher_pair_with<F>(
    cfg: &NetworkConfig,
    game: &crate::finisher::FinisherGame,
    config: &str,
    definition: &str,
    view: F,
) -> Result<VerifiedCollection, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    verify_game_pair_with(cfg, game, false, config, definition, view)
}

/// Checks a game's Completion collection (0.8.1) as [`verify_finisher_game_with`] checks its
/// Finisher one, under the mint v4 program.
pub fn verify_completion_game_with<F>(
    cfg: &NetworkConfig,
    game: &crate::finisher::FinisherGame,
    view: F,
) -> Result<VerifiedCollection, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    verify_game_collection_with(cfg, game, true, view)
}

fn verify_game_collection_with<F>(
    cfg: &NetworkConfig,
    game: &crate::finisher::FinisherGame,
    completion: bool,
    view: F,
) -> Result<VerifiedCollection, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    if completion {
        let Some(c) = game.completion.as_ref() else {
            return Err("This game has no Completion collection.".to_owned());
        };
        return verify_game_pair_with(cfg, game, true, &c.config, &c.collection, view);
    }
    verify_game_pair_with(cfg, game, false, &game.config, &game.collection, view)
}

/// A game collection's checks: a Completion collection's config is under mint v4; a Finisher
/// one's under mint v3 or (0.9.0) mint v4, whichever holds its state (a config is a PDA of the
/// program that made it, so only one does).
fn verify_game_pair_with<F>(
    cfg: &NetworkConfig,
    game: &crate::finisher::FinisherGame,
    completion: bool,
    config: &str,
    definition: &str,
    mut view: F,
) -> Result<VerifiedCollection, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let (first, also) = if completion {
        (cfg.mint_program_v4.trim(), "")
    } else {
        (cfg.mint_program_v3.trim(), cfg.mint_program_v4.trim())
    };
    let what = crate::finisher::nft_word(completion);
    if first.is_empty() || cfg.nft_program.trim().is_empty() {
        return Err(format!("{what} collections aren't on this network yet."));
    }
    let config_id = parse_account_b58(config)?;
    let mut found = None;
    for prog in [first, also] {
        if prog.is_empty() || found.is_some() {
            continue;
        }
        if let Some(raw) = view(&config_id, prog)? {
            found = Some((prog, raw));
        }
    }
    let (mint, raw) =
        found.ok_or_else(|| format!("The {what} collection was not found on chain."))?;
    let ms = check_mint_state(cfg, &config_id, mint, &raw, &mut view)?;
    if ms.minter.is_none() {
        return Err(format!(
            "This collection has no minter, so it isn't a {what} collection."
        ));
    }
    if ms.definition != definition {
        return Err("The games list names another collection than its config holds.".to_owned());
    }
    let mut col = verified_from(cfg, config_id, mint, ms, "");
    let noted = !completion && mint == cfg.mint_program_v4.trim();
    col.finisher = Some(FinisherInfo {
        game_id: game.game_id.clone(),
        name: game.name.clone(),
        title: game.shown_title(),
        completion,
        noted,
        update_needed: game.needs_newer_app(),
        earlier: false,
    });
    Ok(col)
}

/// Checks a collection whose copies are made from prompts (0.10.0): a free mint v5 collection
/// that anyone may claim from. Anyone can make one, so its name and words are shown as its
/// maker's.
pub fn verify_prompt_collection_with<F>(
    cfg: &NetworkConfig,
    config: &str,
    mut view: F,
) -> Result<VerifiedCollection, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let mint = cfg.mint_program_v5.trim();
    let config_id = parse_account_b58(config)?;
    let raw = view(&config_id, mint)?
        .filter(|raw| !raw.is_empty())
        .ok_or_else(|| "This collection was not found on chain.".to_owned())?;
    let ms = check_mint_state(cfg, &config_id, mint, &raw, &mut view)?;
    if ms.minter.is_some() {
        return Err(MINTER_COLLECTION_WORDS.to_owned());
    }
    Ok(verified_from(cfg, config_id, mint, ms, ""))
}

/// A collection of numbered copies (mint v1 to v3), or None. Copies of the later programs have
/// pictures of their own, which the collection's account doesn't name.
pub(crate) fn edition_with<F>(
    cfg: &NetworkConfig,
    config: &str,
    mut view: F,
) -> Result<Option<MintStateDecoded>, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let config = parse_account_b58(config)?;
    for prog in [
        &cfg.mint_program,
        &cfg.mint_program_v2,
        &cfg.mint_program_v3,
    ] {
        let prog = prog.trim();
        if prog.is_empty() {
            continue;
        }
        if let Some(raw) = view(&config, prog)?.filter(|r| !r.is_empty()) {
            return check_mint_state(cfg, &config, prog, &raw, &mut view).map(Some);
        }
    }
    Ok(None)
}

pub fn verify_collection_with<F>(
    cfg: &NetworkConfig,
    config_id_raw: &str,
    listed_at: &str,
    mut view: F,
) -> Result<VerifiedCollection, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let config_id = parse_account_b58(config_id_raw)?;
    if !cfg.mint_config.trim().is_empty() && config_id == cfg.mint_config.trim() {
        return Err("Logos Pioneers main collection is excluded.".to_owned());
    }
    let mint_v1 = cfg.mint_program.trim();
    let mint_v2 = cfg.mint_program_v2.trim();
    let nft_prog = cfg.nft_program.trim();
    let room_prog = cfg.room_program.trim();
    if mint_v1.is_empty() || nft_prog.is_empty() || room_prog.is_empty() {
        return Err("Network programs are not configured.".to_owned());
    }

    // A config is a PDA of the mint program that made it, so it has state under one of them.
    let mint_v3 = cfg.mint_program_v3.trim();
    let mint_v4 = cfg.mint_program_v4.trim();
    let mut found = None;
    for prog in [mint_v1, mint_v2, mint_v3, mint_v4] {
        if prog.is_empty() || found.is_some() {
            continue;
        }
        if let Some(raw) = view(&config_id, prog)? {
            found = Some((prog, raw));
        }
    }
    let (mint_prog, mint_raw) =
        found.ok_or_else(|| "Mint config account was not found on chain.".to_owned())?;
    let ms = check_mint_state(cfg, &config_id, mint_prog, &mint_raw, &mut view)?;

    let marker_addr = actor_marker_pda(room_prog, &ms.treasury)?;
    let marker_raw = view(&marker_addr, room_prog)?
        .ok_or_else(|| "Collection creator has not entered the room.".to_owned())?;
    if !decode_actor_marker_valid(&marker_raw) {
        return Err("Collection creator room marker is invalid.".to_owned());
    }
    Ok(verified_from(cfg, config_id, mint_prog, ms, listed_at))
}

/// What checking the faucet's list on chain gave.
#[derive(Debug, Clone, Default)]
pub struct ListCheck {
    /// Verified collections, newest first.
    pub verified: Vec<VerifiedCollection>,
    /// Entries that failed verification, were listed twice, or are past the cap.
    pub dropped: usize,
    /// Entries that could not be checked because a chain read failed: they may well be fine.
    pub unreachable: usize,
}

/// The answer when not one listed collection could be read.
pub const LIST_UNREACHABLE_MESSAGE: &str =
    "Could not reach the network. Your list may be out of date.";

/// The answer when the faucet, which keeps the list, took too long.
pub const LIST_FAUCET_SLOW_MESSAGE: &str =
    "The faucet did not answer in time. Your list may be out of date.";

/// Verifies up to [`MAX_LISTED_COLLECTIONS`] (200) raw faucet entries on chain via `view`,
/// newest first (the faucet appends new collections at the end), dropping duplicates and any
/// entry that fails on-chain verification. An entry with a failed read is counted apart.
/// Entries are checked several at a time ([`in_parallel`]).
pub fn verify_listed_entries_with<F>(cfg: &NetworkConfig, entries: &[Value], view: F) -> ListCheck
where
    F: Fn(&str, &str) -> Result<Option<Vec<u8>>, String> + Sync,
{
    let mut check = ListCheck::default();
    let mut seen = BTreeSet::new();
    let mut to_check = Vec::new();

    for entry in entries.iter().rev().take(MAX_LISTED_COLLECTIONS) {
        let Some(cfg_str) = entry.get("config").and_then(Value::as_str) else {
            check.dropped += 1;
            continue;
        };
        let listed_at = entry
            .get("listed_at")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let canonical = match parse_account_b58(cfg_str) {
            Ok(c) => c,
            Err(_) => {
                check.dropped += 1;
                continue;
            }
        };
        if !seen.insert(canonical.clone()) {
            check.dropped += 1;
            continue;
        }
        to_check.push((canonical, listed_at));
    }
    if entries.len() > MAX_LISTED_COLLECTIONS {
        check.dropped += entries.len() - MAX_LISTED_COLLECTIONS;
    }
    let results = in_parallel(&to_check, |(config, listed_at)| {
        let mut read_failed = false;
        verify_collection_with(cfg, config, listed_at, |acct, prog| {
            view(acct, prog).inspect_err(|_| read_failed = true)
        })
        .map_err(|_| read_failed)
    });
    for result in results {
        match result {
            Ok(col) => check.verified.push(col),
            Err(true) => check.unreachable += 1,
            Err(false) => check.dropped += 1,
        }
    }
    check
}

type ReadCache = Mutex<BTreeMap<(String, String), Vec<u8>>>;

fn immutable_reads() -> &'static ReadCache {
    static CACHE: OnceLock<ReadCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Verified collections' mint programs by config account, kept for the session. A config is a
/// PDA of the mint program that made it, so this never changes.
fn known_mints() -> &'static Mutex<BTreeMap<String, String>> {
    static KNOWN: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();
    KNOWN.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Reads `acct` under `prog`, from the session cache unless `acct` is one of `fresh` (accounts
/// that change). Only non-empty states are cached, so an account that doesn't exist yet is
/// checked again next time.
pub fn cached_actor_state<R>(
    fresh: &BTreeSet<String>,
    acct: &str,
    prog: &str,
    read: R,
) -> Result<Option<Vec<u8>>, String>
where
    R: FnOnce(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    if fresh.contains(acct) {
        return read(acct, prog);
    }
    let key = (acct.to_owned(), prog.to_owned());
    if let Some(hit) = immutable_reads()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        return Ok(Some(hit.clone()));
    }
    let got = read(acct, prog)?;
    if let Some(bytes) = got.as_ref().filter(|b| !b.is_empty()) {
        immutable_reads()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, bytes.clone());
    }
    Ok(got)
}

/// What the add form needs to offer one picture per copy: whether it can (mint v2 set, helper
/// new enough, and a faucet that prices per-copy pictures) and the faucet's prices.
pub fn per_copy_offer(cfg: &NetworkConfig, listing: &Value, helper_ready: bool) -> Value {
    let field = |k: &str| listing.get(k).cloned().unwrap_or(Value::Null);
    let faucet_prices = listing
        .get("create_per_picture")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    json!({
        "available": !cfg.mint_program_v2.trim().is_empty() && helper_ready && faucet_prices,
        "mint_v2": !cfg.mint_program_v2.trim().is_empty(),
        "helper_ready": helper_ready,
        "faucet_prices": faucet_prices,
        "max_pictures": crate::artlist::MAX_ART_LIST_ENTRIES,
        "max_picture_stored_bytes": crate::artlist::MAX_PER_COPY_PICTURE_STORED_BYTES,
        "create_per_picture": field("create_per_picture"),
        "create_max_paid_pictures": field("create_max_paid_pictures"),
        "create_overhead": field("create_overhead"),
        "create_per_byte": field("create_per_byte"),
        "create_amount": field("create_amount")
    })
}

pub fn fetch_and_verify_collections(cfg: &NetworkConfig, faucet_url: &str) -> Value {
    fetch_and_verify_collections_for(cfg, faucet_url, false)
}

/// [`fetch_and_verify_collections`], also saying whether one picture per copy can be offered
/// (`helper_ready`: the helper is 0.3.0 or newer).
pub fn fetch_and_verify_collections_for(
    cfg: &NetworkConfig,
    faucet_url: &str,
    helper_ready: bool,
) -> Value {
    fetch_and_verify_collections_within(cfg, faucet_url, helper_ready, READ_BUDGET)
}

/// [`fetch_and_verify_collections_for`] within `budget`, which starts now (the faucet's answer
/// counts too, and may take two thirds of it, so there is time left to check the list): entries it
/// has no time for are `unreachable`.
pub fn fetch_and_verify_collections_within(
    cfg: &NetworkConfig,
    faucet_url: &str,
    helper_ready: bool,
    budget: Duration,
) -> Value {
    fetch_and_verify_collections_held(cfg, faucet_url, helper_ready, budget, &BTreeSet::new())
}

/// [`fetch_and_verify_collections_within`], knowing which collections (configs) this wallet holds
/// a copy of (0.9.0): a game's earlier Finisher collection, which its row still names in the plain
/// fields for 0.8.x but no longer claims into, shows only when one is held, marked `earlier`.
pub fn fetch_and_verify_collections_held(
    cfg: &NetworkConfig,
    faucet_url: &str,
    helper_ready: bool,
    budget: Duration,
    held: &BTreeSet<String>,
) -> Value {
    let reader = BudgetReader::new(cfg, budget);
    let started = Instant::now();
    // The referee's games list (0.7.2) is asked at the same time. An older faucet has none
    // (404/405), and any failure there only means no Finisher collections are shown.
    let (games_tx, games_rx) = std::sync::mpsc::channel();
    if !cfg.mint_program_v3.trim().is_empty() {
        let games_url = faucet_url.to_owned();
        let mint_v4 = cfg.mint_program_v4.trim().to_owned();
        std::thread::spawn(move || {
            let _ = games_tx.send(crate::finisher::get_games(&games_url, &mint_v4));
        });
    } else {
        drop(games_tx);
    }
    let url = faucet_url.to_owned();
    let Some(raw) = rpc::run_within(budget * 2 / 3, move || faucet::get_collections(&url)) else {
        return json!({ "ok": false, "error": LIST_FAUCET_SLOW_MESSAGE });
    };
    if raw["ok"].as_bool() != Some(true) {
        return raw;
    }
    let games = games_rx
        .recv_timeout((budget * 2 / 3).saturating_sub(started.elapsed()))
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
    let entries = raw["collections"].as_array().cloned().unwrap_or_default();
    // Only a collection's config account changes (its minted count). The NFT definition and the
    // creator's room marker never change once they exist, so they are read once per session:
    // the list then costs one read per collection instead of three.
    let configs: BTreeSet<String> = entries
        .iter()
        .filter_map(|e| e.get("config").and_then(Value::as_str))
        .filter_map(|c| parse_account_b58(c).ok())
        .chain(games.iter().map(|g| g.config.clone()))
        .chain(
            games
                .iter()
                .filter_map(|g| g.completion.as_ref().map(|c| c.config.clone())),
        )
        .chain(
            games
                .iter()
                .filter_map(|g| g.finisher.as_ref().map(|f| f.config.clone())),
        )
        .collect();
    let known = known_mints()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let view = |acct: &str, prog: &str| {
        // Not made by this mint program: no need to ask the chain again.
        if known.get(acct).is_some_and(|mint| mint != prog) {
            return Ok(None);
        }
        cached_actor_state(&configs, acct, prog, |a, p| reader.read(a, p))
    };
    let mut check = verify_listed_entries_with(cfg, &entries, &view);
    // Finisher collections first, each game's Completion one right after it (0.8.1); one listed
    // in both lists shows once, as a Finisher one.
    // A game's earlier Finisher collection (0.9.0: the plain pair, when the row's `finisher` one
    // is the one claimed into) is left out, also from the faucet's list, unless one is held.
    let earlier: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let finishers: Vec<VerifiedCollection> = in_parallel(&games, |g| {
        let mut out = Vec::new();
        let current = verify_finisher_game_with(cfg, g, |a, p| view(a, p)).ok();
        let moved_on = current.as_ref().is_some_and(|c| c.config != g.config);
        out.extend(current);
        if moved_on {
            earlier
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(g.config.clone());
            if held.contains(&g.config) {
                let old =
                    verify_finisher_pair_with(cfg, g, &g.config, &g.collection, |a, p| view(a, p));
                if let Ok(mut old) = old {
                    if let Some(info) = old.finisher.as_mut() {
                        info.earlier = true;
                    }
                    out.push(old);
                }
            }
        }
        if g.completion.is_some() {
            out.extend(verify_completion_game_with(cfg, g, |a, p| view(a, p)).ok());
        }
        out
    })
    .into_iter()
    .flatten()
    .collect();
    let earlier = earlier.into_inner().unwrap_or_else(|e| e.into_inner());
    check
        .verified
        .retain(|c| !earlier.contains(&c.config) || held.contains(&c.config));
    let finisher_count = finishers.len();
    if !finishers.is_empty() {
        check
            .verified
            .retain(|c| !finishers.iter().any(|f| f.config == c.config));
        let mut all = finishers;
        all.append(&mut check.verified);
        check.verified = all;
    }
    known_mints()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .extend(
            check
                .verified
                .iter()
                .map(|c| (c.config.clone(), c.mint_program.clone())),
        );
    if check.verified.is_empty() && check.unreachable > 0 {
        return json!({
            "ok": false,
            "error": LIST_UNREACHABLE_MESSAGE,
            "dropped": check.dropped,
            "unreachable": check.unreachable
        });
    }
    json!({
        "ok": true,
        "collections": check.verified,
        "finisher_games": finisher_count,
        "dropped": check.dropped,
        "unreachable": check.unreachable,
        "create_amount": raw["create_amount"],
        "claim_amount": raw["claim_amount"],
        "creates_per_account": raw["creates_per_account"],
        "per_copy": per_copy_offer(cfg, &raw, helper_ready)
    })
}

// ── Persisted local state (held copies + resumable create) ───────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct HeldCopyRecord {
    pub config: String,
    pub definition: String,
    pub name: String,
    pub uri: String,
    pub holding: String,
    pub copy_number: u64,
    pub tx: String,
    pub block: u64,
    /// The mint program the copy was claimed from ("" = `mint_program`, as before 0.7.0).
    #[serde(default)]
    pub mint_program: String,
    /// Mint v2: `copy_number` comes from the on-chain copy record, and the collection may show
    /// one picture per copy (`uri#copy_number`).
    #[serde(default)]
    pub records_copies: bool,
    /// Mint v4 (0.8.1): the note the minter wrote on this copy, as its copy record has it (hex,
    /// at most 1,024 bytes). Checked again ([`parse_completion_note`]) each time it is shown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note_hex: String,
    /// Mint v4: the copy record was read for its note. A record never changes once printed, so
    /// it is read once.
    #[serde(default)]
    pub note_read: bool,
    /// A copy the referee printed (0.9.0): the transaction that opened its holding, from which
    /// the block it was printed in is looked for ([`find_print_block_with`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub holding_tx: String,
    /// The blocks after its holding opened were searched for its print (found or not): it is
    /// searched once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub block_read: bool,
}

impl HeldCopyRecord {
    /// The checked note of a Completion copy (None: no note, or one that fails a check).
    pub fn completion_note(&self) -> Option<CompletionNote> {
        if self.note_hex.is_empty() {
            return None;
        }
        parse_completion_note(&hex::decode(&self.note_hex).ok()?)
    }

    /// A game NFT's labelled rows (note v2, 0.9.0); empty when it has none that read.
    pub fn note_rows(&self) -> Vec<(String, String)> {
        if self.note_hex.is_empty() {
            return Vec::new();
        }
        hex::decode(&self.note_hex)
            .map(|b| parse_note_rows(&b))
            .unwrap_or_default()
    }

    /// Whether the block it was printed in is still to be looked for on chain: a copy the
    /// referee printed (no claim transaction of this wallet's), not searched yet. A block the
    /// referee's list gave is only a stand-in until then: the chain's answer wins (0.9.0; a
    /// referee can keep a block the testnet later replaced).
    pub fn wants_print_block(&self) -> bool {
        self.tx.is_empty() && !self.block_read && !self.holding.is_empty()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingCreateState {
    pub name: String,
    pub copies: u64,
    #[serde(default)]
    pub picture_path: String,
    #[serde(default)]
    pub pasted_cid: String,
    /// `faucet` | `upload` | `init` | `list`
    pub step: String,
    #[serde(default)]
    pub faucet_tx: Option<String>,
    #[serde(default)]
    pub cid: Option<String>,
    #[serde(default)]
    pub uri: Option<String>,
    #[serde(default)]
    pub piece_txs: BTreeMap<u32, String>,
    #[serde(default)]
    pub staging: Option<String>,
    #[serde(default)]
    pub salt: Option<String>,
    #[serde(default)]
    pub config: Option<String>,
    #[serde(default)]
    pub definition: Option<String>,
    #[serde(default)]
    pub master: Option<String>,
    #[serde(default)]
    pub init_tx: Option<String>,
    /// Balance the room account must reach once a faucet payout lands (set while waiting).
    #[serde(default)]
    pub funds_target: Option<String>,
    /// What the whole create needs in the room account (0.7.1): Resume accepts a balance of at
    /// least this, not only the exact `funds_target`, and shows the shortfall.
    #[serde(default)]
    pub funds_need: Option<String>,
    /// The room account's balance just before the faucet was asked (0.7.1): any rise above it
    /// means the payout arrived, even when a fee was spent from the account in between.
    #[serde(default)]
    pub funds_floor: Option<String>,
    /// Id of the faucet `/create` request, saved before it is sent and reused on every retry
    /// (0.7.1). Set while `faucet_tx` is None, it means an ask whose answer was lost: Resume
    /// waits for the balance before it asks again, and the create is never cleared on its own.
    #[serde(default)]
    pub faucet_request: Option<String>,
    /// The mint program this collection is made on, chosen when the create starts (None: the
    /// network's `mint_program`, as before 0.7.0). Resume keeps it, so the addresses never move.
    #[serde(default)]
    pub mint_program: Option<String>,
    /// One picture per copy: the picture files in copy order (empty = one picture for all).
    #[serde(default)]
    pub pictures: Vec<String>,
    /// Pictures already stored, by index, so Resume never pays to store one twice.
    #[serde(default)]
    pub picture_uris: BTreeMap<u32, String>,
    /// When the collection itself was about to be sent, saved first (0.8.3; 0: it wasn't, or
    /// surely nothing went out). The first Resume after a cut only says it may still arrive.
    #[serde(default)]
    pub init_sent_ms: u64,
}

/// Folder (in the data folder) for the unfinished create's upload progress files.
pub const CREATE_UPLOAD_DIR: &str = "collection-upload";

/// Refusal when a new create is asked for while one is unfinished.
pub const PENDING_CREATE_MESSAGE: &str = "Finish or discard the collection you started first.";

/// Serialises every load-change-save of `collections_state.json` in this process.
static STATE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CollectionsLocalState {
    #[serde(default)]
    pub copies: Vec<HeldCopyRecord>,
    #[serde(default)]
    pub pending_create: Option<PendingCreateState>,
}

impl CollectionsLocalState {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("collections_state.json");
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        let path = data_dir.join("collections_state.json");
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| format!("encode collections state: {e}"))?;
        write_private_atomic(&path, &bytes)
    }

    /// Loads, changes and saves the state under one lock. Every writer goes through here (the
    /// create job, a claim, the list's copy-number fill, Discard), so none of them can save an
    /// old copy over another's newer change, such as a picture the create job just stored.
    pub fn update<R>(data_dir: &Path, change: impl FnOnce(&mut Self) -> R) -> Result<R, String> {
        let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut st = Self::load(data_dir);
        let out = change(&mut st);
        st.save(data_dir)?;
        Ok(out)
    }

    /// Sets the unfinished create (None: clears it, with its upload progress files), leaving the
    /// held copies as they are on disk.
    pub fn set_pending_create(
        data_dir: &Path,
        pending: Option<PendingCreateState>,
    ) -> Result<(), String> {
        let clearing = pending.is_none();
        Self::update(data_dir, |st| st.pending_create = pending)?;
        if clearing {
            let _ = std::fs::remove_dir_all(data_dir.join(CREATE_UPLOAD_DIR));
        }
        Ok(())
    }

    /// Starts a new create unless one is already unfinished (checked under the lock, so two
    /// presses can't both start one). False: one is unfinished; nothing changed.
    pub fn start_pending_create(
        data_dir: &Path,
        pending: PendingCreateState,
    ) -> Result<bool, String> {
        Self::update(data_dir, |st| {
            if st.pending_create.is_some() {
                return false;
            }
            st.pending_create = Some(pending);
            true
        })
    }

    pub fn record_copy(&mut self, rec: HeldCopyRecord) {
        if let Some(existing) = self.copies.iter_mut().find(|c| c.config == rec.config) {
            // The same copy recorded again keeps the block its print was found in (0.9.0).
            let kept = (existing.holding == rec.holding && rec.block == 0)
                .then_some((existing.block, existing.block_read));
            *existing = rec;
            if let Some((block, read)) = kept {
                existing.block = block;
                existing.block_read |= read;
            }
        } else {
            self.copies.push(rec);
        }
    }
}

/// A copy as the app lists it.
pub(crate) fn held_view(rec: &HeldCopyRecord, held: bool, unchecked: bool) -> Value {
    json!({
        "config": rec.config,
        "definition": rec.definition,
        "name": rec.name,
        "uri": rec.uri,
        "holding": rec.holding,
        "copy_number": rec.copy_number,
        "tx": rec.tx,
        "block": rec.block,
        "records_copies": rec.records_copies,
        // A Completion copy's note (0.8.1): its character, picture, score, time and
        // lives lost; null when it has none or it fails a check.
        "completion": rec.completion_note().map(|n| n.view()),
        "verified_on_chain": held,
        "unchecked": unchecked
    })
}

/// Re-checks every locally recorded copy on chain via `getAccountView(holding, nft_program)`,
/// leaving out copies the chain says are not held. A copy whose read failed stays, marked
/// `"unchecked": true`, since nothing says it is gone.
pub fn verify_held_copies_with<F>(
    nft_program: &str,
    copies: &[HeldCopyRecord],
    mut view: F,
) -> Vec<Value>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let mut out = Vec::new();
    for rec in copies {
        let read = view(&rec.holding, nft_program);
        let unchecked = read.is_err();
        let held = read.ok().flatten().is_some_and(|bytes| {
            decode_nft_copy(&bytes)
                .ok()
                .flatten()
                .is_some_and(|c| c.owned && c.definition_id == rec.definition)
        });
        if held || unchecked {
            out.push(held_view(rec, held, unchecked));
            // A game NFT's labelled rows (note v2, 0.9.0): only on a copy that has some.
            let rows = rec.note_rows();
            if !rows.is_empty() {
                if let Some(last) = out.last_mut() {
                    last["rows"] = rows_view(&rows);
                }
            }
        }
    }
    out
}

/// What a collection claim's holding account shows on chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldingCheck {
    /// It holds a copy of the collection's definition: the claim landed.
    OwnsCopy,
    /// It holds nothing (no NFT state yet, or a holding of this definition with no copy in it):
    /// a new claim may print into it.
    Empty,
    /// It holds something else, so a new claim must not use it.
    Other,
}

/// Reads `holding` under the NFT program: has a claim of `definition` landed in it? A failed
/// read is an error (nothing is known then).
pub fn check_claim_holding_with<F>(
    nft_program: &str,
    holding: &str,
    definition: &str,
    mut view: F,
) -> Result<HoldingCheck, String>
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let Some(bytes) = view(holding, nft_program)?.filter(|b| !b.is_empty()) else {
        return Ok(HoldingCheck::Empty);
    };
    Ok(match decode_nft_copy(&bytes) {
        Ok(Some(c)) if c.definition_id == definition && c.owned => HoldingCheck::OwnsCopy,
        Ok(Some(c)) if c.definition_id == definition => HoldingCheck::Empty,
        _ => HoldingCheck::Other,
    })
}

/// Fills the copy number of mint v2 copies recorded without one (a claim that landed after the
/// app stopped waiting) from their on-chain copy records, and the note of mint v4 copies whose
/// record wasn't read yet (0.8.1). True if any changed.
pub fn fill_missing_copy_numbers_with<F>(
    cfg: &NetworkConfig,
    copies: &mut [HeldCopyRecord],
    mut view: F,
) -> bool
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let mut changed = false;
    let mint_v4 = cfg.mint_program_v4.trim();
    for rec in copies.iter_mut() {
        let wants_note =
            !mint_v4.is_empty() && rec.mint_program.trim() == mint_v4 && !rec.note_read;
        if wants_note {
            if let Some((n, note)) =
                read_copy_record_with(mint_v4, &rec.config, &rec.holding, &mut view)
            {
                if rec.copy_number == 0 {
                    rec.copy_number = n;
                }
                rec.note_hex = hex::encode(note);
                rec.note_read = true;
                changed = true;
            }
            continue;
        }
        if !rec.records_copies || rec.copy_number != 0 {
            continue;
        }
        let mint = if rec.mint_program.trim().is_empty() {
            cfg.mint_program_v2.trim()
        } else {
            rec.mint_program.trim()
        };
        if mint.is_empty() {
            continue;
        }
        if let Some(n) = read_copy_number_with(mint, &rec.config, &rec.holding, &mut view) {
            rec.copy_number = n;
            changed = true;
        }
    }
    changed
}

/// Copies the copy numbers found in `found` into `copies` where `copies` still has none (same
/// collection and holding), and a note read for a copy whose note wasn't (0.8.1). Nothing else
/// in `copies` changes.
pub fn merge_copy_numbers(copies: &mut [HeldCopyRecord], found: &[HeldCopyRecord]) {
    for rec in copies.iter_mut() {
        let Some(f) = found
            .iter()
            .find(|f| f.config == rec.config && f.holding == rec.holding)
        else {
            continue;
        };
        if rec.copy_number == 0 && f.copy_number != 0 {
            rec.copy_number = f.copy_number;
        }
        if !rec.note_read && f.note_read {
            rec.note_hex = f.note_hex.clone();
            rec.note_read = true;
        }
    }
}

// ── The block a referee-printed copy was printed in (0.9.0) ───────────────────

/// Most blocks read, from the one its holding was opened in, to find where the referee printed
/// a copy. The referee prints within a minute or two of a claim (seen: two to three blocks later).
pub const PRINT_BLOCK_SCAN: u64 = 240;

/// What looking for a copy's print block gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintBlock {
    /// The first block from its holding's that names its copy record: the print.
    Found(u64),
    /// Not in the [`PRINT_BLOCK_SCAN`] blocks read: not looked for again.
    Absent,
    /// The chain hasn't made all of those blocks yet: looked for again later.
    Later,
}

/// Looks for the block a copy was printed in: the first block from `from` (the block its holding
/// was opened in) whose bytes hold its copy record's account id (`record`): the print writes
/// that account, and the holding's open can't name it. At most [`PRINT_BLOCK_SCAN`] blocks are
/// read, none past `tip`; `block(n)` gives block `n`'s bytes. A failed read is an error.
pub fn find_print_block_with<B>(
    record: &[u8; 32],
    from: u64,
    tip: u64,
    mut block: B,
) -> Result<PrintBlock, String>
where
    B: FnMut(u64) -> Result<Option<Vec<u8>>, String>,
{
    if from == 0 {
        return Ok(PrintBlock::Absent);
    }
    let last = from.saturating_add(PRINT_BLOCK_SCAN - 1);
    for n in from..=last.min(tip) {
        if let Some(bytes) = block(n)? {
            if bytes.windows(32).any(|w| w == record) {
                return Ok(PrintBlock::Found(n));
            }
        }
    }
    Ok(if tip < last {
        PrintBlock::Later
    } else {
        PrintBlock::Absent
    })
}

/// The chain reads [`print_block_for`] makes.
pub trait BlockReads {
    /// The block a transaction is in (None: not seen).
    fn tx_block(&mut self, tx: &str) -> Result<Option<u64>, String>;
    /// The newest block's number.
    fn tip(&mut self) -> Result<u64, String>;
    /// A block's bytes (None: no such block).
    fn block(&mut self, n: u64) -> Result<Option<Vec<u8>>, String>;
}

/// The network's RPC, each read within `within`.
pub struct RpcBlockReads {
    pub rpc_url: String,
    pub within: Duration,
}

impl BlockReads for RpcBlockReads {
    fn tx_block(&mut self, tx: &str) -> Result<Option<u64>, String> {
        let v = rpc::raw_rpc_call_within(
            &self.rpc_url,
            "getTransaction",
            json!([tx.trim()]),
            self.within,
        )?;
        Ok(v.as_array()
            .and_then(|a| a.get(1))
            .and_then(Value::as_u64)
            .filter(|b| *b > 0))
    }

    fn tip(&mut self) -> Result<u64, String> {
        rpc::raw_rpc_call_within(&self.rpc_url, "getLastBlockId", json!([]), self.within)?
            .as_u64()
            .ok_or_else(|| "getLastBlockId: not a number".to_owned())
    }

    fn block(&mut self, n: u64) -> Result<Option<Vec<u8>>, String> {
        use base64::Engine as _;
        let v = rpc::raw_rpc_call_within(&self.rpc_url, "getBlock", json!([n]), self.within)?;
        let Some(text) = v.as_str() else {
            return Ok(None);
        };
        base64::engine::general_purpose::STANDARD
            .decode(text)
            .map(Some)
            .map_err(|_| format!("getBlock({n}): not base64"))
    }
}

/// Looks for the block a referee-printed copy (`rec`) was printed in, from the block of
/// `holding_tx` (the transaction that opened its holding). Needs its mint program, config and
/// holding; anything missing is [`PrintBlock::Absent`].
pub fn print_block_for<R: BlockReads>(
    rec: &HeldCopyRecord,
    holding_tx: &str,
    reads: &mut R,
) -> Result<PrintBlock, String> {
    let mint = rec.mint_program.trim();
    if holding_tx.trim().is_empty() || mint.is_empty() {
        return Ok(PrintBlock::Absent);
    }
    let Ok(record) = copy_pda(mint, &rec.config, &rec.holding).and_then(|a| decode_b58_32(&a))
    else {
        return Ok(PrintBlock::Absent);
    };
    let Some(from) = reads.tx_block(holding_tx)? else {
        // Its holding's transaction isn't seen (yet, or any more): looked for again later.
        return Ok(PrintBlock::Later);
    };
    let tip = reads.tip()?;
    find_print_block_with(&record, from, tip, |n| reads.block(n))
}

/// The transaction that opened `rec`'s holding: its own, else its game claim's (claims saved
/// before 0.9.0 keep it there).
pub fn holding_tx_of(rec: &HeldCopyRecord, claims: &[crate::finisher::FinisherClaim]) -> String {
    if !rec.holding_tx.trim().is_empty() {
        return rec.holding_tx.trim().to_owned();
    }
    claims
        .iter()
        .find(|c| c.holding == rec.holding && !c.holding_tx.trim().is_empty())
        .map(|c| c.holding_tx.trim().to_owned())
        .unwrap_or_default()
}

/// Looks for the print block of every held copy that wants one ([`HeldCopyRecord::wants_print_block`])
/// and has a holding transaction, saving each answer into the state as it is on disk then. True
/// if any changed.
pub fn fill_print_blocks_with<R: BlockReads>(data_dir: &Path, reads: &mut R) -> bool {
    keep_claim_holding_txs(data_dir);
    let claims = crate::finisher::FinisherLocalState::load(data_dir).claims;
    let wanted: Vec<(HeldCopyRecord, String)> = CollectionsLocalState::load(data_dir)
        .copies
        .into_iter()
        .filter(HeldCopyRecord::wants_print_block)
        .map(|rec| {
            let tx = holding_tx_of(&rec, &claims);
            (rec, tx)
        })
        .filter(|(_, tx)| !tx.is_empty())
        .collect();
    let mut changed = false;
    for (rec, tx) in wanted {
        let found = match print_block_for(&rec, &tx, reads) {
            Ok(PrintBlock::Found(n)) => Some(n),
            Ok(PrintBlock::Absent) => None,
            Ok(PrintBlock::Later) | Err(_) => continue,
        };
        let _ = CollectionsLocalState::update(data_dir, |st| {
            if let Some(r) = st
                .copies
                .iter_mut()
                .find(|r| r.config == rec.config && r.holding == rec.holding && !r.block_read)
            {
                // The chain's block replaces one the referee's list gave; a print not found
                // keeps the list's.
                if let Some(n) = found {
                    r.block = n;
                }
                r.block_read = true;
                if r.holding_tx.is_empty() {
                    r.holding_tx = tx.clone();
                }
            }
        });
        changed = true;
    }
    changed
}

static PRINT_BLOCKS_RUNNING: AtomicUsize = AtomicUsize::new(0);

/// [`fill_print_blocks_with`] over the network's RPC, in the background (one at a time), so no
/// Collections call waits for it. Started when a copy lands and when held copies are listed; it
/// does nothing when no copy wants a block.
pub fn spawn_print_block_fill(data_dir: &Path, cfg: &NetworkConfig) {
    let rpc_url = cfg.rpc.trim().to_owned();
    if rpc_url.is_empty() {
        return;
    }
    let wants = CollectionsLocalState::load(data_dir)
        .copies
        .iter()
        .any(HeldCopyRecord::wants_print_block);
    if !wants || PRINT_BLOCKS_RUNNING.swap(1, Ordering::SeqCst) == 1 {
        return;
    }
    let dir = data_dir.to_path_buf();
    std::thread::spawn(move || {
        let mut reads = RpcBlockReads {
            rpc_url,
            within: READ_TIMEOUT,
        };
        let _ = fill_print_blocks_with(&dir, &mut reads);
        PRINT_BLOCKS_RUNNING.store(0, Ordering::SeqCst);
    });
}

/// Saves a claim's holding transaction on the held copy of its holding (0.9.0), so the block
/// it was printed in can still be looked for after a new claim of the game takes the claim's
/// place ([`crate::finisher::fresh_after_landed`] keeps no holding). No chain reads.
pub fn keep_claim_holding_txs(data_dir: &Path) {
    let claims = crate::finisher::FinisherLocalState::load(data_dir).claims;
    let missing =
        |r: &HeldCopyRecord| r.holding_tx.is_empty() && !holding_tx_of(r, &claims).is_empty();
    if !CollectionsLocalState::load(data_dir)
        .copies
        .iter()
        .any(missing)
    {
        return;
    }
    let _ = CollectionsLocalState::update(data_dir, |st| {
        for r in st.copies.iter_mut() {
            if missing(r) {
                r.holding_tx = holding_tx_of(r, &claims);
            }
        }
    });
}

/// Gives a held copy of `collection` (an NFT definition) that the referee printed (no claim
/// transaction of this wallet's) the block the referee's list says (0.9.0), when it has none
/// yet. That block shows until the chain is read once: the chain's block then wins, and the
/// list's stays only when the chain can't name one.
pub fn fill_blocks_from_list(
    data_dir: &Path,
    collection: &str,
    listed: &[crate::finisher::PrintedCopy],
) {
    let state = CollectionsLocalState::load(data_dir);
    let wants = |r: &HeldCopyRecord| {
        r.definition == collection
            && r.block == 0
            && r.tx.is_empty()
            && listed.iter().any(|c| c.holding == r.holding && c.block > 0)
    };
    if !state.copies.iter().any(wants) {
        return;
    }
    let _ = CollectionsLocalState::update(data_dir, |st| {
        for r in st.copies.iter_mut() {
            if !wants(r) {
                continue;
            }
            if let Some(c) = listed
                .iter()
                .find(|c| c.holding == r.holding && c.block > 0)
            {
                r.block = c.block;
            }
        }
    });
}

pub fn load_verified_local_state(data_dir: &Path, cfg: &NetworkConfig) -> Value {
    load_verified_local_state_within(data_dir, cfg, READ_BUDGET)
}

/// [`load_verified_local_state`] within `budget`: copies it has no time for are `unchecked`.
pub fn load_verified_local_state_within(
    data_dir: &Path,
    cfg: &NetworkConfig,
    budget: Duration,
) -> Value {
    let state = CollectionsLocalState::load(data_dir);
    // The block a referee-printed copy was printed in is looked for apart (0.9.0), never within
    // this call's time.
    spawn_print_block_fill(data_dir, cfg);
    let reader = BudgetReader::new(cfg, budget);
    let read = |acct: &str, prog: &str| reader.read(acct, prog);
    let claims = crate::finisher::FinisherLocalState::load(data_dir).claims;
    let checked = in_parallel(&state.copies, |rec| {
        // That look still has this copy's block to find (0.9.0): the app lists its copies again,
        // quietly, until the block shows. A copy with no holding transaction known can't be
        // looked for, so it isn't waited on.
        let pending = rec.wants_print_block() && !holding_tx_of(rec, &claims).is_empty();
        let mut rec = [rec.clone()];
        let filled = fill_missing_copy_numbers_with(cfg, &mut rec, read);
        let mut copies = verify_held_copies_with(cfg.nft_program.trim(), &rec, read);
        for shown in copies.iter_mut() {
            shown["block_pending"] = json!(pending);
        }
        (filled.then_some(rec), copies)
    });
    let mut found = Vec::new();
    let mut copies = Vec::new();
    for (filled, shown) in checked {
        found.extend(filled.into_iter().flatten());
        copies.extend(shown);
    }
    if !found.is_empty() {
        // The chain reads above take time: write back only the numbers found, into the state as
        // it is on disk now, so a create job's newer progress is never overwritten.
        let _ = CollectionsLocalState::update(data_dir, |st| {
            merge_copy_numbers(&mut st.copies, &found)
        });
    }
    // Copies made from a prompt (0.10.0): their own file, as a wallet may hold many of one
    // collection.
    copies.extend(crate::mints::copies_with(data_dir, cfg, read));
    copies.extend(crate::drawn::copies_with(data_dir, cfg, read));
    json!({
        "ok": true,
        "copies": copies,
        "pending_create": state.pending_create
    })
}

pub fn validate_collection_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Enter a collection name.".to_owned());
    }
    if name.len() > MAX_COLLECTION_NAME_BYTES {
        return Err(format!(
            "Collection name is {} bytes (maximum is {MAX_COLLECTION_NAME_BYTES} bytes).",
            name.len()
        ));
    }
    if name.chars().any(char::is_control) {
        return Err("Collection name cannot contain control characters.".to_owned());
    }
    Ok(())
}

#[cfg(test)]
#[path = "traits_tests.rs"]
mod traits_tests;
