// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared types, PDA derivation, close-switch policy, and minimal wire codecs for the LP-0001
//! S1 mint spike and its stand-in room counter program.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, SystemProgramName},
};

/// Default unconditional open window after `opening_time_ms`: 31 days in milliseconds.
pub const DEFAULT_OPEN_PERIOD_MS: u64 = 31 * 24 * 60 * 60 * 1_000;
/// Default minimum entries landed after day 31 required (with `DEFAULT_MIN_TOTAL`) to close.
pub const DEFAULT_MIN_AFTER_CUTOFF: u64 = 20;
/// Default minimum total entries required (with `DEFAULT_MIN_AFTER_CUTOFF`) to close.
pub const DEFAULT_MIN_TOTAL: u64 = 100;
/// Default clock timestamp granularity (1 ms; coarse values like 60_000 ms can be chosen in prod).
pub const DEFAULT_CLOCK_GRANULARITY_MS: u64 = 1;

// ---------------------------------------------------------------------------------------------
// Deploy-constant parsing helpers (const-compatible, mirrors gate_core::deploy_constant)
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
        assert!(b >= b'0' && b <= b'9', "u64 deploy constant must be decimal digits");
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
// PDA derivations for the mint program
// ---------------------------------------------------------------------------------------------

fn sha256_pair(domain: &[u8], salt: &[u8; 32]) -> [u8; 32] {
    use risc0_zkvm::sha::{Impl, Sha256 as _};
    let mut buf = Vec::with_capacity(domain.len() + 32);
    buf.extend_from_slice(domain);
    buf.extend_from_slice(salt);
    let digest = Impl::hash_bytes(&buf);
    let mut out = [0_u8; 32];
    out.copy_from_slice(digest.as_bytes());
    out
}

#[must_use]
pub fn config_seed(salt: &[u8; 32]) -> PdaSeed {
    PdaSeed::new(sha256_pair(b"lp0001/mint/config/v1:", salt))
}

#[must_use]
pub fn definition_seed(salt: &[u8; 32]) -> PdaSeed {
    PdaSeed::new(sha256_pair(b"lp0001/mint/definition/v1:", salt))
}

#[must_use]
pub fn master_seed(salt: &[u8; 32]) -> PdaSeed {
    PdaSeed::new(sha256_pair(b"lp0001/mint/master/v1:", salt))
}

#[must_use]
pub fn config_pda(mint_program: &AccountId, salt: &[u8; 32]) -> AccountId {
    AccountId::for_public_pda(mint_program, &config_seed(salt))
}

#[must_use]
pub fn definition_pda(mint_program: &AccountId, salt: &[u8; 32]) -> AccountId {
    AccountId::for_public_pda(mint_program, &definition_seed(salt))
}

#[must_use]
pub fn master_pda(mint_program: &AccountId, salt: &[u8; 32]) -> AccountId {
    AccountId::for_public_pda(mint_program, &master_seed(salt))
}

// ---------------------------------------------------------------------------------------------
// Minimal wire codecs for Logos's reference NFT program (`lez-programs` @ 1a549ea9)
// ---------------------------------------------------------------------------------------------

pub mod nft_wire {
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum MetadataStandard {
        Simple,
        Expanded,
    }

    #[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub struct NftMetadata {
        pub standard: MetadataStandard,
        pub uri: String,
        pub creators: String,
    }

    /// Exact wire-compatible mirror of `nft_core::Message`.
    #[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum NftMessage {
        NewDefinition {
            name: String,
            printable_supply: u128,
            metadata: NftMetadata,
            master: AccountId,
        },
        InitializeHolding {
            definition: AccountId,
        },
        Transfer {
            to: AccountId,
        },
        PrintNft {
            to: AccountId,
        },
        Burn {
            amount: u128,
        },
        ReadState,
    }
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
// Stand-in Room program types (tracks total and after-day-31 entry counters)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct RoomState {
    pub total: u64,
    pub after_cutoff: u64,
    pub pending_bump: Option<PendingBump>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct PendingBump {
    pub count: u64,
    pub cutoff_ms: u64,
}

