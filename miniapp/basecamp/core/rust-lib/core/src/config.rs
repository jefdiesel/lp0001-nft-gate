// SPDX-License-Identifier: MIT OR Apache-2.0
//! Network configuration, persisted settings, fee/cost constants, and URL validation.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const MODULE_VERSION: &str = "0.7.0";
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

pub const DEFAULT_HELPER_URL_DARWIN_ARM64: &str =
    "https://github.com/jefdiesel/lp0001-nft-gate/releases/download/pioneers-tools-2/pioneers-darwin-arm64";
pub const DEFAULT_HELPER_SHA256_DARWIN_ARM64: &str =
    "84925078e8d1edb56aae37359ed2b4af912a50e5d4cac1a9147fc4cb2db095ea";
pub const DEFAULT_PROVER_URL_DARWIN_ARM64: &str =
    "https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-aarch64-apple-darwin.tgz";
pub const DEFAULT_PROVER_SHA256_DARWIN_ARM64: &str =
    "3b50b0393b8e4158e7129add4cfe0cbc536e994b5abc6a3a435e1e6b841c0990";

pub const DEFAULT_HELPER_URL_LINUX_X86_64: &str =
    "https://github.com/jefdiesel/lp0001-nft-gate/releases/download/pioneers-tools-2/pioneers-linux-x86_64";
pub const DEFAULT_HELPER_SHA256_LINUX_X86_64: &str =
    "3488bd9d2d1ecdfe0935f9139da5545577bfa72997d6e99d32c7815d481dc6f1";
pub const DEFAULT_PROVER_URL_LINUX_X86_64: &str =
    "https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-x86_64-unknown-linux-gnu.tgz";
pub const DEFAULT_PROVER_SHA256_LINUX_X86_64: &str =
    "415ca205d4408f5d768b9e4d623f2aac6b869329a6cf965f0c57a88a6dbb5871";

