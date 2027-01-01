// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pinned fees for a game claim's public sends (helper 0.3.3, `--no-simulate`).
//!
//! LEZ v0.4.1's wallet simulates every public send with RISC Zero's `r0vm` to price it: it runs
//! the transaction, declares the cycles plus a margin as its gas limit, prices the fee cap off
//! the sequencer's fee quote, and refuses a send whose simulation reverts. It skips all of that
//! when both the gas limit and the fee cap are set (`wallet::FeeParams`). Nothing in a game
//! claim is private: it stores the run record on ChunkTech (pieces, then a manifest) and opens
//! an NFT holding (`InitializeHolding`). So those sends declare limits measured beforehand
//! (`network::GAME_*` and `network::HOLDING_OPEN_GAS_LIMIT`) and a generous cap, and the checks
//! the simulation made are made here, before anything is sent:
//! - the payer holds the reserve of every send still to go (plus anything the sends themselves
//!   move), at the sequencer's current base fees ([`need`]);
//! - an action can only revert by running out of gas or by refusing its accounts; the callers
//!   check the accounts (an empty holding of this wallet, pieces already stored are skipped).
//!
//! A send whose limit turns out too low reverts on chain and is charged its whole limit, which
//! is why the limits are tight: 1.5 times the most cycles measured.

use fee_core::{assess, market};
use wallet::{FeeParams, FeeStateQuote};

use crate::network::{
    DRAW_CLAIM_GAS_LIMIT, FALLBACK_TRANSFER_GAS_LIMIT, GAME_MANIFEST_GAS_LIMIT,
    GAME_PIECE_GAS_BASE, GAME_PIECE_GAS_PER_KIB, HOLDING_OPEN_GAS_LIMIT, NFT_SEND_GAS_LIMIT,
    PROMPT_CLAIM_GAS_LIMIT, PUBLIC_TX_OVERHEAD_BYTES,
};

/// The largest ChunkTech piece a pinned upload sends: a run record is at most 256 KiB stored
/// (`ops::MAX_REPLAY_BYTES`), and it is always one piece. The limits were measured up to it.
pub const MAX_PINNED_PIECE: usize = 256 * 1024;
/// The longest file name a pinned manifest carries (the manifest limit was measured with it).
pub const MAX_PINNED_FILENAME: usize = 256;

/// One public send of a game claim, as it will be declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedSend {
    /// The execution gas it declares: what it is charged in full if it reverts.
    pub gas_limit: u64,
    /// At least the bytes settlement will charge for it (its instruction plus the signed
    /// transaction around it).
    pub bytes_cap: u64,
    /// Native LEZ the action itself moves out of the payer (a transfer's amount; 0 otherwise).
    pub debit: u128,
}

impl PinnedSend {
    /// A ChunkTech piece carrying `data_len` bytes, whose instruction is `instruction_len`.
    #[must_use]
    pub fn piece(data_len: usize, instruction_len: usize) -> Self {
        Self {
            gas_limit: piece_gas_limit(data_len),
            bytes_cap: bytes_cap(instruction_len),
            debit: 0,
        }
    }

    /// A ChunkTech manifest whose instruction is `instruction_len` bytes.
    #[must_use]
    pub fn manifest(instruction_len: usize) -> Self {
        Self {
            gas_limit: GAME_MANIFEST_GAS_LIMIT,
            bytes_cap: bytes_cap(instruction_len),
            debit: 0,
        }
    }

    /// `InitializeHolding`, whose instruction is `instruction_len` bytes.
    #[must_use]
    pub fn holding_open(instruction_len: usize) -> Self {
        Self {
            gas_limit: HOLDING_OPEN_GAS_LIMIT,
            bytes_cap: bytes_cap(instruction_len),
            debit: 0,
        }
    }

    /// A mint v5 claim with its prompt, whose instruction is `instruction_len` bytes (0.5.0).
    #[must_use]
    pub fn prompt_claim(instruction_len: usize) -> Self {
        Self {
            gas_limit: PROMPT_CLAIM_GAS_LIMIT,
            bytes_cap: bytes_cap(instruction_len),
            debit: 0,
        }
    }

    /// A mint v6 claim, whose instruction is `instruction_len` bytes (0.7.0). Its account list is
    /// longer than any other's (two draws pages and the clock): 32 bytes more for each.
    #[must_use]
    pub fn draw_claim(instruction_len: usize) -> Self {
        Self {
            gas_limit: DRAW_CLAIM_GAS_LIMIT,
            bytes_cap: bytes_cap(instruction_len + 192),
            debit: 0,
        }
    }

    /// A copy sent to another public account, whose instruction is `instruction_len` bytes (0.6.0).
    #[must_use]
    pub fn nft_transfer(instruction_len: usize) -> Self {
        Self {
            gas_limit: NFT_SEND_GAS_LIMIT,
            bytes_cap: bytes_cap(instruction_len),
            debit: 0,
        }
    }