impl RoomState {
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

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum RoomMessage {
    /// Increment `total` by `count`, and (if chain block time >= `cutoff_ms`) also increment
    /// `after_cutoff` by `count`. Requires authorization on the room actor.
    Bump { count: u64, cutoff_ms: u64 },
    /// Reply to the sender with this actor's raw state as `StateReply`.
    ReadState,
}

// ---------------------------------------------------------------------------------------------
// Close-switch policy (Q4 + CORRECTIONS.md 13:01)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ClosePolicy {
    pub opening_time_ms: u64,
    pub open_period_ms: u64,
    pub min_after_cutoff: u64,
    pub min_total: u64,
    pub clock_granularity_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// Block timestamp is strictly before `opening_time_ms`.
    NotYetOpen,
    /// Block timestamp is at or past `opening_time_ms + open_period_ms`, AND
    /// `after_cutoff >= min_after_cutoff` AND `total >= min_total`.
    ClosedAfterPeriod,
}

impl ClosePolicy {
    #[must_use]
    pub const fn cutoff_ms(&self) -> u64 {
        self.opening_time_ms.saturating_add(self.open_period_ms)
    }

    /// Returns `Ok(())` when `Claim` is open, or `Err(CloseReason)` when refused:
    /// - Before `opening_time_ms`: refused (`NotYetOpen`).
    /// - During `[opening_time_ms, opening_time_ms + open_period_ms)`: always open.
    /// - At or after `opening_time_ms + open_period_ms`: refused once BOTH
    ///   `after_cutoff >= min_after_cutoff` AND `total >= min_total`.
    pub const fn check_claim_open(
        &self,
        now_ms: u64,
        total: u64,
        after_cutoff: u64,
    ) -> Result<(), CloseReason> {
        if now_ms < self.opening_time_ms {
            return Err(CloseReason::NotYetOpen);
        }
        if now_ms < self.cutoff_ms() {
            return Ok(());
        }
        if after_cutoff >= self.min_after_cutoff && total >= self.min_total {
            return Err(CloseReason::ClosedAfterPeriod);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Mint program state and messages
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct PendingCheck {
    pub clock_ms: Option<u64>,
    pub room: Option<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct MintState {
    pub salt: [u8; 32],
    pub definition: AccountId,
    pub master: AccountId,
    pub price: u128,
    pub treasury: AccountId,
    pub room_actor: Actor,
    pub opening_time_ms: u64,
    pub minted: u64,
    pub pending_check: Option<PendingCheck>,
}

impl MintState {
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        Some(borsh::from_slice(bytes).expect("mint actor state must decode"))
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum MintMessage {
    /// Root call on an authorized staging public account. Admits `config_pda(salt)`, creates the
    /// collection `definition_pda(salt)`, and transfers master ownership to `master_pda(salt)` in
    /// one transaction (unless `direct_master_pda` is true, which attempts direct
    /// `NewDefinition { master: master_pda }` to demonstrate Q1's grant limitation).
    Init {
        salt: [u8; 32],
        name: String,
        printable_supply: u128,
        metadata: nft_wire::NftMetadata,
        price: u128,
        treasury: AccountId,
        room_actor: Actor,
        /// Used only when the guest's compile-time `MINT_OPENING_TIME_MS` is 0 (tests).
        opening_time_ms: u64,
        /// Q1 negative experiment switch: when `true`, sends `NewDefinition { master: master_pda }`
        /// directly with `pda_seeds([def_seed, master_seed])`.
        direct_master_pda: bool,
    },
    /// Root call on `config_pda`. Reads LEZ clock + `room_actor`, checks the close policy,
    /// charges `price` native LEZ from `payer` to `treasury`, and prints one copy from
    /// `master_pda` to `to`, atomically.
    Claim {
        payer: AccountId,
        to: AccountId,
    },
}

/// Internal messages sent only between actors of the mint program.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum MintInternal {
    InitConfig {
        staging: AccountId,
        salt: [u8; 32],
        name: String,
        printable_supply: u128,
        metadata: nft_wire::NftMetadata,
        price: u128,
        treasury: AccountId,
        room_actor: Actor,
        opening_time_ms: u64,
        direct_master_pda: bool,
    },
    /// Runs after both `clock` and `room` replies have arrived; asserts the close policy is open
    /// and clears `pending_check`.
    VerifyOpen,
}
