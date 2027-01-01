// SPDX-License-Identifier: MIT OR Apache-2.0
//! Logos Pioneers mint program: owns the collection's NFT master via an initializer-bound PDA,
//! sells copies for native LEZ atomically (or free when `price == 0`), and folds
//! `InitializeHolding` for 1-tx private claims. Claims stay open until supply runs out.
//! `mint_v3` is the v3 program (a separate guest bin): v2 plus an optional minter.
//! `mint_v4` is the v4 program: v3 plus a note on each copy.
//! `mint_v5` is the v5 program: each copy is made from a prompt, one per words.
//! `mint_v6` is the v6 program: random copies, an allowlist, a limit per wallet, a price.

pub mod mint;
pub mod mint_v3;
pub mod mint_v4;
pub mod mint_v5;
pub mod mint_v6;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_v3;
#[cfg(test)]
mod tests_v4;
#[cfg(test)]
mod tests_v5;
#[cfg(test)]
mod tests_v6;