    /// A public native transfer of `amount` (the holding's funding, when the chain won't take
    /// a holding opened with two signers).
    #[must_use]
    pub fn transfer(amount: u128) -> Self {
        Self {
            gas_limit: FALLBACK_TRANSFER_GAS_LIMIT,
            // A transfer's instruction is a few dozen bytes.
            bytes_cap: bytes_cap(64),
            debit: amount,
        }
    }

    /// What admission holds from the payer for this send at `quote`'s base fees.
    #[must_use]
    pub fn reserve_at(&self, quote: &FeeStateQuote) -> u128 {
        assess::fee_for(
            self.gas_limit,
            self.bytes_cap,
            0,
            quote.base_fee_exec,
            quote.base_fee_stor,
        )
    }

    /// The fee cap it declares: the reserve at the base fees `headroom_blocks` full blocks past
    /// `quote` (the steepest climb allowed), as the wallet prices a cap. Only a cap: the payer
    /// is charged the cycles it used and its bytes at the block's base fees.
    #[must_use]
    pub fn max_fee(&self, quote: &FeeStateQuote, headroom_blocks: u64) -> u128 {
        let (exec, stor) = base_fee_ceilings(quote, headroom_blocks);
        assess::fee_for(self.gas_limit, self.bytes_cap, 0, exec, stor)
    }

    /// The wallet's fee parameters for this send: both fields pinned, so it is not simulated.
    #[must_use]
    pub fn fee_params(&self, quote: &FeeStateQuote, headroom_blocks: u64) -> FeeParams {
        FeeParams {
            gas_limit: Some(self.gas_limit),
            max_fee: Some(self.max_fee(quote, headroom_blocks)),
            ..FeeParams::default()
        }
    }
}

/// The execution gas a piece of `data_len` bytes declares.
#[must_use]
pub fn piece_gas_limit(data_len: usize) -> u64 {
    let kib = u64::try_from(data_len.div_ceil(1024)).unwrap_or(u64::MAX);
    GAME_PIECE_GAS_BASE
        .saturating_add(GAME_PIECE_GAS_PER_KIB.saturating_mul(kib))
        .min(market::MAX_GAS_EXEC)
}

/// At least the bytes settlement charges a send whose instruction is `instruction_len` bytes.
#[must_use]
pub fn bytes_cap(instruction_len: usize) -> u64 {
    u64::try_from(instruction_len)
        .unwrap_or(u64::MAX)
        .saturating_add(PUBLIC_TX_OVERHEAD_BYTES)
        .min(market::MAX_GAS_STOR)
}

/// The execution and storage base fees after `blocks` full blocks past `quote`, the steepest
/// climb the fee market allows: the wallet's own ceilings (`WalletCore::base_fee_ceilings`,
/// private there), from the public market rules.
#[must_use]
pub fn base_fee_ceilings(quote: &FeeStateQuote, blocks: u64) -> (u64, u64) {
    let climb = |base, max_gas, target, damping, lo, hi| {
        (0..blocks).fold(base, |fee, _| {
            market::next_base_fee(fee, max_gas, target, damping, lo, hi)
        })
    };
    (
        climb(
            quote.base_fee_exec,
            market::MAX_GAS_EXEC,
            market::TARGET_GAS_EXEC,
            market::D_EXEC,
            market::BASE_FEE_EXEC_MIN,
            market::BASE_FEE_EXEC_MAX,
        ),
        climb(
            quote.base_fee_stor,
            market::MAX_GAS_STOR,
            market::TARGET_GAS_STOR,
            market::D_STOR,
            market::BASE_FEE_STOR_MIN,
            market::BASE_FEE_STOR_MAX,
        ),
    )
}

/// What the payer must hold before the first of `sends` goes out: the reserve of each at
/// `quote`'s base fees, plus what each moves out. A send is charged at most its reserve, so a
/// payer holding this can make every one of them, one after another, even if each reverted.
#[must_use]
pub fn need(sends: &[PinnedSend], quote: &FeeStateQuote) -> u128 {
    sends.iter().fold(0u128, |sum, s| {
        sum.saturating_add(s.reserve_at(quote))
            .saturating_add(s.debit)
    })
}

