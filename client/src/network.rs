// SPDX-License-Identifier: MIT OR Apache-2.0
//! Profile-based network configuration for `gate-cli`.
//!
//! Default profile: `lez-testnet` (official LEZ v0.4.1 testnet `https://testnet.lez.logos.co`,
//! with zone ID and channel ID pinned and Logos's reference NFT program
//! `DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w`).
//! Local test mode: `--network local` (enforces loopback-only RPC safety).
//! Custom profiles: pass a JSON file path to `--network <path>`.

use std::path::Path;

use anyhow::{anyhow, bail, Context as _, Result};
use serde::Deserialize;

pub const DEFAULT_NETWORK: &str = "lez-testnet";

const LEZ_TESTNET_JSON: &str = include_str!("../../networks/lez-testnet.json");
const LOCAL_JSON: &str = include_str!("../../networks/local.json");

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProfilePrograms {
    #[serde(default)]
    pub nft: String,
    #[serde(default)]
    pub gate: String,
    #[serde(default)]
    pub gate_image_id: String,
    #[serde(default)]
    pub consumer: String,
    #[serde(default)]
    pub lez_chunk: Vec<String>,
}

// ── Pinned gas limits for a game claim's public sends (helper 0.3.3, `--no-simulate`) ───────
//
// A game claim stores its run record on ChunkTech (`lez_chunk` above: one piece, then the
// manifest) and opens an NFT holding on Logos's reference NFT program (`nft`, `DCRRy1…mw6w`,
// `InitializeHolding`). These sends declare the limits below instead of being simulated with
// RISC Zero's r0vm first (see `pinned.rs`). A send that runs past its limit reverts and is
// charged the whole limit, so each is 1.5 times the most cycles measured, rounded up.
//
// Measured 2026-12-26 by dry run (`pioneers-cli app measure-claim-sends`: the LEZ v0.4.1
// wallet's own simulation, `DryRunReport::Public`, nothing sent) on the official testnet,
// against ChunkTech `Gh1qTEPB…CRVb` and the reference NFT program, paid by a funded test
// account and by a fresh one (the same cycles; a fresh payer's transaction is 33 bytes longer):
// - a piece: 5,050 cycles for 1 byte, 6,603 for 1 KiB, 30,021 for 16 KiB, 104,998 for 64 KiB,
//   204,958 for 128 KiB and 404,844 for 256 KiB (data that doesn't compress), so about
//   5,050 + 1,562 a KiB; a 16,815-byte Santa Run run (2,535 bytes in zstd) used 8,863;
// - a manifest: 8,110 to 8,211 cycles with the name `replay.json`, 11,413 to 11,664 with a
//   256-byte name;
// - `InitializeHolding`: 41,488 cycles with two signers and with the holding paying, for both of
//   Santa Run's collections (`r5Zgjo…29g`, `7zJXMM…R32V`), never reverting;
// - a native transfer: 0 cycles (it runs as protocol code);
// - charged bytes beyond the instruction: 440 with one signer, 473 with one new signer, 538
//   for a new holding paying alone, 751 with two signers one of them a new holding, 784 with two
//   new signers.

/// A ChunkTech piece declares `GAME_PIECE_GAS_BASE + GAME_PIECE_GAS_PER_KIB × KiB carried`:
/// 1.5 times the measured line, so 609,200 for 256 KiB (404,844 measured) and 14,650 for the
/// measured run (8,863).
pub const GAME_PIECE_GAS_BASE: u64 = 7_600;
pub const GAME_PIECE_GAS_PER_KIB: u64 = 2_350;
/// A ChunkTech manifest of one piece, with a file name of up to 256 bytes (11,664 measured).
pub const GAME_MANIFEST_GAS_LIMIT: u64 = 17_500;
/// `InitializeHolding` with two signers (the holding and the payer) or the holding alone
/// (41,488 measured).
pub const HOLDING_OPEN_GAS_LIMIT: u64 = 62_500;
/// A mint v5 claim with a prompt of up to 120 bytes: 1.5 times the heaviest measured (181,647
/// cycles, a prompt of 120 threes, each read as the word "three"; "king" measured 139,082).
pub const PROMPT_CLAIM_GAS_LIMIT: u64 = 273_000;
/// A mint v6 claim of a free collection open to all (helper 0.7.0), from the program's tests
/// (programs/mint, v6). A claim with a price, an allowlist or a limit needs up to 428,000.
pub const DRAW_CLAIM_GAS_LIMIT: u64 = 306_000;
/// A copy sent to another public account (`Transfer`, helper 0.6.0): 1.5 times the most measured
/// for one (Names Wallet: 28,000 to 37,000). Two sends on the official testnet, 2026-12-31, were
/// each charged 27,276 cycles and bytes together.
pub const NFT_SEND_GAS_LIMIT: u64 = 56_000;
/// The native transfer that funds a holding when the wallet won't build the two-signer send
/// (0 measured: a little room in case protocol code is ever counted).
pub const FALLBACK_TRANSFER_GAS_LIMIT: u64 = 1_000;
/// Bytes a signed public transaction is charged beyond its instruction (accounts, nonces,
/// signatures, a new signer's initial key): 784 measured at most.
pub const PUBLIC_TX_OVERHEAD_BYTES: u64 = 1_200;

