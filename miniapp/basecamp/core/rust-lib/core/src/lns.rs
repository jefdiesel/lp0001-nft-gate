// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only Logos Names (LNS) reverse lookup through the allowlisted `getAccountView` RPC.
//!
//! Matches the LNS registry v5–v8 layout (from `logos-names` SPEC.md / `registry.rs`):
//! 1. Reads `(account, lns_registry)` via `getAccountView` to fetch the reverse record
//!    (`version: u8` + Borsh `String` claimed name).
//! 2. Derives `(id, key)` via `Argon2id(name, "logos-names/v5", 64 MiB, 3 passes, 1 lane)`
//!    + SHA-256 domain separation (cached per name).
//! 3. Reads the name's forward record PDA via `getAccountView` (top-level or `label.parent`
//!    subname), verifies it is not past its 30-day grace period, and confirms that either
//!    the record's `owner_tag` matches `account` OR its AES-256-GCM sealed profile publishes
//!    `account`. Unconfirmed / spoofed reverse claims return `None`.
//! 4. Caches results per `(rpc, registry, account)` for the session. Refuses `Private/`
//!    account IDs so private accounts are never sent to the sequencer.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use argon2::{Algorithm, Argon2, Params, Version};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::rpc;

pub type AccountId = [u8; 32];

const PDA_PREFIX: &[u8] = b"/LEE/v0.2/AccountId/PDA/";
const DERIVATION_SALT: &[u8] = b"logos-names/v5";
const DERIVATION_MEMORY_KIB: u32 = 65_536;
const DERIVATION_PASSES: u32 = 3;
const DERIVATION_LANES: u32 = 1;
const ID_DOMAIN: &[u8] = b"logos-names/v5/id";
const KEY_DOMAIN: &[u8] = b"logos-names/v5/key";
const NAME_SEED_DOMAIN: &[u8] = b"logos-names/v5/name/";
const OWNER_TAG_DOMAIN: &[u8] = b"logos-names/v5/owner";
const TIER_ID_DOMAIN: &[u8] = b"logos-names/v7/tier/";
const SUBNAME_SEED_DOMAIN: &[u8] = b"logos-names/v7/subname/";
const RECORD_SEAL: &[u8] = b"logos-names/v5/record";

const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const MAX_SEALED_RECORD_LEN: usize = 12 * 1024;
const MAX_NAME_LEN: usize = 32;
const MAX_SUBNAME_LEN: usize = 62;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const GRACE_MS: u64 = 30 * DAY_MS;
const NEVER: u64 = u64::MAX;

const PRICE_TIER_5: u8 = 0;
const PRICE_TIER_6_7: u8 = 1;
const PRICE_TIER_8_PLUS: u8 = 2;

const MAX_DERIVE_CACHE: usize = 1_024;
const MAX_REVERSE_CACHE: usize = 2_048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Derived {
    pub id: [u8; 32],
    pub key: [u8; 32],
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    let out = h.finalize();
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&out);
    bytes
}

fn local_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn derive_cache() -> &'static Mutex<HashMap<String, Derived>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Derived>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn reverse_cache() -> &'static Mutex<HashMap<(String, String, String), Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, String, String), Option<String>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn derive(name: &str) -> Derived {
    if let Ok(c) = derive_cache().lock() {
        if let Some(found) = c.get(name) {
            return found.clone();
        }
    }
    let params = Params::new(
        DERIVATION_MEMORY_KIB,
        DERIVATION_PASSES,
        DERIVATION_LANES,
        Some(32),
    )
    .expect("Argon2 params are valid");
    let mut master = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(name.as_bytes(), DERIVATION_SALT, &mut master)
        .expect("Argon2 accepts these inputs");
    let derived = Derived {
        id: sha256(&[ID_DOMAIN, &master]),
        key: sha256(&[KEY_DOMAIN, &master]),
    };
    if let Ok(mut c) = derive_cache().lock() {
        if c.len() >= MAX_DERIVE_CACHE && !c.contains_key(name) {
            c.clear();
        }
        c.insert(name.to_owned(), derived.clone());
    }
    derived
}

pub fn pda(program: &AccountId, seed: &[u8; 32]) -> AccountId {
    let mut prefix = [0u8; 32];
    prefix[..PDA_PREFIX.len()].copy_from_slice(PDA_PREFIX);
    sha256(&[&prefix, program, seed])
}

