// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared wire types, PDA derivations, message/username validation, and clock codecs for the
//! Logos Pioneers room program (LP-0001 consumer v3, rules v3).

use std::fmt;

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, SystemProgramName},
};

/// State version byte for [`RoomState`].
pub const ROOM_STATE_VERSION: u8 = 2;
/// State version byte for [`EntryRecord`].
pub const ENTRY_RECORD_VERSION: u8 = 2;
/// State version byte for [`SlotMarker`], [`ActorMarker`], and [`UsernameMarker`].
pub const MARKER_VERSION: u8 = 1;

/// Maximum room entry message length in UTF-8 bytes (0..=140; empty note allowed).
pub const MAX_MESSAGE_BYTES: usize = 140;
/// Maximum room username length in ASCII bytes (1..=32 when non-empty; LNS label rules).
pub const MAX_USERNAME_BYTES: usize = 32;

/// Default maximum number of room entries (`PIONEERS_ROOM_CAP`). Entry `cap + 1` is refused.
pub const DEFAULT_ROOM_CAP: u64 = 1_111;
/// Default number of entries in "the first line" (`FIRST_LINE`).
pub const DEFAULT_FIRST_LINE: u64 = 111;
/// Default clock timestamp granularity in milliseconds.
pub const DEFAULT_CLOCK_GRANULARITY_MS: u64 = 1;

/// Default LP-0001 submission id: `sha256("lp-0001:names-wallet")`.
pub const DEFAULT_SUBMISSION_ID_HEX: &str =
    "a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa";

/// Event selector name for [`RoomGated`]: first 8 bytes of `sha256(ROOM_GATED_SELECTOR_NAME)`.
pub const ROOM_GATED_SELECTOR_NAME: &[u8] = b"lp0001-room::Gated";

/// PDA seed domain prefixes for the room program.
pub const DOMAIN_ROOM_STATE: &[u8] = b"lp0001/pioneers/room/state/v1";
pub const DOMAIN_ROOM_ENTRY: &[u8] = b"lp0001/pioneers/room/entry/v1:";
pub const DOMAIN_ROOM_SLOT: &[u8] = b"lp0001/pioneers/room/slot/v1:";
pub const DOMAIN_ROOM_ACTOR: &[u8] = b"lp0001/pioneers/room/actor/v1:";
pub const DOMAIN_ROOM_USERNAME: &[u8] = b"lp-pioneers/username/v1";

// ---------------------------------------------------------------------------------------------
// Deploy-constant parsing helpers
// ---------------------------------------------------------------------------------------------

/// Parses a 64-hex-character deploy constant into 32 bytes, or returns `fallback` if `None`.
#[must_use]
pub const fn deploy_constant_bytes32(hex_opt: Option<&str>, fallback: [u8; 32]) -> [u8; 32] {
    let Some(hex) = hex_opt else {
        return fallback;
    };
    let bytes = hex.as_bytes();
    assert!(bytes.len() == 64, "deploy constant must be 64 hex chars");
    let mut out = [0_u8; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = (hex_nibble(bytes[i * 2]) << 4) | hex_nibble(bytes[i * 2 + 1]);
        i += 1;
    }
    out
}

const fn hex_nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => panic!("invalid hex digit in deploy constant"),
    }
}

