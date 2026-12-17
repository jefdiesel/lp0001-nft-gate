// SPDX-License-Identifier: MIT OR Apache-2.0
//! Network configuration, persisted settings, fee/cost constants, and URL validation.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const MODULE_VERSION: &str = "0.3.0";
pub const WALLET_SDK_NAME: &str = "names-wallet";
pub const WALLET_SDK_VERSION: &str = "1.1";
pub const OWNER_APP: &str = "logos_pioneers";

pub const DEFAULT_ART_CID: &str = "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw";
pub const DEFAULT_CHUNK_PROGRAMS: &[&str] = &[
    "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb",
    "G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE",
];
pub const DEFAULT_SUBMISSION_ID: &str =
    "a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa";

// Measured atomic LEZ costs (testnet base fee 9/8):
// - Move to private (shield): ~5.5M
// - Private Mint::Claim (Mode 3A, price=0): ~6.3M net (~10.3M on hand)
// - Private Gate::Prove (on-chain): ~4.6M net (~8.6M on hand)
// - Public Room::Act (enter/post): ~1.45M net (~1.8M on hand)
// About 18M spent total; the Logos Pioneers faucet gives 25M once per account.
pub const DEFAULT_SHIELD_FEE_RESERVE: u128 = 5_500_000;
pub const DEFAULT_CLAIM_NET_COST: u128 = 6_500_000;
pub const DEFAULT_CLAIM_FEE_RESERVE: u128 = 10_500_000;
pub const DEFAULT_PROVE_FEE_RESERVE: u128 = 9_500_000;
pub const DEFAULT_ENTER_FEE_RESERVE: u128 = 3_000_000;
/// Total upfront public LEZ for a full run (about 18M spent, 25M given by the Pioneers faucet).
pub const DEFAULT_FULL_RUN_NEEDED: u128 = 25_000_000;
pub const DEFAULT_FAUCET_URL: &str = "https://lez.itsremi.app/faucet/pioneers";
pub const DEFAULT_LNS_REGISTRY: &str = "7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkConfig {
    pub network_id: String,
    pub network_label: String,
    pub rpc: String,
    pub zone_id: String,
    pub channel: String,
    pub nft_program: String,
    pub gate: String,
    pub gate_image_id: String,
    /// Left empty on testnet04 until Logos Pioneers Mint is deployed.
    #[serde(default)]
    pub mint_program: String,
    #[serde(default)]
    pub mint_salt: String,
    #[serde(default)]
    pub mint_staging: String,
    #[serde(default)]
    pub mint_config: String,
    /// Left empty on testnet04 until Logos Pioneers Room is deployed.
    #[serde(default)]
    pub room_program: String,
    #[serde(default)]
    pub room_state: String,
    /// Left empty on testnet04 until Logos Pioneers Collection is deployed.
    #[serde(default)]
    pub collection: String,
    #[serde(default = "default_submission_id")]
    pub submission_id: String,
    #[serde(default = "default_art_cid")]
    pub art_cid: String,
    #[serde(default = "default_chunk_programs")]
    pub chunk_programs: Vec<String>,
    /// Empty until the testnet faucet URL is published.
    #[serde(default)]
    pub faucet_url: String,
    /// Empty until release binaries are published.
    #[serde(default)]
    pub helper_url: String,
    #[serde(default)]
    pub helper_sha256: String,
    #[serde(default)]
    pub prover_url: String,
    #[serde(default)]
    pub prover_sha256: String,
    /// LNS registry program ID on this network for read-only reverse lookups via `getAccountView`.
    #[serde(default = "default_lns_registry")]
    pub lns_registry: String,
    /// Network profile name passed to `pioneers-cli --network` (`lez-testnet` or `local`).
    #[serde(default = "default_cli_network")]
    pub cli_network: String,
    #[serde(default = "default_claim_reserve")]
    pub claim_fee_reserve: u128,
    #[serde(default = "default_prove_reserve")]
    pub prove_fee_reserve: u128,
    #[serde(default = "default_enter_reserve")]
    pub enter_fee_reserve: u128,
    #[serde(default = "default_shield_reserve")]
    pub shield_fee_reserve: u128,
    #[serde(default = "default_full_run_needed")]
    pub full_run_needed: u128,
}