pub fn price_tier_for_len(len: usize) -> u8 {
    if len <= 5 {
        PRICE_TIER_5
    } else if len <= 7 {
        PRICE_TIER_6_7
    } else {
        PRICE_TIER_8_PLUS
    }
}

pub fn tiered_id(base_id: &[u8; 32], tier: u8) -> [u8; 32] {
    sha256(&[TIER_ID_DOMAIN, &[tier], base_id])
}

pub fn slot_id(name: &str, base_id: &[u8; 32]) -> [u8; 32] {
    if split_subname(name).is_some() {
        *base_id
    } else {
        tiered_id(base_id, price_tier_for_len(name.len()))
    }
}

pub fn owner_tag(id: &[u8; 32], account: &AccountId) -> [u8; 32] {
    sha256(&[OWNER_TAG_DOMAIN, id, account])
}

pub fn record_address(program: &AccountId, id: &[u8; 32]) -> AccountId {
    pda(program, &sha256(&[NAME_SEED_DOMAIN, id]))
}

pub fn subname_record_address(
    program: &AccountId,
    parent_slot: &[u8; 32],
    sub_id: &[u8; 32],
) -> AccountId {
    pda(
        program,
        &sha256(&[SUBNAME_SEED_DOMAIN, parent_slot, sub_id]),
    )
}

pub fn is_valid_label(label: &str) -> bool {
    let bytes = label.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_NAME_LEN
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        && bytes[0] != b'-'
        && bytes[bytes.len() - 1] != b'-'
        && !bytes.windows(2).any(|w| w == b"--")
}

pub fn split_subname(name: &str) -> Option<(&str, &str)> {
    if name.len() > MAX_SUBNAME_LEN {
        return None;
    }
    let (label, parent) = name.split_once('.')?;
    if !is_valid_label(label) || !is_valid_label(parent) {
        return None;
    }
    Some((label, parent))
}

pub fn is_valid_name(name: &str) -> bool {
    if name.contains('.') {
        split_subname(name).is_some()
    } else {
        is_valid_label(name)
    }
}

pub fn parse_public_account(text: &str) -> Result<AccountId, String> {
    let trimmed = text.trim();
    if trimmed.starts_with("Private/") {
        return Err(
            "a private account has no public name; the wallet doesn't ask the network about it"
                .to_owned(),
        );
    }
    let bare = trimmed.strip_prefix("Public/").unwrap_or(trimmed);
    let bytes = bs58::decode(bare)
        .into_vec()
        .map_err(|_| format!("not an account ID: {trimmed}"))?;
    AccountId::try_from(bytes).map_err(|_| format!("not an account ID: {trimmed}"))
}

pub fn account_text(account: &AccountId) -> String {
    bs58::encode(account).into_string()
}

struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if n > self.bytes.len() {
            return Err("truncated record".to_owned());
        }
        let (head, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<usize, String> {
        let b: [u8; 4] = self.take(4)?.try_into().expect("4 bytes");
        Ok(u32::from_le_bytes(b) as usize)
    }

    fn u64(&mut self) -> Result<u64, String> {
        let b: [u8; 8] = self.take(8)?.try_into().expect("8 bytes");
        Ok(u64::from_le_bytes(b))
    }

    fn account(&mut self) -> Result<AccountId, String> {
        Ok(self.take(32)?.try_into().expect("32 bytes"))
    }

    fn byte_vec(&mut self) -> Result<&'a [u8], String> {
        let len = self.u32()?;
        self.take(len)
    }

    fn string(&mut self) -> Result<String, String> {
        String::from_utf8(self.byte_vec()?.to_vec()).map_err(|_| "invalid UTF-8".to_owned())
    }
}

pub fn decode_primary(bytes: &[u8]) -> Result<String, String> {
    let mut r = Reader { bytes };
    let _version = r.u8()?;
    r.string()
}

fn open_profile_account(key: &[u8; 32], sealed: &[u8], expected_name: &str) -> Option<AccountId> {
    if sealed.len() < NONCE_LEN + TAG_LEN || sealed.len() > MAX_SEALED_RECORD_LEN {
        return None;
    }
    let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
    let plaintext = Aes256Gcm::new_from_slice(key)
        .ok()?
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad: RECORD_SEAL,
            },
        )
        .ok()?;
    let mut r = Reader { bytes: &plaintext };
    let name = r.string().ok()?;
    if name != expected_name {
        return None;
    }
    let has_account = r.u8().ok()? != 0;
    if has_account {
        r.account().ok()
    } else {
        None
    }
}