/// Parses a decimal `u64` deploy constant, or returns `fallback` if `None`.
#[must_use]
pub const fn deploy_constant_u64(dec_opt: Option<&str>, fallback: u64) -> u64 {
    let Some(dec) = dec_opt else {
        return fallback;
    };
    let bytes = dec.as_bytes();
    assert!(!bytes.is_empty(), "u64 deploy constant must not be empty");
    let mut out: u64 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        assert!(
            b >= b'0' && b <= b'9',
            "u64 deploy constant must be decimal digits"
        );
        out = match out.checked_mul(10) {
            Some(v) => match v.checked_add((b - b'0') as u64) {
                Some(sum) => sum,
                None => panic!("u64 deploy constant overflows"),
            },
            None => panic!("u64 deploy constant overflows"),
        };
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// SHA-256 and PDA derivations
// ---------------------------------------------------------------------------------------------

/// Computes SHA-256 over the concatenation of `parts` using `risc0_zkvm::sha`.
#[must_use]
pub fn sha256_parts(parts: &[&[u8]]) -> [u8; 32] {
    use risc0_zkvm::sha::{Impl, Sha256 as _};
    let mut buf = Vec::with_capacity(parts.iter().map(|p| p.len()).sum());
    for part in parts {
        buf.extend_from_slice(part);
    }
    let digest = Impl::hash_bytes(&buf);
    let mut out = [0_u8; 32];
    out.copy_from_slice(digest.as_bytes());
    out
}

/// Event selector for [`RoomGated`].
#[must_use]
pub fn room_gated_selector() -> [u8; 8] {
    let h = sha256_parts(&[ROOM_GATED_SELECTOR_NAME]);
    let mut out = [0_u8; 8];
    out.copy_from_slice(&h[..8]);
    out
}

/// Singleton PDA seed for [`RoomState`].
#[must_use]
pub fn room_state_seed() -> PdaSeed {
    PdaSeed::new(sha256_parts(&[DOMAIN_ROOM_STATE]))
}

/// Singleton PDA account for [`RoomState`] under `room_program`.
#[must_use]
pub fn room_state_pda(room_program: &AccountId) -> AccountId {
    AccountId::for_public_pda(room_program, &room_state_seed())
}

/// PDA seed for entry record `#number` (1-based).
#[must_use]
pub fn entry_seed(number: u64) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[DOMAIN_ROOM_ENTRY, &number.to_le_bytes()]))
}

/// PDA account for entry record `#number` (1-based) under `room_program`.
#[must_use]
pub fn entry_pda(room_program: &AccountId, number: u64) -> AccountId {
    AccountId::for_public_pda(room_program, &entry_seed(number))
}

/// PDA seed for the per-slot uniqueness marker.
#[must_use]
pub fn slot_marker_seed(slot: &[u8; 32]) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[DOMAIN_ROOM_SLOT, slot]))
}

/// PDA account for the per-slot uniqueness marker under `room_program`.
#[must_use]
pub fn slot_marker_pda(room_program: &AccountId, slot: &[u8; 32]) -> AccountId {
    AccountId::for_public_pda(room_program, &slot_marker_seed(slot))
}

/// PDA seed for the per-actor uniqueness marker.
#[must_use]
pub fn actor_marker_seed(actor: &AccountId) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[DOMAIN_ROOM_ACTOR, actor.value()]))
}

/// PDA account for the per-actor uniqueness marker under `room_program`.
#[must_use]
pub fn actor_marker_pda(room_program: &AccountId, actor: &AccountId) -> AccountId {
    AccountId::for_public_pda(room_program, &actor_marker_seed(actor))
}

/// PDA seed for the per-username uniqueness marker (`sha256("lp-pioneers/username/v1" || username)`).
#[must_use]
pub fn username_marker_seed(username: &str) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[DOMAIN_ROOM_USERNAME, username.as_bytes()]))
}

/// PDA account for the per-username uniqueness marker under `room_program`.
#[must_use]
pub fn username_marker_pda(room_program: &AccountId, username: &str) -> AccountId {
    AccountId::for_public_pda(room_program, &username_marker_seed(username))
}

// ---------------------------------------------------------------------------------------------
// Username validation (optional on entry; when non-empty, matches LNS label rules exactly)
// ---------------------------------------------------------------------------------------------

/// Why a room username was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsernameError {
    Empty,
    TooLong { len: usize },
    BadChar,
    EdgeHyphen,
    DoubleHyphen,
}

impl fmt::Display for UsernameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("username must not be empty"),
            Self::TooLong { len } => {
                write!(
                    f,
                    "username is {len} bytes (max {MAX_USERNAME_BYTES} bytes)"
                )
            }
            Self::BadChar => {
                f.write_str("username may only contain lowercase a-z, 0-9, and hyphens")
            }
            Self::EdgeHyphen => f.write_str("username cannot start or end with a hyphen"),
            Self::DoubleHyphen => f.write_str("username cannot contain --"),
        }
    }
}

