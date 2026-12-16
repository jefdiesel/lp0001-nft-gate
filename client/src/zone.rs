// SPDX-License-Identifier: MIT OR Apache-2.0
//! Zone-bound signing and chain identity verification for LEZ v0.4.1 (modeled on `lez-nft`'s
//! `cli/src/zone.rs`).
//!
//! `zone_id` (`getZoneId`) and `channel_id` (`getChannelId`) are distinct on LEZ v0.4.1.
//! Any pinned zone ID is verified against `getZoneId` before anything is signed; a mismatch
//! stops immediately. Any pinned channel ID is likewise verified against `getChannelId`.

use anyhow::{anyhow, bail, Result};

/// The LEZ version this build speaks (`networks/lez-versions.json` `build`, via `build.rs`).
pub const LEZ_VERSION: &str = env!("LEZ_BUILD_VERSION");

fn hex(bytes: &[u8; 32]) -> String {
    gate_verify::hex(bytes)
}

/// Decides the zone to sign for from the pinned zone (from `--zone`, config, or network profile)
/// and what the sequencer at `rpc` reported via `getZoneId`: both must agree; one is enough;
/// neither is an error.
pub fn choose_zone(
    pinned: Option<[u8; 32]>,
    from_rpc: Result<[u8; 32], String>,
    rpc: &str,
) -> Result<[u8; 32]> {
    match (pinned, from_rpc) {
        (Some(pinned), Ok(served)) if pinned != served => bail!(
            "the sequencer at {rpc} serves zone {}, but gate-cli pins zone {} (override with --zone or GATE_ZONE_ID): wrong chain. Nothing was sent.",
            hex(&served),
            hex(&pinned)
        ),
        (Some(pinned), _) => Ok(pinned),
        (None, Ok(served)) => Ok(served),
        (None, Err(why)) => bail!(
            "can't tell which zone the sequencer at {rpc} is ({why}), and no zone_id is pinned"
        ),
    }
}

/// Verifies a pinned `channel_id` against what the sequencer reported via `getChannelId`
/// (distinct from `zone_id` / `getZoneId`). If the RPC is unreachable and a pin is set, allows
/// offline inspection; if both are present and disagree, refuses before signing.
pub fn check_channel(
    pinned: Option<[u8; 32]>,
    from_rpc: Result<[u8; 32], String>,
    rpc: &str,
) -> Result<Option<[u8; 32]>> {
    match (pinned, from_rpc) {
        (Some(pinned), Ok(served)) if pinned != served => bail!(
            "the sequencer at {rpc} serves channel {}, but gate-cli pins channel {} (override with --channel or GATE_CHANNEL_ID): wrong chain. Nothing was sent.",
            hex(&served),
            hex(&pinned)
        ),
        (Some(pinned), _) => Ok(Some(pinned)),
        (None, Ok(served)) => Ok(Some(served)),
        (None, Err(_)) => Ok(None),
    }
}

/// Verifies the pinned zone against `getZoneId` (and optional pinned channel against
/// `getChannelId`) at `rpc`. Returns the verified zone ID for zone-bound signing when
/// `cfg(lez_signs_zone)` is active.
#[cfg(lez_signs_zone)]
pub async fn verify_rpc_ids(
    rpc: &str,
    pinned_zone: Option<[u8; 32]>,
    pinned_channel: Option<[u8; 32]>,
) -> Result<(Option<[u8; 32]>, Option<[u8; 32]>)> {
    use sequencer_service_rpc::{RpcClient as _, SequencerClientBuilder};
    let client = SequencerClientBuilder::default().build(rpc);
    let served_zone = match &client {
        Ok(c) => c
            .get_zone_id()
            .await
            .map(|z| z.0)
            .map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let zone = if pinned_zone.is_some() || served_zone.is_ok() {
        Some(choose_zone(pinned_zone, served_zone, rpc)?)
    } else {
        None
    };
    let channel = if pinned_channel.is_some() {
        let served_channel = match &client {
            Ok(c) => c
                .get_channel_id()
                .await
                .map(|id| id.0)
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        check_channel(pinned_channel, served_channel, rpc)?
    } else {
        None
    };
    Ok((zone, channel))
}

#[cfg(not(lez_signs_zone))]
pub async fn verify_rpc_ids(
    _rpc: &str,
    _pinned_zone: Option<[u8; 32]>,
    pinned_channel: Option<[u8; 32]>,
) -> Result<(Option<[u8; 32]>, Option<[u8; 32]>)> {
    Ok((None, pinned_channel))
}

pub fn parse_override(label: &str, value: Option<&str>) -> Result<Option<[u8; 32]>> {
    match value.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => gate_verify::unhex32(s)
            .map(Some)
            .map_err(|e| anyhow!("{label}: {e}")),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [u8; 32] = [0xA1; 32];
    const B: [u8; 32] = [0xB2; 32];

    #[test]
    fn choose_zone_enforces_pin_match() {
        assert_eq!(choose_zone(Some(A), Err("down".into()), "r").unwrap(), A);
        assert_eq!(choose_zone(None, Ok(B), "r").unwrap(), B);
        assert_eq!(choose_zone(Some(A), Ok(A), "r").unwrap(), A);
        let refused = choose_zone(Some(A), Ok(B), "https://rpc")
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("serves zone b2b2") && refused.contains("pins zone a1a1"),
            "{refused}"
        );
        assert!(choose_zone(None, Err("down".into()), "r").is_err());
    }

    #[test]
    fn check_channel_rejects_mismatch() {
        assert_eq!(check_channel(Some(A), Ok(A), "r").unwrap(), Some(A));
        assert!(check_channel(Some(A), Ok(B), "r").is_err());
    }

    #[test]
    fn build_version_matches_table() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../networks/lez-versions.json")).unwrap();
        assert_eq!(table["build"], LEZ_VERSION);
        assert_eq!(
            table["versions"][LEZ_VERSION]["signs_zone"] == true,
            cfg!(lez_signs_zone)
        );
    }
}
