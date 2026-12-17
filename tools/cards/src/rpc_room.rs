// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only Logos Pioneers room reader using ONLY `getAccountView` JSON-RPC,
//! reusing `room_core` for PDA derivation / Borsh decoding and `pioneers_core::lns`
//! for LNS reverse lookup.

use lee_core::account::AccountId;
use pioneers_core::{lns, rpc};
use room_core::{entry_pda, room_state_pda, EntryRecord, RoomState};
use serde_json::{json, Value};

/// Parses a base58 account/program ID (stripping optional `Public/` prefix).
pub fn parse_account_id(text: &str) -> Result<AccountId, String> {
    let bare = crate::card::strip_account_prefix(text);
    let bytes = bs58::decode(bare)
        .into_vec()
        .map_err(|e| format!("invalid base58 account ID '{text}': {e}"))?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| format!("account ID '{text}' must decode to 32 bytes"))?;
    Ok(AccountId::new(arr))
}

/// Encodes an `AccountId` as bare base58 text.
#[must_use]
pub fn account_to_b58(id: &AccountId) -> String {
    bs58::encode(id.value()).into_string()
}

/// Extracts `actor_states[program]` (or `shards[program]`) bytes from a `getAccountView` result.
pub fn extract_actor_bytes(result: &Value, program_b58: &str) -> Result<Vec<u8>, String> {
    if result.is_null() {
        return Ok(Vec::new());
    }
    let data = result.get("data").unwrap_or(result);
    if data.is_null() {
        return Ok(Vec::new());
    }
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
                    .ok_or_else(|| "malformed actor_states byte from sequencer".to_owned())
            })
            .collect(),
    }
}

/// Reads an account's state owned by `program_id` via `getAccountView` only.
pub fn get_actor_state(
    rpc_url: &str,
    account_id: &AccountId,
    program_id: &AccountId,
) -> Result<Vec<u8>, String> {
    let account_b58 = account_to_b58(account_id);
    let program_b58 = account_to_b58(program_id);
    let params = json!([{
        "account_id": account_b58,
        "program_account_id": program_b58,
    }]);
    let res = rpc::raw_rpc_call(rpc_url, "getAccountView", params)?;
    extract_actor_bytes(&res, &program_b58)
}

/// Reads and decodes `RoomState` from `room_state_pda(room_program)` via `getAccountView`.
pub fn read_room_state(
    rpc_url: &str,
    room_program: &AccountId,
) -> Result<Option<RoomState>, String> {
    let pda = room_state_pda(room_program);
    let bytes = get_actor_state(rpc_url, &pda, room_program)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    RoomState::decode(&bytes)
        .map(Some)
        .ok_or_else(|| format!("failed to decode RoomState ({} bytes)", bytes.len()))
}

/// Reads and decodes `EntryRecord` #`number` from `entry_pda(room_program, number)` via `getAccountView`.
pub fn read_entry(
    rpc_url: &str,
    room_program: &AccountId,
    number: u64,
) -> Result<Option<EntryRecord>, String> {
    let pda = entry_pda(room_program, number);
    let bytes = get_actor_state(rpc_url, &pda, room_program)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    EntryRecord::decode(&bytes).map(Some).ok_or_else(|| {
        format!(
            "failed to decode EntryRecord #{number} ({} bytes)",
            bytes.len()
        )
    })
}

/// Resolves the bare LNS name for `actor_b58` using `pioneers_core::lns::reverse_lookup` (`lns.rs`).
///
/// Returns `Ok(Some(bare_name))` when confirmed, `Ok(None)` when unset, unconfirmed, expired,
/// or when `lns_registry` is empty.
pub fn resolve_lns_name(
    rpc_url: &str,
    lns_registry: &str,
    actor_b58: &str,
) -> Result<Option<String>, String> {
    if lns_registry.trim().is_empty() {
        return Ok(None);
    }
    lns::reverse_lookup(rpc_url, lns_registry, actor_b58)
}
