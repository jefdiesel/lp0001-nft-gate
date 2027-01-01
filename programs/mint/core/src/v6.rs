// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mint v6 wire types, accounts and allowlist. The format is described in `programs/mint/V6.md`.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, SystemProgramName},
};

use crate::{nft_wire::NftMetadata, sha256_parts};

/// State version byte for [`MintStateV6`].
pub const MINT_STATE_V6_VERSION: u8 = 6;
pub const DRAWS_PAGE_VERSION: u8 = 1;
pub const WALLET_RECORD_VERSION: u8 = 1;
/// Claims on one draws page.
pub const DRAWS_PER_PAGE: u64 = 128;
/// Most copies a v6 collection can have; its supply is one more (the master's own unit).
pub const MAX_COPIES: u128 = 1_000_000;
/// Longest allowlist proof, enough for 2^32 wallets.
pub const MAX_PROOF_LEN: usize = 32;

const DOMAIN_MINT_DRAWS: &[u8] = b"lp0001/pioneers/mint/draws/v1:";
const DOMAIN_MINT_WALLET: &[u8] = b"lp0001/pioneers/mint/wallet/v1:";
const DOMAIN_ALLOW_LEAF: &[u8] = b"lez-allow/v1/leaf";
const DOMAIN_ALLOW_NODE: &[u8] = b"lez-allow/v1/node";

/// Mint v6 configuration at `config_pda`. The fields up to `minted` are laid out as in
/// [`crate::MintState`]. Only `minted` changes after `Init`.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct MintStateV6 {
    pub version: u8,
    pub salt: [u8; 32],
    pub staging: AccountId,
    pub definition: AccountId,
    pub master: AccountId,
    pub price: u128,
    pub treasury: AccountId,
    pub name: String,
    pub uri: String,
    pub supply: u128,
    pub minted: u64,
    pub description: String,
    /// Root of the allowlist; `None`: anyone may claim.
    pub allowlist: Option<[u8; 32]>,
    /// Most claims one paying wallet can make; 0: no limit.
    pub wallet_limit: u32,
}

impl MintStateV6 {
    /// How many copies people can claim: the master keeps one unit of the supply.
    #[must_use]
    pub fn copies(&self) -> u128 {
        self.supply.saturating_sub(1)
    }

    /// Whether each wallet's claims are counted.
    #[must_use]
    pub fn counts_wallets(&self) -> bool {
        self.allowlist.is_some() || self.wallet_limit > 0
    }

    /// Whether the payer has to sign the claim.
    #[must_use]
    pub fn payer_signs(&self) -> bool {
        self.price > 0 || self.counts_wallets()
    }
}

/// The block of each claim, [`DRAWS_PER_PAGE`] claims to a page, at `draws_pda(config, page)`.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct DrawsPage {
    pub version: u8,
    pub config: AccountId,
    pub page: u32,
    /// Entry `i` is the id of the block that holds claim `page * DRAWS_PER_PAGE + i + 1`.
    pub blocks: Vec<u64>,
}

/// How many copies a wallet has claimed, at `wallet_pda(config, wallet)`.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct WalletRecord {
    pub version: u8,
    pub config: AccountId,
    pub wallet: AccountId,
    pub claimed: u32,
}

macro_rules! record {
    ($name:ident, $version:expr) => {
        impl $name {
            /// `None` for an empty account, bytes that don't decode, or another version.
            #[must_use]
            pub fn decode(bytes: &[u8]) -> Option<Self> {
                borsh::from_slice::<Self>(bytes)
                    .ok()
                    .filter(|r| r.version == $version)
            }

            #[must_use]
            pub fn encode(&self) -> Vec<u8> {
                borsh::to_vec(self).expect("borsh serialization is infallible")
            }
        }
    };
}
record!(MintStateV6, MINT_STATE_V6_VERSION);
record!(DrawsPage, DRAWS_PAGE_VERSION);
record!(WalletRecord, WALLET_RECORD_VERSION);

/// Root messages of the mint v6 program.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum MintMessageV6 {
    Init(InitV6),
    Claim {
        payer: AccountId,
        to: AccountId,
        /// The payer's number on the allowlist; 0 without one.
        allowance: u32,
        /// The allowlist proof, from the leaf up; empty without a list.
        proof: Vec<[u8; 32]>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct InitV6 {
    pub salt: [u8; 32],
    pub name: String,
    pub printable_supply: u128,
    pub metadata: NftMetadata,
    pub price: u128,
    pub treasury: AccountId,
    pub description: String,
    pub allowlist: Option<[u8; 32]>,
    pub wallet_limit: u32,
}

/// Messages sent only between actors of the mint v6 program.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum MintInternalV6 {
    /// From staging to the config.
    InitConfig { staging: AccountId, init: InitV6 },
    /// From the config to `copy_pda(config, holding)`.
    RecordCopy { holding: AccountId, number: u64 },
    /// From the config to the draws page of claim `number`, which then asks the clock.
    RecordDraw { number: u64 },
    /// From the config to `wallet_pda(config, wallet)`.
    CountClaim { wallet: AccountId, allowed: u32 },
}