/// Validates a non-empty LNS label:
/// 1..=32 bytes of `a-z`, `0-9`, `-`; not starting or ending with `-`; never containing `--`.
pub fn validate_label(label: &str) -> Result<(), UsernameError> {
    let bytes = label.as_bytes();
    if bytes.is_empty() {
        return Err(UsernameError::Empty);
    }
    if bytes.len() > MAX_USERNAME_BYTES {
        return Err(UsernameError::TooLong { len: bytes.len() });
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
    {
        return Err(UsernameError::BadChar);
    }
    if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
        return Err(UsernameError::EdgeHyphen);
    }
    if bytes.windows(2).any(|w| w == b"--") {
        return Err(UsernameError::DoubleHyphen);
    }
    Ok(())
}

/// Validates an optional room username: `""` (none) is allowed; non-empty must pass [`validate_label`].
pub fn validate_username(username: &str) -> Result<(), UsernameError> {
    if username.is_empty() {
        return Ok(());
    }
    validate_label(username)
}

// ---------------------------------------------------------------------------------------------
// Message validation (optional note: 0..=140 UTF-8 bytes, no control characters)
// ---------------------------------------------------------------------------------------------

/// Why a room entry message was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageError {
    InvalidUtf8,
    TooLong { len: usize },
    ControlCharacter,
}

impl fmt::Display for MessageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 => f.write_str("message must be valid UTF-8"),
            Self::TooLong { len } => {
                write!(f, "message is {len} bytes (max {MAX_MESSAGE_BYTES} bytes)")
            }
            Self::ControlCharacter => f.write_str("message must not contain control characters"),
        }
    }
}

/// Validates a UTF-8 room message: 0..=140 bytes (empty allowed), no Unicode control characters.
pub fn validate_message(message: &str) -> Result<(), MessageError> {
    if message.len() > MAX_MESSAGE_BYTES {
        return Err(MessageError::TooLong { len: message.len() });
    }
    if message.chars().any(char::is_control) {
        return Err(MessageError::ControlCharacter);
    }
    Ok(())
}

/// Validates raw bytes as a UTF-8 room message: valid UTF-8, 0..=140 bytes, no control chars.
pub fn validate_message_bytes(bytes: &[u8]) -> Result<&str, MessageError> {
    let s = std::str::from_utf8(bytes).map_err(|_| MessageError::InvalidUtf8)?;
    validate_message(s)?;
    Ok(s)
}

// ---------------------------------------------------------------------------------------------
// Minimal wire codecs for LEZ's built-in Clock system program (`clock_core`)
// ---------------------------------------------------------------------------------------------

pub mod clock_wire {
    use super::*;

    pub const CLOCK_PROGRAM_ACCOUNT_ID: AccountId =
        AccountId::new(*b"/LEZ/ClockProgramAccount/0000000");

    pub const CLOCK_NAME: SystemProgramName = SystemProgramName::new(b"clock");

    #[must_use]
    pub fn clock_program_id() -> AccountId {
        AccountId::from_system_program_name(&CLOCK_NAME)
    }

    #[must_use]
    pub fn clock_actor() -> Actor {
        Actor::new(CLOCK_PROGRAM_ACCOUNT_ID, clock_program_id())
    }

    /// Exact wire-compatible mirror of `clock_core::Message`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum ClockMessage {
        Tick { timestamp: u64, block_id: u64 },
        ReadBlockId { granularity: u64 },
        ReadTimestamp { granularity: u64 },
    }

    /// Exact wire-compatible mirror of `clock_core::Reply`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum ClockReply {
        BlockId(u64),
        Timestamp(u64),
    }
}

// ---------------------------------------------------------------------------------------------
// Room state, entry records, markers, messages, and events
// ---------------------------------------------------------------------------------------------

/// Singleton state stored at `room_state_pda(room_program)`.
/// Fixed size: 217 bytes.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct RoomState {
    pub version: u8,
    pub total: u64,
    pub cap: u64,
    pub first_line: u64,
    pub gate: AccountId,
    pub gate_image_id: [u8; 32],
    pub nft_program: AccountId,
    pub collection: AccountId,
    pub submission_id: [u8; 32],
    pub zone_id: [u8; 32],
}