fn default_submission_id() -> String {
    DEFAULT_SUBMISSION_ID.to_owned()
}
fn default_art_cid() -> String {
    DEFAULT_ART_CID.to_owned()
}
fn default_chunk_programs() -> Vec<String> {
    DEFAULT_CHUNK_PROGRAMS
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}
fn default_lns_registry() -> String {
    DEFAULT_LNS_REGISTRY.to_owned()
}
fn default_cli_network() -> String {
    "lez-testnet".to_owned()
}
fn default_claim_reserve() -> u128 {
    DEFAULT_CLAIM_FEE_RESERVE
}
fn default_prove_reserve() -> u128 {
    DEFAULT_PROVE_FEE_RESERVE
}
fn default_enter_reserve() -> u128 {
    DEFAULT_ENTER_FEE_RESERVE
}
fn default_shield_reserve() -> u128 {
    DEFAULT_SHIELD_FEE_RESERVE
}
fn default_full_run_needed() -> u128 {
    DEFAULT_FULL_RUN_NEEDED
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            network_id: "testnet04".to_owned(),
            network_label: "Logos LEZ testnet 0.4.1".to_owned(),
            rpc: "https://testnet.lez.logos.co".to_owned(),
            zone_id: "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb".to_owned(),
            channel: "0404040404040404040404040404040404040404040404040404040404040404".to_owned(),
            nft_program: "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w".to_owned(),
            gate: "2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je".to_owned(),
            gate_image_id: "614b3d674c522c3034666e99a789c655531570334f9ce3d25f6941032cc63c1d"
                .to_owned(),
            mint_program: "ExAMVE3LNeCgUhiSgLKot338XW8eSmSicb1SZTVUKBXN".to_owned(),
            mint_salt: "2aeb0c3cf066722b0763b65443094ce9be1b5bdb7279637cdd8beef12f38f591"
                .to_owned(),
            mint_staging: "GbG6rN2rRRjUmVP3oA9Z1kBW9SaFj6oBcdWdmjbAwU3r".to_owned(),
            mint_config: "H25kNSuciWPV3rpNLVWGXCwDCik3AiQfUqc1H2JkRZHK".to_owned(),
            room_program: "3WDzj5SsG7kS8z4Jrzbb46MXHhkYDrYEDgHtfubwDsEY".to_owned(),
            room_state: "CxfHj8DYeui6xkZCWFutfxNXoGvE2uH8nAv6R7PbaGkU".to_owned(),
            collection: "BbxXG4eshE44L9CyyRfvGp9Cf8RucgEMoaNBWgDJk4mb".to_owned(),
            submission_id: DEFAULT_SUBMISSION_ID.to_owned(),
            art_cid: DEFAULT_ART_CID.to_owned(),
            chunk_programs: default_chunk_programs(),
            faucet_url: DEFAULT_FAUCET_URL.to_owned(),
            helper_url: String::new(),
            helper_sha256: String::new(),
            prover_url: String::new(),
            prover_sha256: String::new(),
            lns_registry: DEFAULT_LNS_REGISTRY.to_owned(),
            cli_network: "lez-testnet".to_owned(),
            claim_fee_reserve: DEFAULT_CLAIM_FEE_RESERVE,
            prove_fee_reserve: DEFAULT_PROVE_FEE_RESERVE,
            enter_fee_reserve: DEFAULT_ENTER_FEE_RESERVE,
            shield_fee_reserve: DEFAULT_SHIELD_FEE_RESERVE,
            full_run_needed: DEFAULT_FULL_RUN_NEEDED,
        }
    }
}

impl NetworkConfig {
    /// True once mint, room, and collection IDs are populated for this network.
    pub fn is_deployed(&self) -> bool {
        !self.mint_program.trim().is_empty()
            && !self.room_program.trim().is_empty()
            && !self.collection.trim().is_empty()
            && !self.nft_program.trim().is_empty()
            && !self.gate.trim().is_empty()
    }

