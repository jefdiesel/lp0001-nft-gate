// SPDX-License-Identifier: MIT OR Apache-2.0
//! On-chain verification, Borsh decoders, and persisted local state for Pioneers Collections.
//!
//! Treats the faucet's `/collections` list as untrusted: caps at 200 entries and re-reads every
//! collection's `MintState`, `NftState::Definition`, PDA consistency, and creator's room
//! `ActorMarker` directly on chain via `getAccountView`, dropping any entry that fails.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::config::{parse_account_b58, write_private_atomic, NetworkConfig};
use crate::faucet;
use crate::rpc;

pub const MAX_LISTED_COLLECTIONS: usize = 200;
pub const MAX_COLLECTION_COPIES: u128 = 11_111;
pub const MAX_COLLECTION_NAME_BYTES: usize = 64;
pub const MAX_COLLECTION_URI_BYTES: usize = 256;
pub const MAX_COLLECTION_CREATORS_BYTES: usize = 256;

const LEE_PDA_PREFIX: &[u8] = b"/LEE/v0.2/AccountId/PDA/\0\0\0\0\0\0\0\0";
const DOMAIN_MINT_CONFIG: &[u8] = b"lp0001/pioneers/mint/config/v1:";
const DOMAIN_MINT_DEFINITION: &[u8] = b"lp0001/pioneers/mint/definition/v1:";
const DOMAIN_MINT_MASTER: &[u8] = b"lp0001/pioneers/mint/master/v1:";
const DOMAIN_ROOM_ACTOR: &[u8] = b"lp0001/pioneers/room/actor/v1:";

const MINT_STATE_VERSION: u8 = 1;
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

fn derive_pda(program: &[u8; 32], seed: &[u8; 32]) -> String {
    let raw = sha256_parts(&[LEE_PDA_PREFIX, program, seed]);
    bs58::encode(raw).into_string()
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

fn read_exact<'a>(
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

fn read_str(bytes: &[u8], pos: &mut usize, max_len: usize, label: &str) -> Result<String, String> {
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
    if version != MINT_STATE_VERSION {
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
    let params = json!([{
        "account_id": account_id,
        "program_account_id": program_id
    }]);
    let account = rpc::raw_rpc_call(rpc_url, "getAccountView", params)?;
    if account.is_null() {
        return Ok(None);
    }
    let states = match account.get("data").and_then(|d| d.get("actor_states")) {
        Some(v) => v,
        None => return Ok(None),
    };
    let raw = match states.get(program_id) {
        Some(v) => v,
        None => return Ok(None),
    };
    let Some(arr) = raw.as_array() else {
        return Ok(None);
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(n) = item.as_u64() else {
            return Ok(None);
        };
        if n > 255 {
            return Ok(None);
        }
        out.push(n as u8);
    }
    if out.is_empty() {
        Ok(None)
    } else {
        Ok(Some(out))
    }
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
    let mint_prog = cfg.mint_program.trim();
    let nft_prog = cfg.nft_program.trim();
    let room_prog = cfg.room_program.trim();
    if mint_prog.is_empty() || nft_prog.is_empty() || room_prog.is_empty() {
        return Err("Network programs are not configured.".to_owned());
    }

    let mint_raw = view(&config_id, mint_prog)?
        .ok_or_else(|| "Mint config account was not found on chain.".to_owned())?;
    let ms =
        decode_mint_state(&mint_raw)?.ok_or_else(|| "Mint config account is empty.".to_owned())?;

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
    if ms.supply < 2 || ms.supply - 1 > MAX_COLLECTION_COPIES {
        return Err("Collection supply is out of bounds.".to_owned());
    }
    if ms.name.trim().is_empty() || ms.name.chars().any(char::is_control) {
        return Err("Collection name is invalid.".to_owned());
    }

    let def_raw = view(&ms.definition, nft_prog)?
        .ok_or_else(|| "Collection NFT definition was not found on chain.".to_owned())?;
    let def = decode_nft_definition(&def_raw)?
        .ok_or_else(|| "Collection NFT definition is empty.".to_owned())?;
    if def.name != ms.name || def.uri != ms.uri || def.printable_supply != ms.supply {
        return Err("Collection NFT definition does not match MintState.".to_owned());
    }

    let marker_addr = actor_marker_pda(room_prog, &ms.treasury)?;
    let marker_raw = view(&marker_addr, room_prog)?
        .ok_or_else(|| "Collection creator has not entered the room.".to_owned())?;
    if !decode_actor_marker_valid(&marker_raw) {
        return Err("Collection creator room marker is invalid.".to_owned());
    }

    let copies = (ms.supply - 1) as u64;
    Ok(VerifiedCollection {
        config: config_id,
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
    })
}

/// Verifies up to [`MAX_LISTED_COLLECTIONS`] (200) raw faucet entries on chain via `view`,
/// newest first (the faucet appends new collections at the end), dropping duplicates and any
/// entry that fails on-chain verification.
pub fn verify_listed_entries_with<F>(
    cfg: &NetworkConfig,
    entries: &[Value],
    mut view: F,
) -> (Vec<VerifiedCollection>, usize)
where
    F: FnMut(&str, &str) -> Result<Option<Vec<u8>>, String>,
{
    let mut verified = Vec::new();
    let mut seen = BTreeSet::new();
    let mut dropped = 0usize;

    for entry in entries.iter().rev().take(MAX_LISTED_COLLECTIONS) {
        let Some(cfg_str) = entry.get("config").and_then(Value::as_str) else {
            dropped += 1;
            continue;
        };
        let listed_at = entry
            .get("listed_at")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let canonical = match parse_account_b58(cfg_str) {
            Ok(c) => c,
            Err(_) => {
                dropped += 1;
                continue;
            }
        };
        if !seen.insert(canonical.clone()) {
            dropped += 1;
            continue;
        }
        match verify_collection_with(cfg, &canonical, listed_at, &mut view) {
            Ok(col) => verified.push(col),
            Err(_) => dropped += 1,
        }
    }
    if entries.len() > MAX_LISTED_COLLECTIONS {
        dropped += entries.len() - MAX_LISTED_COLLECTIONS;
    }
    (verified, dropped)
}

type ReadCache = std::sync::Mutex<std::collections::BTreeMap<(String, String), Vec<u8>>>;

fn immutable_reads() -> &'static ReadCache {
    static CACHE: std::sync::OnceLock<ReadCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::BTreeMap::new()))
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