struct TopLevelRecord {
    version: u8,
    owner: [u8; 32],
    expires: u64,
    sealed: Vec<u8>,
    generation: [u8; 32],
}

impl TopLevelRecord {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Reader { bytes };
        let version = r.u8()?;
        let owner = r.account()?;
        let expires = r.u64()?;
        let sealed = r.byte_vec()?.to_vec();
        let _claimed = version >= 6 && r.u8()? != 0;
        let generation = if version >= 7 {
            let _price_tier = r.u8()?;
            r.account()?
        } else {
            [0u8; 32]
        };
        Ok(Self {
            version,
            owner,
            expires,
            sealed,
            generation,
        })
    }

    fn gone(&self, now_ms: u64) -> bool {
        self.expires != NEVER && now_ms >= self.expires.saturating_add(GRACE_MS)
    }

    fn confirms(&self, name: &str, derived: &Derived, account: &AccountId) -> bool {
        let slot = slot_id(name, &derived.id);
        if self.owner == owner_tag(&slot, account) {
            return true;
        }
        if self.version < 7 && self.owner == owner_tag(&derived.id, account) {
            return true;
        }
        open_profile_account(&derived.key, &self.sealed, name) == Some(*account)
    }
}

fn actor_bytes(account_view: &Value, program_b58: &str) -> Result<Vec<u8>, String> {
    if account_view.is_null() {
        return Ok(Vec::new());
    }
    let data = &account_view["data"];
    let arr = data["actor_states"][program_b58]
        .as_array()
        .or_else(|| data["shards"][program_b58].as_array());
    match arr {
        None => Ok(Vec::new()),
        Some(values) => values
            .iter()
            .map(|v| {
                v.as_u64()
                    .and_then(|b| u8::try_from(b).ok())
                    .ok_or_else(|| "malformed account state from sequencer".to_owned())
            })
            .collect(),
    }
}

fn read_registry_state(
    rpc_url: &str,
    registry_b58: &str,
    account: &AccountId,
) -> Result<Vec<u8>, String> {
    let params = json!([{
        "account_id": account_text(account),
        "program_account_id": registry_b58
    }]);
    let res = rpc::raw_rpc_call(rpc_url, "getAccountView", params)?;
    actor_bytes(&res, registry_b58)
}

/// Resolves and verifies the LNS reverse name for `account_str` via `getAccountView` only.
/// Returns `Ok(Some(name))` if confirmed, `Ok(None)` if unset/unconfirmed/expired, or `Err`
/// if `account_str` is invalid/private or the RPC call fails.
pub fn reverse_lookup(
    rpc_url: &str,
    lns_registry: &str,
    account_str: &str,
) -> Result<Option<String>, String> {
    let account = parse_public_account(account_str)?;
    let reg_str = lns_registry.trim();
    if reg_str.is_empty() || rpc_url.trim().is_empty() {
        return Ok(None);
    }
    let Ok(registry) = parse_public_account(reg_str) else {
        return Ok(None);
    };
    let account_b58 = account_text(&account);
    let cache_key = (
        rpc_url.trim().to_owned(),
        reg_str.to_owned(),
        account_b58.clone(),
    );
    if let Ok(cache) = reverse_cache().lock() {
        if let Some(hit) = cache.get(&cache_key) {
            return Ok(hit.clone());
        }
    }

    let result = reverse_lookup_uncached(rpc_url.trim(), reg_str, &registry, &account)?;

    if let Ok(mut cache) = reverse_cache().lock() {
        if cache.len() >= MAX_REVERSE_CACHE && !cache.contains_key(&cache_key) {
            cache.clear();
        }
        cache.insert(cache_key, result.clone());
    }
    Ok(result)
}

