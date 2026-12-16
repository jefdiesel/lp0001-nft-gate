// SPDX-License-Identifier: MIT OR Apache-2.0
//! Logos Pioneers mint program: owns the collection's NFT master via an initializer-bound PDA,
//! sells copies for native LEZ atomically, folds `InitializeHolding` for 1-tx private buyers,
//! and enforces the room + clock close switch.

pub mod mint;

#[cfg(test)]
mod tests;