pub fn fetch_and_verify_collections(cfg: &NetworkConfig, faucet_url: &str) -> Value {
    let raw = faucet::get_collections(faucet_url);
    if raw["ok"].as_bool() != Some(true) {
        return raw;
    }
    let entries = raw["collections"].as_array().cloned().unwrap_or_default();
    let rpc_url = cfg.rpc.trim().to_owned();
    // Only a collection's config account changes (its minted count). The NFT definition and the
    // creator's room marker never change once they exist, so they are read once per session:
    // the list then costs one read per collection instead of three.
    let configs: BTreeSet<String> = entries
        .iter()
        .filter_map(|e| e.get("config").and_then(Value::as_str))
        .filter_map(|c| parse_account_b58(c).ok())
        .collect();
    let (verified, dropped) = verify_listed_entries_with(cfg, &entries, |acct, prog| {
        cached_actor_state(&configs, acct, prog, |a, p| {
            read_actor_state(&rpc_url, a, p)
        })
    });
    json!({
        "ok": true,
        "collections": verified,
        "dropped": dropped,
        "create_amount": raw["create_amount"],
        "claim_amount": raw["claim_amount"],
        "creates_per_account": raw["creates_per_account"]
    })
}

// ── Persisted local state (held copies + resumable create) ───────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HeldCopyRecord {
    pub config: String,
    pub definition: String,
    pub name: String,
    pub uri: String,
    pub holding: String,
    pub copy_number: u64,
    pub tx: String,
    pub block: u64,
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
}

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

    pub fn record_copy(&mut self, rec: HeldCopyRecord) {
        if let Some(existing) = self.copies.iter_mut().find(|c| c.config == rec.config) {
            *existing = rec;
        } else {
            self.copies.push(rec);
        }
    }
}

/// Re-checks every locally recorded copy on chain via `getAccountView(holding, nft_program)`,
/// keeping only copies verified owned on chain.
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
        let verified = match view(&rec.holding, nft_program) {
            Ok(Some(bytes)) => decode_nft_copy(&bytes)
                .ok()
                .flatten()
                .is_some_and(|c| c.owned && c.definition_id == rec.definition),
            _ => false,
        };
        if verified {
            out.push(json!({
                "config": rec.config,
                "definition": rec.definition,
                "name": rec.name,
                "uri": rec.uri,
                "holding": rec.holding,
                "copy_number": rec.copy_number,
                "tx": rec.tx,
                "block": rec.block,
                "verified_on_chain": true
            }));
        }
    }
    out
}

pub fn load_verified_local_state(data_dir: &Path, cfg: &NetworkConfig) -> Value {
    let state = CollectionsLocalState::load(data_dir);
    let rpc_url = cfg.rpc.trim().to_owned();
    let nft_prog = cfg.nft_program.trim();
    let copies = if nft_prog.is_empty() || rpc_url.is_empty() {
        Vec::new()
    } else {
        verify_held_copies_with(nft_prog, &state.copies, |acct, prog| {
            read_actor_state(&rpc_url, acct, prog)
        })
    };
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