/// The draws page of claim `number` (from 1).
#[must_use]
pub fn draws_page_of(number: u64) -> u32 {
    u32::try_from((number - 1) / DRAWS_PER_PAGE).expect("mint: too many claims")
}

#[must_use]
pub fn draws_seed(config: &AccountId, page: u32) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[
        DOMAIN_MINT_DRAWS,
        config.value(),
        &page.to_le_bytes(),
    ]))
}

#[must_use]
pub fn draws_pda(mint_program: &AccountId, config: &AccountId, page: u32) -> AccountId {
    AccountId::for_public_pda(mint_program, &draws_seed(config, page))
}

#[must_use]
pub fn wallet_seed(config: &AccountId, wallet: &AccountId) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[
        DOMAIN_MINT_WALLET,
        config.value(),
        wallet.value(),
    ]))
}

#[must_use]
pub fn wallet_pda(mint_program: &AccountId, config: &AccountId, wallet: &AccountId) -> AccountId {
    AccountId::for_public_pda(mint_program, &wallet_seed(config, wallet))
}

// ---------------------------------------------------------------------------------------------
// Allowlist
// ---------------------------------------------------------------------------------------------

#[must_use]
pub fn allow_leaf(wallet: &AccountId, allowance: u32) -> [u8; 32] {
    sha256_parts(&[DOMAIN_ALLOW_LEAF, wallet.value(), &allowance.to_le_bytes()])
}

fn allow_node(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] {
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    sha256_parts(&[DOMAIN_ALLOW_NODE, low, high])
}

/// The root that `proof` leads to from this wallet's leaf.
#[must_use]
pub fn allow_root(wallet: &AccountId, allowance: u32, proof: &[[u8; 32]]) -> [u8; 32] {
    proof
        .iter()
        .fold(allow_leaf(wallet, allowance), |node, side| {
            allow_node(&node, side)
        })
}

fn sorted_leaves(list: &[(AccountId, u32)]) -> Vec<[u8; 32]> {
    let mut leaves: Vec<_> = list.iter().map(|(w, a)| allow_leaf(w, *a)).collect();
    leaves.sort_unstable();
    leaves
}

fn level_up(level: &[[u8; 32]]) -> Vec<[u8; 32]> {
    level
        .chunks(2)
        .map(|pair| match pair {
            [a, b] => allow_node(a, b),
            _ => pair[0],
        })
        .collect()
}

/// The root of a whole list. `None` for an empty one.
#[must_use]
pub fn allowlist_root(list: &[(AccountId, u32)]) -> Option<[u8; 32]> {
    let mut level = sorted_leaves(list);
    while level.len() > 1 {
        level = level_up(&level);
    }
    level.first().copied()
}

/// The proof for `list[index]`. `None` when there is no such entry.
#[must_use]
pub fn allowlist_proof(list: &[(AccountId, u32)], index: usize) -> Option<Vec<[u8; 32]>> {
    let (wallet, allowance) = list.get(index)?;
    let mut level = sorted_leaves(list);
    let mut at = level
        .binary_search(&allow_leaf(wallet, *allowance))
        .ok()?;
    let mut proof = Vec::new();
    while level.len() > 1 {
        if let Some(side) = level.get(at ^ 1) {
            proof.push(*side);
        }
        level = level_up(&level);
        at /= 2;
    }
    Some(proof)
}

// ---------------------------------------------------------------------------------------------
// LEZ's clock (wire copy of `clock_core` v0.4.1; the tests compare the two)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
#[borsh(use_discriminant = true)]
#[repr(u8)]
pub enum ClockMessage {
    ReadBlockId { granularity: u64 } = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
#[borsh(use_discriminant = true)]
#[repr(u8)]
pub enum ClockReply {
    BlockId(u64) = 0,
}

/// The clock: the only sender whose reply the program takes.
#[must_use]
pub fn clock_actor() -> Actor {
    const NAME: SystemProgramName = SystemProgramName::new(b"clock");
    Actor::new(
        AccountId::new(*b"/LEZ/ClockProgramAccount/0000000"),
        AccountId::from_system_program_name(&NAME),
    )
}