/// True when `raw` (trimmed) is a 64-character lowercase hex SHA-256 digest.
/// Fails closed on empty strings, TODO placeholders, or malformed digests.
pub fn is_valid_sha256(raw: &str) -> bool {
    let s = raw.trim();
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Returns the tool-download platform key for the compiled target (`darwin-arm64` or `linux-x86_64`).
pub fn current_platform_key() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("darwin-arm64"),
        ("linux", "x86_64") => Some("linux-x86_64"),
        _ => None,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformTools {
    #[serde(default)]
    pub helper_url: String,
    #[serde(default)]
    pub helper_sha256: String,
    #[serde(default)]
    pub prover_url: String,
    #[serde(default)]
    pub prover_sha256: String,
}

impl PlatformTools {
    /// True only when both URLs are non-empty and both SHA-256 digests are valid 64-hex strings.
    pub fn is_ready_to_install(&self) -> bool {
        !self.helper_url.trim().is_empty()
            && is_valid_sha256(&self.helper_sha256)
            && self.is_prover_ready_to_install()
    }

    /// True when the shared prover (`r0vm`) download has a URL and a valid SHA-256. Since 0.7.0
    /// the `pioneers` helper ships inside the Logos Pioneers package, so this is all
    /// "Install proving tools" needs to download.
    pub fn is_prover_ready_to_install(&self) -> bool {
        !self.prover_url.trim().is_empty() && is_valid_sha256(&self.prover_sha256)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDownloads {
    #[serde(rename = "darwin-arm64", default = "default_tools_darwin_arm64")]
    pub darwin_arm64: PlatformTools,
    #[serde(rename = "linux-x86_64", default = "default_tools_linux_x86_64")]
    pub linux_x86_64: PlatformTools,
}

impl Default for ToolDownloads {
    fn default() -> Self {
        Self {
            darwin_arm64: default_tools_darwin_arm64(),
            linux_x86_64: default_tools_linux_x86_64(),
        }
    }
}

impl ToolDownloads {
    pub fn for_platform(&self, key: &str) -> Option<&PlatformTools> {
        match key {
            "darwin-arm64" => Some(&self.darwin_arm64),
            "linux-x86_64" => Some(&self.linux_x86_64),
            _ => None,
        }
    }

    pub fn for_current_platform(&self) -> Option<&PlatformTools> {
        current_platform_key().and_then(|k| self.for_platform(k))
    }
}

fn default_tools_darwin_arm64() -> PlatformTools {
    PlatformTools {
        helper_url: DEFAULT_HELPER_URL_DARWIN_ARM64.to_owned(),
        helper_sha256: DEFAULT_HELPER_SHA256_DARWIN_ARM64.to_owned(),
        prover_url: DEFAULT_PROVER_URL_DARWIN_ARM64.to_owned(),
        prover_sha256: DEFAULT_PROVER_SHA256_DARWIN_ARM64.to_owned(),
    }
}

fn default_tools_linux_x86_64() -> PlatformTools {
    PlatformTools {
        helper_url: DEFAULT_HELPER_URL_LINUX_X86_64.to_owned(),
        helper_sha256: DEFAULT_HELPER_SHA256_LINUX_X86_64.to_owned(),
        prover_url: DEFAULT_PROVER_URL_LINUX_X86_64.to_owned(),
        prover_sha256: DEFAULT_PROVER_SHA256_LINUX_X86_64.to_owned(),
    }
}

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
    /// Mint v2 (records each copy's number, so a collection can show one picture per copy).
    /// New collections go here once it is set; listed collections are read under both. Left
    /// empty until it is deployed: then everything behaves as on `mint_program` alone.
    #[serde(default)]
    pub mint_program_v2: String,
    /// Mint v3 (a collection may name a minter, the only account that claims: Finisher NFTs,
    /// printed by the referee). The app never creates or claims on it; it lists its collections
    /// and shows the copies the referee printed to this wallet. Empty: v3 collections are not
    /// shown.
    #[serde(default)]
    pub mint_program_v3: String,
    /// Mint v4 (mint v3 plus a note the minter writes on each copy: the Completion NFTs, printed
    /// by the referee, whose note keeps the run's character, score and time). Like v3, the app
    /// never creates or claims on it itself. Empty: v4 collections are not shown and no game offers
    /// a Completion NFT.
    #[serde(default)]
    pub mint_program_v4: String,
    /// Mint v5 (a copy for each prompt, one owner for the same words): claimed here when another
    /// app asks (`lez.nft.mint`). Empty: no app can ask.
    #[serde(default)]
    pub mint_program_v5: String,
    /// Mint v6 (each copy's piece is drawn after its claim). Empty: not on this network yet.
    #[serde(default)]
    pub mint_program_v6: String,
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
    /// Per-platform download URLs and SHA-256 checksums for `r0vm` 3.1.0 (and, for app versions
    /// before 0.7.0, the `pioneers` helper; 0.7.0 ships the helper inside its package).
    #[serde(default)]
    pub tools: ToolDownloads,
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
    /// The folder holding the shared prover (`.config/logos-prover`) and Names Wallet's
    /// (`.config/logos-names/bin`). Empty means `$HOME`; tests point it at a temp folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prover_home: String,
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
            // Mint v2 (copy records), deployed immutable on the official 0.4.1 testnet 2026-12-23.
            mint_program_v2: "23eARzbKafnY943Ve2tyQ2rN8UTsn2TFFwsT5aY5836K".to_owned(),
            // Mint v3 (minter-gated claims), deployed immutable on the official 0.4.1 testnet
            // 2026-12-24 (Finisher NFTs).
            mint_program_v3: "7k5RtUxNEGzSGVLJMJxdNbT3mTqpwx8jZDtkKbvzxbpx".to_owned(),
            // Mint v4 (a note on each copy), deployed on the official 0.4.1 testnet 2026-12-25
            // (Completion NFTs, Santa Run first).
            mint_program_v4: "2FrbT6PkM9En9ZkYV8CYxVwNXRRqibEsKvnv1PmXngP9".to_owned(),
            // Mint v5 (a copy for each prompt), deployed on the official 0.4.1 testnet 2026-12-29.
            mint_program_v5: "A87cJcWrp5w4t5ttMogoz6b43TKdTnFGgcBfnAeUAjj2".to_owned(),
            // Mint v6 (random copies), deployed on the official 0.4.1 testnet 2027-01-01.
            mint_program_v6: "Go15JrG42mH6MdKfA82b27XD7sAdCRHF8GzbsKAoa6oL".to_owned(),
            mint_salt: "2aeb0c3cf066722b0763b65443094ce9be1b5bdb7279637cdd8beef12f38f591"
                .to_owned(),
            mint_staging: "GbG6rN2rRRjUmVP3oA9Z1kBW9SaFj6oBcdWdmjbAwU3r".to_owned(),
            mint_config: "H25kNSuciWPV3rpNLVWGXCwDCik3AiQfUqc1H2JkRZHK".to_owned(),
            room_program: "4TDED2KZZ3tCWF2786uX7hgtUNTfuHpvN3fuav6p1mG2".to_owned(),
            room_state: "9xCKbQxvfDuDo2GX1pB62m11g9ir3EYZGVBkwLYMvyKg".to_owned(),
            collection: "BbxXG4eshE44L9CyyRfvGp9Cf8RucgEMoaNBWgDJk4mb".to_owned(),
            submission_id: DEFAULT_SUBMISSION_ID.to_owned(),
            art_cid: DEFAULT_ART_CID.to_owned(),
            chunk_programs: default_chunk_programs(),
            faucet_url: DEFAULT_FAUCET_URL.to_owned(),
            tools: ToolDownloads::default(),
            lns_registry: DEFAULT_LNS_REGISTRY.to_owned(),
            cli_network: "lez-testnet".to_owned(),
            claim_fee_reserve: DEFAULT_CLAIM_FEE_RESERVE,
            prove_fee_reserve: DEFAULT_PROVE_FEE_RESERVE,
            enter_fee_reserve: DEFAULT_ENTER_FEE_RESERVE,
            shield_fee_reserve: DEFAULT_SHIELD_FEE_RESERVE,
            full_run_needed: DEFAULT_FULL_RUN_NEEDED,
            prover_home: String::new(),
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
    /// Accounts whose "Share on X" post was copied (step 4 is optional and nothing can check X,
    /// so copying the post completes it). Newest last, at most `POST_COPIED_MAX`.
    #[serde(default)]
    pub post_copied: Vec<String>,
    /// When this wallet's last top-up was sent (ms) and to which public account (0.9.0): the
    /// faucet gives one a day, so the app can say when the next one can be asked for.
    #[serde(default)]
    pub topup_sent_ms: u64,
    #[serde(default)]
    pub topup_account: String,
}

pub const POST_COPIED_MAX: usize = 64;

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
