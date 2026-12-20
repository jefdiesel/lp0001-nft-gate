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