impl RoomState {
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        Some(borsh::from_slice(bytes).expect("room state must decode"))
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// Entry record stored at `entry_pda(room_program, number)`.
/// Readable with `getAccountView` alone.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct EntryRecord {
    pub version: u8,
    pub number: u64,
    pub actor: AccountId,
    pub slot: [u8; 32],
    pub block_time_ms: u64,
    pub block_id: u64,
    pub message: String,
    pub username: String,
}

impl EntryRecord {
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        Some(borsh::from_slice(bytes).expect("entry record must decode"))
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// Marker stored at `slot_marker_pda(room_program, slot)` once a slot has entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct SlotMarker {
    pub version: u8,
    pub actor: AccountId,
    pub block_time_ms: u64,
}

impl SlotMarker {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// Marker stored at `actor_marker_pda(room_program, actor)` once an actor has entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ActorMarker {
    pub version: u8,
    pub slot: [u8; 32],
    pub block_time_ms: u64,
}

impl ActorMarker {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// Marker stored at `username_marker_pda(room_program, username)` once a username is claimed.
/// Fixed size: 41 bytes (`version: u8`, `number: u64`, `actor: AccountId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct UsernameMarker {
    pub version: u8,
    pub number: u64,
    pub actor: AccountId,
}

impl UsernameMarker {
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        borsh::from_slice(bytes).ok()
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// In-flight state on `(actor, room_program)` while waiting for clock and gate replies.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct PendingAct {
    pub slot: [u8; 32],
    pub message: String,
    pub username: String,
    pub clock_ms: Option<u64>,
    pub block_id: Option<u64>,
    pub fact: Option<Vec<u8>>,
}

/// Per-actor state at `(actor, room_program)`.
/// At rest (`pending: None`), encodes to 9 bytes (`[nonce_le(8), 0]`), byte-for-byte compatible
/// with `gate_interface::ConsumerState`.
#[derive(Debug, Clone, Default, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct RoomActorState {
    pub nonce: u64,
    pub pending: Option<PendingAct>,
}

impl RoomActorState {
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Self {
        if bytes.is_empty() {
            return Self::default();
        }
        borsh::from_slice(bytes).expect("room actor state must decode")
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// Reply returned by `RoomMessage::ReadState` to other programs (24 bytes fixed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct RoomReadReply {
    pub total: u64,
    pub cap: u64,
    pub first_line: u64,
}

/// Event emitted on every successful room entry (selector: [`room_gated_selector`]).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct RoomGated {
    pub submission_id: [u8; 32],
    pub slot: [u8; 32],
    pub actor: AccountId,
    pub nonce: u64,
    pub expires_at: u64,
    pub number: u64,
    pub message: String,
    pub username: String,
}

/// Public and cross-program messages accepted by the room program.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum RoomMessage {
    /// Transaction root on `(actor, room_program)`, authorized by `actor`.
    /// Verifies the gate fact at `slot`, checks the block clock against the fact window,
    /// validates the optional note and optional username (LNS label rules; unique in the room),
    /// enforces one entry per slot, one per actor, and the room cap (`room: full`),
    /// records entry `#number` (including clock block time, block id, message, and username),
    /// bumps `actor`'s nonce, and emits [`RoomGated`].
    Act {
        slot: [u8; 32],
        message: String,
        username: String,
    },
    /// Cross-program only, addressed to `room_state_pda(room_program)`: replies with
    /// [`RoomReadReply`].
    ReadState,
    /// Permissionless transaction root: admits and initializes `room_state_pda(room_program)`
    /// with `total = 0`, `cap`, `first_line`, and the room's compile-time constants.
    Init,
}

/// Internal messages sent only between actors of the room program.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum RoomInternal {
    InitState,
    FinalizeAct,
    MarkSlot {
        slot: [u8; 32],
        actor: AccountId,
        block_time_ms: u64,
    },
    MarkActor {
        actor: AccountId,
        slot: [u8; 32],
        block_time_ms: u64,
    },
    RecordEntry {
        actor: AccountId,
        slot: [u8; 32],
        nonce: u64,
        expires_at: u64,
        message: String,
        username: String,
        block_time_ms: u64,
        block_id: u64,
    },
    WriteEntry(EntryRecord),
    MarkUsername {
        username: String,
        number: u64,
        actor: AccountId,
    },
}
