// SPDX-License-Identifier: MIT OR Apache-2.0
//! Which row of a collection's table each claim got (`lez-draw/v1`, described in
//! `programs/mint/V6.md`). Only readers use this; the program just records each claim's block.
//!
//! Nothing here checks a drand signature: the caller must, before it uses a round.

use crate::sha256_parts;

pub const DRAW_DOMAIN: &[u8] = b"lez-draw/v1";
/// drand quicknet: when round 1 came out, in milliseconds, and the time between rounds.
pub const DRAND_GENESIS_MS: u64 = 1_692_803_367_000;
pub const DRAND_PERIOD_MS: u64 = 3_000;
/// The round used is the first one this long after the claim block's own timestamp, or later.
pub const DRAND_DELAY_MS: u64 = 30_000;
/// Length of a quicknet signature.
pub const DRAND_SIGNATURE_LEN: usize = 48;

/// What decides one claim: the hash of the block that holds it, and its drand randomness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimDraw {
    pub block_hash: [u8; 32],
    pub randomness: [u8; 32],
}

/// The drand round for a claim in a block with this timestamp (ms). `None` before drand's start
/// or for a timestamp too large to be one.
#[must_use]
pub fn drand_round(block_timestamp_ms: u64) -> Option<u64> {
    let after_start = block_timestamp_ms
        .checked_add(DRAND_DELAY_MS)?
        .checked_sub(DRAND_GENESIS_MS)?;
    Some(after_start.div_ceil(DRAND_PERIOD_MS) + 1)
}

/// A round's randomness: SHA-256 of its signature's raw bytes.
#[must_use]
pub fn drand_randomness(signature: &[u8; DRAND_SIGNATURE_LEN]) -> [u8; 32] {
    sha256_parts(&[signature])
}

/// The seed of claim `number` (from 1).
#[must_use]
pub fn seed(config: &[u8; 32], number: u64, claim: &ClaimDraw) -> [u8; 32] {
    sha256_parts(&[
        DRAW_DOMAIN,
        config,
        &number.to_le_bytes(),
        &claim.block_hash,
        &claim.randomness,
    ])
}

/// An even pick from `0..left`; `left` is at least 1.
fn pick(mut seed: [u8; 32], left: u32) -> u32 {
    let left = u64::from(left);
    let limit = (1_u64 << 32) / left * left;
    loop {
        for word in seed.chunks_exact(4) {
            let word = u64::from(u32::from_le_bytes([word[0], word[1], word[2], word[3]]));
            if word < limit {
                return (word % left) as u32;
            }
        }
        seed = sha256_parts(&[&seed]);
    }
}

/// The rows (from 0) of claims 1, 2, 3.. of a collection with `copies` copies, in claim order.
/// `None` when there are more claims than copies.
#[must_use]
pub fn rows(config: &[u8; 32], copies: u32, claims: &[ClaimDraw]) -> Option<Vec<u32>> {
    if u32::try_from(claims.len()).ok()? > copies {
        return None;
    }
    let mut pool: Vec<u32> = (0..copies).collect();
    Some(
        (1_u64..)
            .zip(claims)
            .map(|(number, claim)| {
                // At most `copies` claims, so the pool is never empty here.
                let index = pick(seed(config, number, claim), pool.len() as u32);
                pool.swap_remove(index as usize)
            })
            .collect(),
    )
}

/// The row of claim `number` (from 1), given the claims up to it or more. `None` when `claims`
/// doesn't reach it or there are more claims than copies.
#[must_use]
pub fn row(config: &[u8; 32], copies: u32, number: u64, claims: &[ClaimDraw]) -> Option<u32> {
    let number = usize::try_from(number).ok()?;
    rows(config, copies, claims.get(..number)?)?.last().copied()
}