/// The refusal when the payer holds less than [`need`]. It says "not enough", and never
/// "nothing was sent" (the app reads that as a network failure): no transaction went out.
#[must_use]
pub fn short_words(account: &str, have: u128, need: u128) -> String {
    format!(
        "Not enough LEZ: {account} holds {have}, and this claim's sends may reserve up to {need}. \
         No transaction went out."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote(exec: u64, stor: u64) -> FeeStateQuote {
        FeeStateQuote {
            height: 1,
            base_fee_exec: exec,
            base_fee_stor: stor,
            next_base_fee_exec_floor: exec,
            next_base_fee_exec_ceiling: exec,
            next_base_fee_stor_floor: stor,
            next_base_fee_stor_ceiling: stor,
            max_gas_exec: market::MAX_GAS_EXEC,
            max_gas_stor: market::MAX_GAS_STOR,
        }
    }

    #[test]
    fn a_pinned_send_reserves_its_limit_and_caps_at_the_climbed_fees() {
        let q = quote(16, 13);
        let s = PinnedSend::holding_open(80);
        assert_eq!(s.gas_limit, HOLDING_OPEN_GAS_LIMIT);
        assert_eq!(s.bytes_cap, 80 + PUBLIC_TX_OVERHEAD_BYTES);
        let reserve = s.reserve_at(&q);
        assert_eq!(
            reserve,
            u128::from(HOLDING_OPEN_GAS_LIMIT) * 16 + u128::from(s.bytes_cap) * 13
        );
        // The wallet's default headroom is 5 full blocks: each raises a base fee by an eighth.
        let (exec, stor) = base_fee_ceilings(&q, 5);
        assert!(exec > 16 && stor > 13, "{exec} {stor}");
        let mut e = 16u64;
        for _ in 0..5 {
            e += (e / 8).max(1);
        }
        assert_eq!(exec, e);
        let cap = s.max_fee(&q, 5);
        assert!(cap > reserve, "the cap covers the reserve after a climb");
        // No headroom: the cap is the reserve at the quote itself (the least the sequencer takes).
        assert_eq!(s.max_fee(&q, 0), reserve);
        let p = s.fee_params(&q, 5);
        assert_eq!(p.gas_limit, Some(HOLDING_OPEN_GAS_LIMIT));
        assert_eq!(p.max_fee, Some(cap));
        assert_eq!(p.tip, 0);
    }

    #[test]
    fn a_piece_limit_grows_with_its_size_up_to_the_largest_measured() {
        assert_eq!(
            piece_gas_limit(1),
            GAME_PIECE_GAS_BASE + GAME_PIECE_GAS_PER_KIB
        );
        assert_eq!(
            piece_gas_limit(4096),
            GAME_PIECE_GAS_BASE + 4 * GAME_PIECE_GAS_PER_KIB
        );
        assert!(piece_gas_limit(MAX_PINNED_PIECE) > piece_gas_limit(16 * 1024));
        assert!(piece_gas_limit(MAX_PINNED_PIECE) <= market::MAX_GAS_EXEC);
    }

    #[test]
    fn every_limit_is_half_again_over_what_was_measured() {
        // Cycles the LEZ v0.4.1 wallet measured by dry run on the official testnet, 2026-12-26
        // (`network.rs`): (bytes a piece carries, cycles).
        for (len, cycles) in [
            (1usize, 5_050u64),
            (1024, 6_603),
            (2535, 8_863),
            (16 * 1024, 30_021),
            (64 * 1024, 104_998),
            (64 * 1024 + 1, 104_997),
            (128 * 1024, 204_958),
            (MAX_PINNED_PIECE, 404_844),
        ] {
            let limit = piece_gas_limit(len);
            assert!(
                limit * 2 >= cycles * 3,
                "piece of {len}: {limit} for {cycles}"
            );
        }
        // A manifest with a 256-byte name, `InitializeHolding`, and the bytes beyond an
        // instruction with two new signers.
        assert!(GAME_MANIFEST_GAS_LIMIT * 2 >= 11_664 * 3);
        assert!(HOLDING_OPEN_GAS_LIMIT * 2 >= 41_488 * 3);
        assert!(NFT_SEND_GAS_LIMIT * 2 >= 37_000 * 3);
        assert!(PUBLIC_TX_OVERHEAD_BYTES * 2 >= 784 * 3);
        assert!(FALLBACK_TRANSFER_GAS_LIMIT > 0);
    }

    #[test]
    fn the_need_covers_every_send_still_to_go_and_what_it_moves() {
        let q = quote(20, 10);
        let piece = PinnedSend::piece(3000, 3100);
        let manifest = PinnedSend::manifest(200);
        let holding = PinnedSend::holding_open(70);
        let all = [piece, manifest, holding];
        assert_eq!(
            need(&all, &q),
            piece.reserve_at(&q) + manifest.reserve_at(&q) + holding.reserve_at(&q)
        );
        // A piece already stored isn't counted again; a transfer counts its amount.
        assert_eq!(
            need(&[manifest, holding], &q),
            manifest.reserve_at(&q) + holding.reserve_at(&q)
        );
        let t = PinnedSend::transfer(3_000_000);
        assert_eq!(need(&[t], &q), t.reserve_at(&q) + 3_000_000);
        assert_eq!(need(&[], &q), 0);
    }

    #[test]
    fn the_shortfall_words_never_read_as_a_network_failure() {
        let w = short_words("Abc", 5, 9);
        assert!(w.contains("Not enough LEZ"), "{w}");
        assert!(w.contains("holds 5") && w.contains("up to 9"), "{w}");
        let l = w.to_ascii_lowercase();
        for net in [
            "nothing was sent",
            "timeout",
            "timed out",
            "connection",
            "could not reach",
        ] {
            assert!(!l.contains(net), "{w}");
        }
    }
}