#[derive(Debug, Clone, Deserialize)]
pub struct NetworkProfile {
    pub name: String,
    #[serde(default)]
    pub about: String,
    pub lez_version: String,
    pub rpc: String,
    /// When true (local test mode), `gate-cli` refuses any non-loopback sequencer URL.
    #[serde(default)]
    pub loopback_only: bool,
    /// Pinned zone ID (64 hex, RPC `getZoneId`), empty when unpinned (e.g. fresh local chain).
    #[serde(default)]
    pub zone_id: String,
    /// Pinned channel ID (64 hex, RPC `getChannelId`), distinct from `zone_id`.
    #[serde(default)]
    pub channel_id: String,
    #[serde(default)]
    pub programs: ProfilePrograms,
}

impl NetworkProfile {
    pub fn load(selector: &str) -> Result<Self> {
        let raw = match selector.trim() {
            "" | "lez-testnet" => LEZ_TESTNET_JSON.to_owned(),
            "local" => LOCAL_JSON.to_owned(),
            path => std::fs::read_to_string(Path::new(path))
                .with_context(|| format!("reading network profile {path}"))?,
        };
        let profile: Self = serde_json::from_str(&raw)
            .with_context(|| format!("parsing network profile {selector}"))?;
        if profile.rpc.trim().is_empty() {
            bail!("network profile '{}' has an empty rpc URL", profile.name);
        }
        Ok(profile)
    }

    pub fn pinned_zone(&self) -> Result<Option<[u8; 32]>> {
        parse_opt_hex32("profile zone_id", &self.zone_id)
    }

    pub fn pinned_channel(&self) -> Result<Option<[u8; 32]>> {
        parse_opt_hex32("profile channel_id", &self.channel_id)
    }

    /// Validates `rpc` against this profile's loopback safety rule.
    pub fn validate_rpc(&self, rpc: &str) -> Result<url::Url> {
        let url: url::Url = rpc
            .parse()
            .context("--sequencer / profile rpc is not a URL")?;
        if self.loopback_only {
            let host = url.host_str().unwrap_or_default();
            if !matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1") {
                bail!(
                    "{rpc} is not loopback; profile '{}' is local-only (use --network lez-testnet or a non-loopback profile for remote RPCs)",
                    self.name
                );
            }
        }
        Ok(url)
    }
}

pub fn parse_opt_hex32(label: &str, text: &str) -> Result<Option<[u8; 32]>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let bytes = gate_verify::unhex32(trimmed).map_err(|e| anyhow!("{label}: {e}"))?;
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_is_official_testnet_with_distinct_zone_and_channel() {
        let p = NetworkProfile::load(DEFAULT_NETWORK).unwrap();
        assert_eq!(p.name, "lez-testnet");
        assert_eq!(p.lez_version, "0.4.1");
        assert_eq!(p.rpc, "https://testnet.lez.logos.co");
        assert!(!p.loopback_only);
        assert_eq!(
            p.zone_id,
            "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb"
        );
        assert_eq!(
            p.channel_id,
            "0404040404040404040404040404040404040404040404040404040404040404"
        );
        assert_ne!(p.zone_id, p.channel_id);
        assert_eq!(
            p.programs.nft,
            "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w"
        );
        assert_eq!(
            p.programs.lez_chunk,
            vec![
                "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb".to_owned(),
                "G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE".to_owned(),
            ]
        );
        assert!(p.validate_rpc(&p.rpc).is_ok());
    }

    #[test]
    fn local_profile_enforces_loopback_safety() {
        let p = NetworkProfile::load("local").unwrap();
        assert!(p.loopback_only);
        assert!(p.validate_rpc("http://127.0.0.1:3310").is_ok());
        assert!(p.validate_rpc("http://localhost:3040").is_ok());
        assert!(p.validate_rpc("https://testnet.lez.logos.co").is_err());
    }
}
