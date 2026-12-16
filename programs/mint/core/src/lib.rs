// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared wire types, initializer-bound PDA derivations, close-switch policy, and NFT wire
//! codecs for the Logos Pioneers mint program.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{account::AccountId, program::PdaSeed};
pub use room_core::{
    clock_wire, deploy_constant_bytes32, deploy_constant_u64, sha256_parts, RoomMessage,
    RoomReadReply, DEFAULT_CLOCK_GRANULARITY_MS, DEFAULT_OPEN_PERIOD_MS,
};

/// State version byte for [`MintState`].
pub const MINT_STATE_VERSION: u8 = 1;

/// Default minimum entries landed after cutoff required (with `DEFAULT_MIN_TOTAL`) to close claims.
pub const DEFAULT_MIN_AFTER_CUTOFF: u64 = 20;
/// Default minimum total entries required (with `DEFAULT_MIN_AFTER_CUTOFF`) to close claims.
pub const DEFAULT_MIN_TOTAL: u64 = 100;

/// Logos Pioneers ChunkTech art CID URI (59 bytes; Logos reference NFT `MAX_URI_LEN` is 256).
pub const PIONEERS_ART_URI: &str = "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw";

/// PDA seed domain prefixes for the mint program.
pub const DOMAIN_MINT_CONFIG: &[u8] = b"lp0001/pioneers/mint/config/v1:";
pub const DOMAIN_MINT_DEFINITION: &[u8] = b"lp0001/pioneers/mint/definition/v1:";
pub const DOMAIN_MINT_MASTER: &[u8] = b"lp0001/pioneers/mint/master/v1:";

// ---------------------------------------------------------------------------------------------
// Initializer-bound PDA derivations for the mint program
// ---------------------------------------------------------------------------------------------

/// Config PDA seed bound to `(salt, staging)` so nobody can front-run `Init` for our salt.
#[must_use]
pub fn config_seed(salt: &[u8; 32], staging: &AccountId) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[DOMAIN_MINT_CONFIG, salt, staging.value()]))
}

/// NFT definition PDA seed bound to `(salt, staging)`.
#[must_use]
pub fn definition_seed(salt: &[u8; 32], staging: &AccountId) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[
        DOMAIN_MINT_DEFINITION,
        salt,
        staging.value(),
    ]))
}

/// NFT master PDA seed bound to `(salt, staging)`.
#[must_use]
pub fn master_seed(salt: &[u8; 32], staging: &AccountId) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[DOMAIN_MINT_MASTER, salt, staging.value()]))
}

/// Config PDA account under `mint_program` for `(salt, staging)`.
#[must_use]
pub fn config_pda(mint_program: &AccountId, salt: &[u8; 32], staging: &AccountId) -> AccountId {
    AccountId::for_public_pda(mint_program, &config_seed(salt, staging))
}

/// Collection (`Definition`) PDA account under `mint_program` for `(salt, staging)`.
#[must_use]
pub fn definition_pda(mint_program: &AccountId, salt: &[u8; 32], staging: &AccountId) -> AccountId {
    AccountId::for_public_pda(mint_program, &definition_seed(salt, staging))
}

/// Program-owned NFT master PDA account under `mint_program` for `(salt, staging)`.
#[must_use]
pub fn master_pda(mint_program: &AccountId, salt: &[u8; 32], staging: &AccountId) -> AccountId {
    AccountId::for_public_pda(mint_program, &master_seed(salt, staging))
}

// ---------------------------------------------------------------------------------------------
// Minimal wire codecs for Logos's reference NFT program (`lez-programs` @ 1a549ea9)
// ---------------------------------------------------------------------------------------------

pub mod nft_wire {
    use super::*;

    /// Maximum NFT name length in UTF-8 bytes (from `nft_core::MAX_NAME_LEN`).
    pub const MAX_NAME_LEN: usize = 64;
    /// Maximum NFT metadata URI length in UTF-8 bytes (from `nft_core::MAX_URI_LEN`).
    pub const MAX_URI_LEN: usize = 256;
    /// Maximum NFT metadata creators length in UTF-8 bytes (from `nft_core::MAX_CREATORS_LEN`).
    pub const MAX_CREATORS_LEN: usize = 256;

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
// Close-switch policy
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// Block timestamp is strictly before `opening_time_ms`.
    NotYetOpen,
    /// Block timestamp is at or past `cutoff_ms`, AND `total >= min_total` AND
    /// `after_cutoff >= min_after_cutoff`.
    ClosedAfterPeriod,
}

/// Evaluates the Logos Pioneers claim close rule:
/// - Refused before `opening_time_ms` (`NotYetOpen`).
/// - Open iff `now_ms < cutoff_ms || total < min_total || after_cutoff < min_after_cutoff`.
/// - Closed once `now_ms >= cutoff_ms && total >= min_total && after_cutoff >= min_after_cutoff`.
pub const fn check_claim_open(
    now_ms: u64,
    opening_time_ms: u64,
    cutoff_ms: u64,
    total: u64,
    after_cutoff: u64,
    min_total: u64,
    min_after_cutoff: u64,
) -> Result<(), CloseReason> {
    if now_ms < opening_time_ms {
        return Err(CloseReason::NotYetOpen);
    }
    if now_ms < cutoff_ms {
        return Ok(());
    }
    if total >= min_total && after_cutoff >= min_after_cutoff {
        return Err(CloseReason::ClosedAfterPeriod);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Mint program state and messages
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct PendingCheck {
    pub clock_ms: Option<u64>,
    pub room: Option<RoomReadReply>,
}

/// Immutable configuration + `minted` counter stored at `config_pda(mint_program, salt, staging)`.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct MintState {
    pub version: u8,
    pub salt: [u8; 32],
    pub staging: AccountId,
    pub definition: AccountId,
    pub master: AccountId,
    pub price: u128,
    pub treasury: AccountId,
    pub room_program: AccountId,
    pub room_state: AccountId,
    pub name: String,
    pub uri: String,
    pub supply: u128,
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
    /// Root call on an authorized staging public account. Admits `config_pda(salt, staging)`,
    /// creates the collection `definition_pda(salt, staging)`, initializes `master_pda(salt, staging)`,
    /// and transfers master custody from `staging` to `master_pda` in one atomic transaction.
    Init {
        salt: [u8; 32],
        name: String,
        printable_supply: u128,
        metadata: nft_wire::NftMetadata,
        price: u128,
        treasury: AccountId,
        room_program: AccountId,
        room_state: AccountId,
    },
    /// Root call on `config_pda`. Reads LEZ clock + `room_state`, verifies the close rule,
    /// transfers `price` native LEZ from `payer` to `treasury`, optionally initializes `to`'s
    /// NFT holding when `Actor(to, NFT_PROGRAM)`'s grant is supplied (enabling 1-tx private
    /// claims for brand-new accounts), and prints one copy from `master_pda` to `to`, atomically.
    Claim { payer: AccountId, to: AccountId },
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
        room_program: AccountId,
        room_state: AccountId,
    },
    /// Runs after both `clock` and `room` replies have arrived; asserts the close rule is open,
    /// clears `pending_check`, and increments `minted`.
    VerifyOpen,
}
