// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal, panic-free, allocation-free wire helpers for Logos's deployed reference NFT program
//! (`DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w`, `lez-programs` commit `1a549ea9`).
//!
//! Kept dependency-free of `nft_core` (which pulls `serde`) so zkVM guests stay small and never
//! hit `NftState::decode`'s panic path. Byte parity with `nft_core::{Message::ReadState, NftState}`
//! is verified in `gate_program`'s unit tests.

use borsh::{BorshDeserialize, BorshSerialize};

/// Borsh discriminant of `nft_core::Message::ReadState` (variant index 5).
pub const READ_STATE_TAG: u8 = 5;

/// Exact wire bytes of `nft_core::Message::ReadState`.
pub const READ_STATE_BYTES: [u8; 1] = [READ_STATE_TAG];

/// Borsh discriminant of `nft_core::NftState::Master` (variant index 1).
pub const TAG_MASTER: u8 = 1;
/// Exact Borsh length of `NftState::Master`: 1B tag + 32B `definition_id` + 16B `print_balance`.
pub const MASTER_LEN: usize = 1 + 32 + 16;

/// Borsh discriminant of `nft_core::NftState::Copy` (variant index 2).
pub const TAG_COPY: u8 = 2;
/// Exact Borsh length of `NftState::Copy`: 1B tag + 32B `definition_id` + 1B `owned`.
pub const COPY_LEN: usize = 1 + 32 + 1;

/// Wire encoding of `nft_core::Message::ReadState` (single byte `[5]`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NftReadState;

impl BorshSerialize for NftReadState {
    fn serialize<W: borsh::io::Write>(&self, writer: &mut W) -> borsh::io::Result<()> {
        writer.write_all(&READ_STATE_BYTES)
    }
}

impl BorshDeserialize for NftReadState {
    fn deserialize_reader<R: borsh::io::Read>(reader: &mut R) -> borsh::io::Result<Self> {
        let mut tag = [0_u8; 1];
        reader.read_exact(&mut tag)?;
        if tag[0] != READ_STATE_TAG {
            return Err(borsh::io::Error::new(
                borsh::io::ErrorKind::InvalidData,
                "expected reference NFT ReadState tag (5)",
            ));
        }
        Ok(Self)
    }
}

/// Panic-free, allocation-free membership check against `nft_core::NftState` Borsh bytes:
/// - `Copy` (tag `2`, exact 34 bytes): member iff `definition_id == collection` and `owned == 1`.
/// - `Master` (tag `1`, exact 49 bytes): member iff `master_counts`, `definition_id == collection`,
///   and `print_balance != 0`.
/// - Everything else (empty, `Definition` tag `0`, bad bool bytes, truncated or trailing bytes,
///   unknown tags) returns `false`.
#[must_use]
pub fn is_member(state: &[u8], collection: &[u8; 32], master_counts: bool) -> bool {
    match state {
        [TAG_COPY, rest @ ..] if rest.len() == COPY_LEN - 1 => {
            rest[..32] == *collection && rest[32] == 1
        }
        [TAG_MASTER, rest @ ..] if rest.len() == MASTER_LEN - 1 => {
            master_counts && rest[..32] == *collection && rest[32..48].iter().any(|&b| b != 0)
        }
        _ => false,
    }
}
