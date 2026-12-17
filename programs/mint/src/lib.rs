// SPDX-License-Identifier: MIT OR Apache-2.0
//! Logos Pioneers mint program: owns the collection's NFT master via an initializer-bound PDA,
//! sells copies for native LEZ atomically (or free when `price == 0`), and folds
//! `InitializeHolding` for 1-tx private claims. Claims stay open until supply runs out.

pub mod mint;

#[cfg(test)]
mod tests;
