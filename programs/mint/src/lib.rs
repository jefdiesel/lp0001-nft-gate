// SPDX-License-Identifier: MIT OR Apache-2.0
//! LP-0001 S1 spike programs:
//! - [`mint`]: program-owned NFT master + atomic native LEZ payment + clock/room close switch.
//! - [`room`]: tiny stand-in room counter program tracking `total` and `after_cutoff` entries.

pub mod mint;
pub mod room;

#[cfg(test)]
mod tests;