fn reverse_lookup_uncached(
    rpc_url: &str,
    registry_b58: &str,
    registry: &AccountId,
    account: &AccountId,
) -> Result<Option<String>, String> {
    let reverse_bytes = read_registry_state(rpc_url, registry_b58, account)?;
    if reverse_bytes.is_empty() {
        return Ok(None);
    }
    let Ok(claimed) = decode_primary(&reverse_bytes) else {
        return Ok(None);
    };
    if !is_valid_name(&claimed) {
        return Ok(None);
    }
    let derived = derive(&claimed);
    let now = local_now_ms();

    if let Some((_, parent)) = split_subname(&claimed) {
        let parent_derived = derive(parent);
        let parent_slot = slot_id(parent, &parent_derived.id);
        let sub_addr = subname_record_address(registry, &parent_slot, &derived.id);
        let sub_bytes = read_registry_state(rpc_url, registry_b58, &sub_addr)?;
        if sub_bytes.is_empty() {
            return Ok(None);
        }
        let mut r = Reader { bytes: &sub_bytes };
        let Ok(_version) = r.u8() else {
            return Ok(None);
        };
        let Ok(owner) = r.account() else {
            return Ok(None);
        };
        let Ok(kind_tag) = r.u8() else {
            return Ok(None);
        };
        let revocable_parent_gen = match kind_tag {
            0 => None,
            1 => match r.account() {
                Ok(g) => Some(g),
                Err(_) => return Ok(None),
            },
            _ => return Ok(None),
        };
        let Ok(sealed) = r.byte_vec() else {
            return Ok(None);
        };
        if let Some(expected_gen) = revocable_parent_gen {
            let p_addr = record_address(registry, &parent_slot);
            let p_bytes = read_registry_state(rpc_url, registry_b58, &p_addr)?;
            if p_bytes.is_empty() {
                return Ok(None);
            }
            let Ok(parent_rec) = TopLevelRecord::decode(&p_bytes) else {
                return Ok(None);
            };
            if parent_rec.gone(now) || parent_rec.generation != expected_gen {
                return Ok(None);
            }
        }
        let confirmed = owner == owner_tag(&derived.id, account)
            || open_profile_account(&derived.key, sealed, &claimed) == Some(*account);
        return Ok(confirmed.then_some(claimed));
    }

    let slot = slot_id(&claimed, &derived.id);
    let rec_addr = record_address(registry, &slot);
    let rec_bytes = read_registry_state(rpc_url, registry_b58, &rec_addr)?;
    if rec_bytes.is_empty() {
        return Ok(None);
    }
    let Ok(record) = TopLevelRecord::decode(&rec_bytes) else {
        return Ok(None);
    };
    if record.gone(now) {
        return Ok(None);
    }
    Ok(record
        .confirms(&claimed, &derived, account)
        .then_some(claimed))
}

/// Availability status of a top-level LNS name label (1..=32 ASCII lowercase/digits/hyphens).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LnsNameStatus {
    /// Available to register on LNS (no active record, or expired past the 30-day grace period).
    Free,
    /// Currently registered in LNS (active or within the 30-day grace period).
    Taken,
    /// 1..=4 character names are locked in LNS and cannot be registered automatically.
    Locked,
}

impl LnsNameStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Taken => "taken",
            Self::Locked => "locked",
        }
    }
}

/// Checks forward LNS availability for a valid top-level `label` via `getAccountView` only.
///
/// - 1..=4 character labels return `Ok(LnsNameStatus::Locked)` immediately (no RPC call).
/// - 5..=32 character labels derive `(id, key)` (cached per label), read the top-level
///   record PDA, and return `Free` if empty or expired past the 30-day grace period, else `Taken`.
pub fn forward_status(
    rpc_url: &str,
    lns_registry: &str,
    label: &str,
) -> Result<LnsNameStatus, String> {
    if !is_valid_label(label) {
        return Err("invalid LNS label".to_owned());
    }
    if label.len() <= 4 {
        return Ok(LnsNameStatus::Locked);
    }
    let reg_str = lns_registry.trim();
    if reg_str.is_empty() || rpc_url.trim().is_empty() {
        return Err("LNS registry is not configured".to_owned());
    }
    let registry = parse_public_account(reg_str)?;
    let derived = derive(label);
    let slot = slot_id(label, &derived.id);
    let rec_addr = record_address(&registry, &slot);
    let rec_bytes = read_registry_state(rpc_url.trim(), reg_str, &rec_addr)?;
    if rec_bytes.is_empty() {
        return Ok(LnsNameStatus::Free);
    }
    let record = TopLevelRecord::decode(&rec_bytes)
        .map_err(|e| format!("could not decode LNS record: {e}"))?;
    if record.gone(local_now_ms()) {
        Ok(LnsNameStatus::Free)
    } else {
        Ok(LnsNameStatus::Taken)
    }
}