    pub fn load_for_dir(data_dir: &Path) -> Self {
        if let Ok(path) = std::env::var("PIONEERS_CONFIG_FILE") {
            let trimmed = path.trim();
            if !trimmed.is_empty() {
                if let Ok(text) = std::fs::read_to_string(trimmed) {
                    if let Ok(cfg) = serde_json::from_str::<Self>(&text) {
                        return cfg;
                    }
                }
            }
        }
        let local_path = data_dir.join("network.json");
        if let Ok(text) = std::fs::read_to_string(&local_path) {
            if let Ok(cfg) = serde_json::from_str::<Self>(&text) {
                return cfg;
            }
        }
        Self::default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserSettings {
    #[serde(default)]
    pub custom_faucet_url: String,
}

impl UserSettings {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("settings.json");
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        let path = data_dir.join("settings.json");
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| format!("encode settings: {e}"))?;
        write_private_atomic(&path, &bytes)
    }
}

/// Validates a faucet URL: accepts `https://...`, or `http://` ONLY to `127.0.0.1`, `localhost`,
/// or `[::1]`. Rejects empty, non-HTTP schemes, control characters, and non-loopback `http://`.
pub fn validate_faucet_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("The faucet isn't set up yet.".to_owned());
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("That faucet address is not valid.".to_owned());
    }
    if let Some(rest) = url.strip_prefix("https://") {
        let host_port = rest.split('/').next().unwrap_or("");
        let host = extract_host(host_port);
        if host.is_empty() || host.contains('@') {
            return Err("That faucet address is missing a host name.".to_owned());
        }
        return Ok(normalize_pioneers_faucet_path(url));
    }
    if let Some(rest) = url.strip_prefix("http://") {
        let host_port = rest.split('/').next().unwrap_or("");
        let host = extract_host(host_port);
        let lower = host.to_ascii_lowercase();
        if matches!(lower.as_str(), "127.0.0.1" | "localhost" | "[::1]") {
            return Ok(normalize_pioneers_faucet_path(url));
        }
        return Err(
            "Plain http:// faucet addresses are only allowed on 127.0.0.1 or localhost; use https://."
                .to_owned(),
        );
    }
    Err(
        "A faucet address must start with https:// (or http://127.0.0.1 for local testing)."
            .to_owned(),
    )
}

/// Normalizes a faucet base URL (e.g. `https://lez.itsremi.app`) to `<base>/faucet/pioneers`,
/// while keeping an explicit non-root path (e.g. `/faucet/pioneers` or test path) intact.
pub fn normalize_pioneers_faucet_path(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let after_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    if !after_scheme.contains('/') {
        format!("{trimmed}/faucet/pioneers")
    } else {
        trimmed.to_owned()
    }
}

fn extract_host(authority: &str) -> &str {
    if authority.starts_with('[') {
        if let Some(end) = authority.find(']') {
            return &authority[..=end];
        }
        return "";
    }
    authority.split(':').next().unwrap_or("")
}

/// Validates a 32-byte base58 account/program ID (stripping an optional `Public/` or `Private/` prefix).
pub fn parse_account_b58(raw: &str) -> Result<String, String> {
    let trimmed = raw
        .trim()
        .strip_prefix("Public/")
        .or_else(|| raw.trim().strip_prefix("Private/"))
        .unwrap_or(raw.trim());
    let decoded = bs58::decode(trimmed)
        .into_vec()
        .map_err(|_| "that is not a valid base58 account ID".to_owned())?;
    if decoded.len() != 32 {
        return Err("that is not a 32-byte account ID".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Validates a faucet recipient: either a LEZ v0.4.1 initial key (66 hex chars, for funding a
/// brand-new unseen public account) OR a 32-byte base58 public account ID.
pub fn parse_faucet_recipient(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.len() == 66 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(trimmed.to_ascii_lowercase());
    }
    parse_account_b58(trimmed)
}

/// Atomically writes a file with mode 0600 on Unix.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension("tmp");
    write_private(&tmp, bytes)?;
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot save {}: {e}", path.display()))?;
    Ok(())
}

pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        f.write_all(bytes)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        f.sync_all()
            .map_err(|e| format!("cannot sync {}: {e}", path.display()))?;
        return Ok(());
    }
    #[cfg(not(unix))]
    {
        let mut f = std::fs::File::create(path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        f.write_all(bytes)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(())
    }
}

pub fn ensure_private_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}
