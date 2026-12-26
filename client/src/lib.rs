// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared Logos Pioneers client library (`pioneers_client`).
//!
//! Single code path used by `pioneers-cli`, `gate-cli`, and (via the `pioneers` helper binary)
//! the `logos_pioneers_core` Basecamp native module:
//! - Wallet creation & account management (one public + one private account)
//! - Shielding native LEZ from public to private
//! - Private 1-tx Mode 3A `Mint::Claim` with folded `InitializeHolding`
//! - On-chain `GateMessage::Prove` targeting the Logos Pioneers room program
//! - `RoomMessage::Act` entry + `EntryRecord` / `RoomState` reads
//! - `NOT_SEEN_YET` post-submission inclusion polling (`wait`)
//! - Prover discovery (`prover_status`)
//! - Pinned fees for a game claim's public sends, sent without a simulation (`pinned`, 0.3.3)

pub mod certs;
pub mod guard;
pub mod network;
pub mod ops;
pub mod pinned;
pub mod wait;
pub mod zone;