/// Reads an LNS name typed where a picture address goes: `alice`, `@alice` or `lns:alice`
/// (any case). `None` when the text is not a top-level LNS name (for example a `cid://`).
pub fn name_from_input(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.starts_with("cid://") {
        return None;
    }
    let explicit = t.starts_with('@') || t.to_ascii_lowercase().starts_with("lns:");
    let bare = t
        .strip_prefix('@')
        .or_else(|| {
            t.get(..4)
                .filter(|p| p.eq_ignore_ascii_case("lns:"))
                .map(|_| &t[4..])
        })
        .unwrap_or(t)
        .trim();
    // A bare cid (base58, mixed case) is never a valid lowercase label; only lowercase input or an
    // explicit `@` / `lns:` counts as a name.
    if !explicit && bare.chars().any(|c| c.is_ascii_uppercase()) {
        return None;
    }
    let label = bare.to_ascii_lowercase();
    is_valid_label(&label).then_some(label)
}

/// Opens a name's sealed profile and returns its text records (Borsh `Profile` from the
/// logos-names `seal` crate: name, account?, npk?, vpk, texts).
fn open_profile_texts(
    key: &[u8; 32],
    sealed: &[u8],
    expected_name: &str,
) -> Option<Vec<(String, String)>> {
    if sealed.len() < NONCE_LEN + TAG_LEN || sealed.len() > MAX_SEALED_RECORD_LEN {
        return None;
    }
    let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
    let plaintext = Aes256Gcm::new_from_slice(key)
        .ok()?
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad: RECORD_SEAL,
            },
        )
        .ok()?;
    parse_profile_texts(&plaintext, expected_name)
}

pub(crate) fn parse_profile_texts(
    plaintext: &[u8],
    expected_name: &str,
) -> Option<Vec<(String, String)>> {
    let mut r = Reader { bytes: plaintext };
    if r.string().ok()? != expected_name {
        return None;
    }
    for _ in 0..2 {
        // account, then npk: Option<[u8; 32]>
        if r.u8().ok()? != 0 {
            r.take(32).ok()?;
        }
    }
    let _vpk = r.byte_vec().ok()?;
    let count = r.u32().ok()?;
    if count > 64 {
        return None;
    }
    let mut texts = Vec::with_capacity(count);
    for _ in 0..count {
        let k = r.string().ok()?;
        let v = r.string().ok()?;
        texts.push((k, v));
    }
    Some(texts)
}

/// The text record `key` of the top-level LNS name `label`. `Err` with plain words when the name
/// doesn't exist or can't be read; `Ok(None)` when it exists but has no such record.
pub fn forward_text(
    rpc_url: &str,
    lns_registry: &str,
    label: &str,
    key: &str,
) -> Result<Option<String>, String> {
    if !is_valid_label(label) {
        return Err(format!("{label} is not an LNS name."));
    }
    let reg_str = lns_registry.trim();
    if reg_str.is_empty() || rpc_url.trim().is_empty() {
        return Err("LNS isn't set up for this network.".to_owned());
    }
    let registry = parse_public_account(reg_str)?;
    let derived = derive(label);
    let slot = slot_id(label, &derived.id);
    let rec_addr = record_address(&registry, &slot);
    let rec_bytes = read_registry_state(rpc_url.trim(), reg_str, &rec_addr)?;
    if rec_bytes.is_empty() {
        return Err(format!("There is no LNS name {label}."));
    }
    let record = TopLevelRecord::decode(&rec_bytes)
        .map_err(|e| format!("Could not read the LNS name {label} ({e})."))?;
    if record.gone(local_now_ms()) {
        return Err(format!("The LNS name {label} has expired."));
    }
    let Some(texts) = open_profile_texts(&derived.key, &record.sealed, label) else {
        return Ok(None);
    };
    Ok(texts.into_iter().find(|(k, _)| k == key).map(|(_, v)| v))
}

#[cfg(test)]
pub(crate) fn clear_reverse_cache_for_test() {
    if let Ok(mut c) = reverse_cache().lock() {
        c.clear();
    }
}
