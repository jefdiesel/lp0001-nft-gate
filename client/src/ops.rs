// SPDX-License-Identifier: MIT OR Apache-2.0
//! High-level shared operations for Logos Pioneers (`pioneers-cli` and `logos_pioneers_core`).
//!
//! Single code path covering wallet initialization, balance/holding/room status reads, shielding
//! native LEZ from public to private, 1-tx private Mode 3A `Mint::Claim`, on-chain
//! `GateMessage::Prove` (with the fail-closed outcome guard), `RoomMessage::Act` entry,
//! `NOT_SEEN_YET` waiting, and prover discovery.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub mod draw;
pub mod prompt;
pub mod send;

use anyhow::{anyhow, bail, Context as _, Result};
use common::{transaction::LeeTransaction, HashType};
use gate_core::{Fact, GateState, Sha2};
use gate_interface::{ConsumerState, GateMessage};
use gate_wallet_rules::{ObservedPrivate, ObservedPublic, States, Step, WalletError};
use lee::privacy_preserving_transaction::circuit::{Dependency, ProgramCatalog, ProgramKind};
use lee_core::{
    account::{Account, AccountId, Actor},
    execution_state::BoundaryStep,
    program::{PdaSeed, ProgramHeader, PROGRAM_LOADER_ACCOUNT_ID},
};
use lez_chunk_core::{
    encode_cid, hex_decode_32, hex_encode, ENCODING_NONE, ENCODING_ZSTD, MAX_FILENAME, MAX_PIECE,
    MAX_PIECE_V1, VERSION_1, VERSION_2,
};
use mint_core::{
    config_pda, config_seed, copy_pda, copy_seed, definition_pda, definition_seed, master_pda,
    master_seed,
    nft_wire::{MetadataStandard, NftMetadata},
    v6::MintStateV6,
    CopyRecordV2, MintMessage, MintMessageV3, MintMessageV4, MintState, MintStateV3,
    MAX_DESCRIPTION_LEN, MAX_NOTE_LEN,
};
use nft_core::NftState;
use program_loader_core::LoaderActorState as _;
use room_core::{
    actor_marker_pda, actor_marker_seed,
    clock_wire::{clock_program_id, CLOCK_PROGRAM_ACCOUNT_ID},
    entry_pda, entry_seed, room_state_pda, room_state_seed, slot_marker_seed, username_marker_seed,
    validate_message, validate_username, EntryRecord, RoomMessage, RoomState,
};
use sequencer_service_rpc::{SequencerClient, SequencerClientBuilder};
use serde::{Deserialize, Serialize};
use wallet::{
    account::{AccountIdWithPrivacy, Label},
    config::{SequencerConnectionData, WalletConfigOverrides},
    program_facades::{native_token_transfer::NativeTokenTransfer, CreditDelivery},
    AccountIdentity, AccountMention, AsyncDelivery, DryRunReport, ExecutionFailureKind, FeeParams,
    FeeStateQuote, WalletCore, WalletSequencerClient as _,
};

use crate::guard::{GuardFn, GuardedClient, OnSendFn};
use crate::pinned::{self, PinnedSend};
use crate::wait;

pub type GuardedWallet = WalletCore<GuardedClient>;

/// The longest a sequencer may take to accept a connection (0.7.2): a dead address turns into an
/// error at once instead of a wait.
pub const RPC_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest one sequencer call may take, connection, TLS and answer included (0.7.2). A
/// sequencer that keeps the connection open without answering is an error after this long.
pub const RPC_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// The sequencer client every command uses, with [`RPC_CONNECT_TIMEOUT`] and
/// [`RPC_REQUEST_TIMEOUT`] set (0.7.2).
pub fn sequencer_client(url: &str) -> Result<SequencerClient> {
    sequencer_client_within(url, RPC_CONNECT_TIMEOUT, RPC_REQUEST_TIMEOUT)
}

fn sequencer_client_within(
    url: &str,
    connect: Duration,
    request: Duration,
) -> Result<SequencerClient> {
    SequencerClientBuilder::default()
        .connect_timeout(connect)
        .request_timeout(request)
        .build(url)
        .with_context(|| format!("building the sequencer client for {url}"))
}

pub const PUBLIC_LABEL: &str = "public";
pub const PRIVATE_LABEL: &str = "private";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalletAccounts {
    pub public: String,
    pub public_initial_key: String,
    pub private: String,
    pub created: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppRoomSummary {
    pub initialized: bool,
    pub total: u64,
    pub cap: u64,
    pub first_line: u64,
    pub full: bool,
    pub entered: bool,
    pub entry_number: Option<u64>,
    pub entry_message: String,
    pub entry_username: String,
    pub entry_block_time_ms: u64,
    pub entry_block_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppWalletStatus {
    pub public: String,
    pub public_initial_key: String,
    pub private: String,
    pub public_balance: String,
    pub private_balance: String,
    pub pending_private_native: String,
    pub holds_nft: bool,
    pub holding_checked: bool,
    pub room: Option<AppRoomSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShieldResult {
    pub tx: String,
    pub block: u64,
    pub amount: String,
    pub public_fee_paid: String,
    pub private_before: String,
    pub private_after: String,
    pub dry_run_reserve: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PrivateClaimParams {
    pub mint_program: AccountId,
    pub nft_program: AccountId,
    pub salt: Option<[u8; 32]>,
    pub staging: Option<AccountId>,
    pub mint_config: Option<AccountId>,
    pub buyer_pay: AccountId,
    pub buyer_hold: AccountId,
    pub fee_payer: AccountId,
    pub unpromoted: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimResult {
    pub tx: String,
    pub block: u64,
    pub price: String,
    pub treasury_delta: String,
    pub pay_net_debit: String,
    pub refund_pending: String,
    pub new_nft_pending: usize,
    pub holds_nft: bool,
    pub dry_run_fee: String,
    pub dry_run_reserve: String,
}

#[derive(Debug, Clone)]
pub struct OnchainProveParams {
    pub gate: AccountId,
    pub gate_image_id: [u8; 32],
    pub nft_program: AccountId,
    pub collection: AccountId,
    pub room_program: AccountId,
    pub zone_id: [u8; 32],
    pub submission_id: [u8; 32],
    pub holder: AccountId,
    pub payer: AccountId,
    pub actor: AccountId,
    pub ttl_ms: u64,
}

/// An app's off-chain proof (0.4.0): the fact is bound to the app's module name, its purpose and
/// its nonce, each exactly as given (docs/WALLET-INTEGRATION.md).
#[derive(Debug, Clone)]
pub struct OffchainProveParams {
    pub gate: AccountId,
    pub gate_image_id: [u8; 32],
    pub nft_program: AccountId,
    pub collection: AccountId,
    pub zone_id: [u8; 32],
    pub holder: AccountId,
    pub payer: AccountId,
    /// The asking app's module name, as Basecamp reported it to the wallet.
    pub caller_identity: String,
    /// The app's purpose text, untrimmed.
    pub purpose: String,
    /// The app's 32 random bytes.
    pub app_nonce: [u8; 32],
    pub ttl_ms: u64,
}

/// What a proof's context is built from.
#[derive(Debug, Clone)]
enum ProofUse {
    /// A consumer program's action on chain (the Logos Pioneers room).
    Onchain {
        room_program: AccountId,
        submission_id: [u8; 32],
        actor: AccountId,
    },
    /// An app's own check, off chain.
    Offchain {
        caller_identity: String,
        purpose: String,
        app_nonce: [u8; 32],
    },
}

/// One Gate::Prove: the pinned gate, the holding it reads, who pays, and what it is for.
#[derive(Debug, Clone)]
struct GateProve {
    gate: AccountId,
    gate_image_id: [u8; 32],
    nft_program: AccountId,
    collection: AccountId,
    zone_id: [u8; 32],
    holder: AccountId,
    payer: AccountId,
    ttl_ms: u64,
    used: ProofUse,
}

/// What a landed Gate::Prove gives, for either use.
#[derive(Debug, Clone)]
struct GateProved {
    tx: String,
    block: u64,
    slot: String,
    slot_pda: String,
    binding: String,
    /// The actor's nonce in the consumer (on-chain only; 0 off chain).
    nonce: u64,
    not_before: u64,
    expires_at: u64,
    pay_net_debit: String,
    refund_pending: String,
    dry_run_fee: String,
    dry_run_reserve: String,
}

/// The off-chain context: `H(ctx ‖ 2 ‖ zone ‖ gate ‖ H(caller identity) ‖ H(purpose ‖ nonce))`,
/// over the UTF-8 bytes of the caller identity and the purpose, exactly as given. gate-cli and
/// the helper both build it here; the JS verifier and `gate_verify` rebuild it from the app's own
/// values.
#[must_use]
pub fn offchain_context(
    zone_id: &[u8; 32],
    gate: &AccountId,
    caller_identity: &str,
    purpose: &str,
    app_nonce: &[u8; 32],
) -> [u8; 32] {
    gate_core::context_offchain::<Sha2>(
        zone_id,
        gate.value(),
        caller_identity.as_bytes(),
        purpose.as_bytes(),
        app_nonce,
    )
}

/// The binding a fact carries: `H(bind ‖ nft program ‖ collection ‖ context)`.
#[must_use]
pub fn proof_binding(
    nft_program: &AccountId,
    collection: &AccountId,
    context: &[u8; 32],
) -> [u8; 32] {
    gate_core::binding::<Sha2>(nft_program.value(), collection.value(), context)
}

/// Strict hex (any even length, no spaces, no `0x`) to bytes: the helper takes an app's purpose
/// as the hex of its UTF-8 bytes, so no argument rule can change it.
pub fn unhex_exact(text: &str) -> Result<Vec<u8>> {
    if !text.is_ascii() || text.len() % 2 != 0 {
        bail!("not hex: give an even number of hex characters");
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| anyhow!("not hex at {i}")))
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProveResult {
    pub tx: String,
    pub block: u64,
    pub slot: String,
    pub slot_pda: String,
    pub actor: String,
    pub nonce: u64,
    pub not_before: u64,
    pub expires_at: u64,
    pub pay_net_debit: String,
    pub refund_pending: String,
    pub dry_run_fee: String,
    pub dry_run_reserve: String,
    /// The fact's binding (hex), as written at the slot (0.4.0).
    #[serde(default)]
    pub binding: String,
}

/// An app's off-chain proof once it is in a block (0.4.0): no account, actor or balance of the
/// holder, only where the fact is and what it says.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OffchainProveResult {
    pub tx: String,
    pub block: u64,
    pub slot: String,
    pub slot_pda: String,
    pub binding: String,
    pub caller_identity: String,
    pub not_before: u64,
    pub expires_at: u64,
    pub pay_net_debit: String,
    pub refund_pending: String,
    pub dry_run_fee: String,
    pub dry_run_reserve: String,
}

/// A proof that was sent but not seen in a block within the wait: what the app needs to use it
/// once it lands. Attached to the `NotSeenYet` error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentProof {
    pub slot: String,
    pub slot_pda: String,
    pub not_before: u64,
    pub expires_at: u64,
    /// The binding the fact will carry (hex; 0.4.0).
    #[serde(default)]
    pub binding: String,
}

impl std::fmt::Display for SentProof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "proof for slot {} sent", self.slot)
    }
}

/// Written on stderr just before a proof is sent (0.4.0), then its [`SentProof`] as JSON: the
/// app can say "sent, waiting for a block" and read the pass from chain while this helper still
/// waits for the block and updates the wallet.
pub const SENDING_PROOF_MARK: &str = "SENDING_PROOF";

/// `SENDING_PROOF {json}` for `proof`.
pub fn sending_proof_line(proof: &SentProof) -> String {
    let json = serde_json::to_string(proof).unwrap_or_default();
    format!("{SENDING_PROOF_MARK} {json}")
}

/// The helper's extra output line for a [`SentProof`] in `err`: `SENT_PROOF {json}`.
pub fn sent_proof_line(err: &anyhow::Error) -> Option<String> {
    let json = serde_json::to_string(err.downcast_ref::<SentProof>()?).ok()?;
    Some(format!("SENT_PROOF {json}"))
}

#[derive(Debug, Clone)]
pub struct RoomEnterParams {
    pub room_program: AccountId,
    pub gate: AccountId,
    pub actor: AccountId,
    pub payer: AccountId,
    pub slot: [u8; 32],
    pub message: String,
    pub username: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnterResult {
    pub tx: String,
    pub block: u64,
    pub number: u64,
    pub actor: String,
    pub slot: String,
    pub block_time_ms: u64,
    pub block_id: u64,
    pub message: String,
    pub username: String,
    pub fee_paid: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TxCheckResult {
    pub hash: String,
    pub found: bool,
    pub block_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProverStatus {
    pub dev_mode: bool,
    /// An r0vm that exits 0 and says it is r0vm [`REQUIRED_R0VM_VERSION`] (or dev mode).
    pub has_prover: bool,
    pub prover_path: Option<String>,
    pub r0vm_version: Option<String>,
    /// Why there is no usable prover, in plain words (helper 0.4.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// The r0vm the proofs need.
pub const REQUIRED_R0VM_VERSION: &str = "3.1.0";

/// `r0vm 3.1.0`, `risc0-r0vm 3.1.0` or a bare `3.1.0`: the first line of `r0vm --version`.
pub fn is_r0vm_version_line(text: &str) -> bool {
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    match line.split_whitespace().collect::<Vec<_>>().as_slice() {
        [v] => *v == REQUIRED_R0VM_VERSION,
        [name, v] => (*name == "r0vm" || name.ends_with("-r0vm")) && *v == REQUIRED_R0VM_VERSION,
        _ => false,
    }
}

pub fn wallet_paths(home_dir: &Path) -> (PathBuf, PathBuf) {
    (
        home_dir.join("wallet_config.json"),
        home_dir.join("storage.json"),
    )
}

/// The lock file in a wallet folder: one helper run at a time per wallet, across processes.
pub const WALLET_LOCK_FILE: &str = ".pioneers-helper.lock";
/// How long a run waits for an earlier one (for example one left running when the app closed).
pub const WALLET_LOCK_WAIT: Duration = Duration::from_secs(20);
/// The exit code when another run still holds the wallet folder ([`WalletBusy`]).
pub const EXIT_WALLET_BUSY: i32 = 4;

/// Another helper run still has this wallet folder (0.7.1). The helper prints it on stderr and
/// exits with [`EXIT_WALLET_BUSY`]; the app shows "the last step is still finishing".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalletBusy;

impl std::fmt::Display for WalletBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "WALLET_BUSY: another pioneers run still has this wallet (the last step is still finishing). Try again shortly.",
        )
    }
}

impl std::error::Error for WalletBusy {}

/// Takes the wallet folder's lock for the rest of this process (0.7.1): an exclusive OS lock,
/// so a helper left running from before the app closed and a new one never both send from, or
/// save, the same wallet. Everything the run reads (the wallet, an upload's progress file) is
/// read after this. Waits up to `wait`; a second call in the same process is a no-op.
pub fn lock_wallet_dir(home_dir: &Path, wait: Duration) -> Result<()> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static HELD: OnceLock<Mutex<HashMap<PathBuf, std::fs::File>>> = OnceLock::new();
    let key = home_dir
        .canonicalize()
        .unwrap_or_else(|_| home_dir.to_path_buf());
    let mut held = HELD
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if held.contains_key(&key) {
        return Ok(());
    }
    let path = key.join(WALLET_LOCK_FILE);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    let started = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) => {
                if started.elapsed() >= wait {
                    return Err(anyhow::Error::new(WalletBusy));
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("locking {}", path.display()));
            }
        }
    }
    held.insert(key, file);
    Ok(())
}

pub fn open_guarded_wallet(
    sequencer: &str,
    home_dir: &Path,
    password: &str,
    create_if_missing: bool,
) -> Result<(GuardedWallet, GuardedClient, bool)> {
    std::fs::create_dir_all(home_dir)
        .with_context(|| format!("creating wallet dir {}", home_dir.display()))?;
    lock_wallet_dir(home_dir, WALLET_LOCK_WAIT)?;
    let (config_path, storage_path) = wallet_paths(home_dir);
    let url: url::Url = sequencer
        .parse()
        .with_context(|| format!("invalid sequencer URL '{sequencer}'"))?;
    let overrides = WalletConfigOverrides {
        sequencer: Some(SequencerConnectionData {
            sequencer_addr: url.clone(),
            basic_auth: None,
        }),
        seq_tx_poll_max_blocks: Some(60),
        ..Default::default()
    };
    let rpc_client = sequencer_client(url.as_str())?;
    let guarded = GuardedClient::new(rpc_client);
    if storage_path.exists() {
        let w = WalletCore::new_update_chain_with_client(
            config_path,
            storage_path,
            Some(overrides),
            password,
            guarded.clone(),
        )?;
        Ok((w, guarded, false))
    } else if create_if_missing {
        let (w, _mnemonic) = WalletCore::new_init_storage_with_client(
            config_path,
            storage_path,
            Some(overrides),
            password,
            guarded.clone(),
        )?;
        Ok((w, guarded, true))
    } else {
        bail!(
            "wallet storage does not exist at {}",
            storage_path.display()
        );
    }
}

/// Ensures the wallet exists in `home_dir` with one labeled public account (`public`) and one
/// labeled private account (`private`). Never returns keys, passwords, or recovery words.
pub async fn ensure_app_wallet(
    sequencer: &str,
    home_dir: &Path,
    password: &str,
) -> Result<WalletAccounts> {
    let (mut wallet, _client, created) = open_guarded_wallet(sequencer, home_dir, password, true)?;
    if created {
        // Nothing is saved yet, so a wallet that can't learn the tip is not made at all (0.9.1).
        // Saved without it, the wallet starts at block 0 and reads the whole chain once online.
        wallet
            .start_at_chain_tip()
            .await
            .map_err(status_unreachable)?;
    }
    add_app_accounts(&mut wallet, created)
}

/// Adds the labeled accounts the wallet lacks and saves it if that, or `created`, changed it.
fn add_app_accounts(wallet: &mut GuardedWallet, created: bool) -> Result<WalletAccounts> {
    let mut dirty = created;
    let pub_label = Label::new(PUBLIC_LABEL);
    let public_id = match wallet.storage().resolve_label(&pub_label) {
        Some(AccountIdWithPrivacy::Public(id)) => id,
        _ => {
            let (id, _) = wallet.create_new_account_public(None);
            wallet
                .storage_mut()
                .add_label(pub_label, AccountIdWithPrivacy::Public(id))?;
            dirty = true;
            id
        }
    };

    let priv_label = Label::new(PRIVATE_LABEL);
    let private_id = match wallet.storage().resolve_label(&priv_label) {
        Some(AccountIdWithPrivacy::Private(id)) => id,
        _ => {
            let (id, _) = wallet.create_new_account_private(None);
            wallet
                .storage_mut()
                .add_label(priv_label, AccountIdWithPrivacy::Private(id))?;
            dirty = true;
            id
        }
    };

    if dirty {
        wallet.store_persistent_data()?;
    }

    let public_initial_key = wallet
        .get_account_initial_key(public_id)
        .map(|k| k.to_string())
        .unwrap_or_default();

    Ok(WalletAccounts {
        public: public_id.to_string(),
        public_initial_key,
        private: private_id.to_string(),
        created,
    })
}

pub fn resolve_app_accounts(wallet: &GuardedWallet) -> Result<(AccountId, AccountId)> {
    let pub_id = match wallet.storage().resolve_label(&Label::new(PUBLIC_LABEL)) {
        Some(AccountIdWithPrivacy::Public(id)) => id,
        _ => bail!("wallet is missing its 'public' account"),
    };
    let priv_id = match wallet.storage().resolve_label(&Label::new(PRIVATE_LABEL)) {
        Some(AccountIdWithPrivacy::Private(id)) => id,
        _ => bail!("wallet is missing its 'private' account"),
    };
    Ok((pub_id, priv_id))
}

pub async fn read_balance(wallet: &mut GuardedWallet, account: AccountId) -> Result<u128> {
    if wallet.resolve_private_account(account).is_some() {
        let acc = wallet.get_account_private(account).unwrap_or_default();
        return Ok(acc.data.native_balance().unwrap_or(0));
    }
    let view = wallet
        .get_account_view(Actor::native_balance(account))
        .await
        .with_context(|| format!("get_account_view({account})"))?;
    Ok(view.and_then(|a| a.data.native_balance().ok()).unwrap_or(0))
}

pub async fn public_actor_state(
    wallet: &GuardedWallet,
    account: AccountId,
    program: AccountId,
) -> Result<Vec<u8>> {
    let view = wallet
        .get_account_view(Actor::new(account, program))
        .await
        .with_context(|| format!("get_account_view({account}, {program})"))?;
    Ok(view.map_or_else(Vec::new, |a| a.data.actor_state(program).to_vec()))
}

/// What a failed read says: the caller then keeps the last status it could read.
const STATUS_UNREACHABLE: &str = "Could not reach the network to check your account.";

fn status_unreachable(cause: anyhow::Error) -> anyhow::Error {
    eprintln!("{cause:#}");
    // The last cause says what to fix ("Connection refused", "invalid peer certificate"; 0.3.4).
    anyhow!("{STATUS_UNREACHABLE} ({})", cause.root_cause())
}

/// The app wallet's balances, holding and room entry. A read that fails is an error, never a
/// zero or "not entered": the app keeps this answer, and would offer a second paid proof.
pub async fn read_app_status(
    wallet: &mut GuardedWallet,
    nft_program: Option<AccountId>,
    collection: Option<AccountId>,
    room_program: Option<AccountId>,
) -> Result<AppWalletStatus> {
    let (pub_id, priv_id) = resolve_app_accounts(wallet)?;
    let _ = wallet.sync_to_latest_block().await;
    let _ = wallet.store_persistent_data();

    let public_balance = read_balance(wallet, pub_id)
        .await
        .map_err(status_unreachable)?;
    let private_balance = read_balance(wallet, priv_id).await?;

    let pending_private_native: u128 = wallet
        .owned_pending_messages()
        .await
        .map_err(status_unreachable)?
        .iter()
        .filter(|m| m.recipient.account_id() == priv_id)
        .filter_map(|m| m.native_credit())
        .sum();

    let (holds_nft, holding_checked) = match (nft_program, collection) {
        (Some(nft), Some(col)) => {
            let state_bytes = wallet
                .get_account_private(priv_id)
                .map(|a| a.data.actor_state(nft).to_vec())
                .unwrap_or_default();
            let member = match (!state_bytes.is_empty())
                .then(|| borsh::from_slice::<NftState>(&state_bytes).ok())
                .flatten()
            {
                Some(NftState::Copy(c)) => c.definition_id == col && c.owned,
                Some(NftState::Master(m)) => {
                    gate_core::MASTER_COUNTS && m.definition_id == col && m.print_balance >= 1
                }
                _ => false,
            };
            (member, true)
        }
        _ => (false, false),
    };

    let room = match room_program {
        Some(rp) => {
            let wallet = &*wallet;
            let read = async |pda| public_actor_state(wallet, pda, rp).await;
            let room = read_room_summary(read, rp, pub_id).await;
            Some(room.map_err(status_unreachable)?)
        }
        None => None,
    };

    let public_initial_key = wallet
        .get_account_initial_key(pub_id)
        .map(|k| k.to_string())
        .unwrap_or_default();

    Ok(AppWalletStatus {
        public: pub_id.to_string(),
        public_initial_key,
        private: priv_id.to_string(),
        public_balance: public_balance.to_string(),
        private_balance: private_balance.to_string(),
        pending_private_native: pending_private_native.to_string(),
        holds_nft,
        holding_checked,
        room,
    })
}

/// How many times the block of a landed transaction is read, and the wait between reads.
const BLOCK_READ_TRIES: u32 = 5;
const BLOCK_READ_DELAY: Duration = Duration::from_secs(3);

/// The block a landed transaction is in. Its inclusion is known by now, so a read that keeps
/// failing ends as NOT_SEEN_YET with the hash (the app checks that hash later and never sends
/// again), not a plain error that a retry would act on by sending a second time (0.7.1).
async fn read_landed_block<T, E, F, Fut>(
    mut read: F,
    hash: HashType,
    block_id: u64,
    tries: u32,
    delay: Duration,
) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = std::result::Result<Option<T>, E>>,
    E: std::fmt::Display,
{
    let mut last = String::new();
    for attempt in 0..tries.max(1) {
        match read().await {
            Ok(Some(block)) => return Ok(block),
            Ok(None) => last = format!("block {block_id} missing"),
            Err(e) => last = e.to_string(),
        }
        if attempt + 1 < tries {
            tokio::time::sleep(delay).await;
        }
    }
    Err(anyhow::Error::new(wait::NotSeenYet {
        hash,
        last_rpc_error: Some(last),
    }))
}

/// The room and `actor`'s entry in it, from its accounts' states as `read` gives them (empty:
/// no such account).
async fn read_room_summary(
    read: impl AsyncFn(AccountId) -> Result<Vec<u8>>,
    room_program: AccountId,
    actor: AccountId,
) -> Result<AppRoomSummary> {
    let mut room = AppRoomSummary {
        initialized: false,
        total: 0,
        cap: room_core::DEFAULT_ROOM_CAP,
        first_line: room_core::DEFAULT_FIRST_LINE,
        full: false,
        entered: false,
        entry_number: None,
        entry_message: String::new(),
        entry_username: String::new(),
        entry_block_time_ms: 0,
        entry_block_id: 0,
    };
    let Some(state) = RoomState::decode(&read(room_state_pda(&room_program)).await?) else {
        return Ok(room);
    };
    room.initialized = true;
    room.total = state.total;
    room.cap = state.cap;
    room.first_line = state.first_line;
    room.full = state.total >= state.cap;
    room.entered = !read(actor_marker_pda(&room_program, &actor))
        .await?
        .is_empty();
    if !room.entered {
        return Ok(room);
    }
    // Another entry's failed read matters only if this account's entry isn't found.
    let mut failed = None;
    for n in 1..=state.total {
        let raw = match read(entry_pda(&room_program, n)).await {
            Ok(raw) => raw,
            Err(e) => {
                failed = Some(e);
                continue;
            }
        };
        if let Some(entry) = EntryRecord::decode(&raw).filter(|e| e.actor == actor) {
            room.entry_number = Some(entry.number);
            room.entry_message = entry.message;
            room.entry_username = entry.username;
            room.entry_block_time_ms = entry.block_time_ms;
            room.entry_block_id = entry.block_id;
            return Ok(room);
        }
    }
    failed.map_or(Ok(room), Err)
}

pub async fn finish_guarded(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    hash: HashType,
) -> Result<u64> {
    let (block_id, reverted) = finish_guarded_status(wallet, client, hash).await?;
    if reverted {
        bail!("{hash} included in block {block_id} but REVERTED");
    }
    Ok(block_id)
}

/// As [`finish_guarded`], but a reverted transaction is reported, not refused: `(block, reverted)`.
pub async fn finish_guarded_status(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    hash: HashType,
) -> Result<(u64, bool)> {
    let (block_id, reverted) = wait_landed(wallet, client, hash).await?;
    if reverted {
        return Ok((block_id, true));
    }
    if let Err(e) = wallet.sync_to_latest_block().await {
        eprintln!("warning: sync_to_latest_block after tx {hash} failed: {e}");
    }
    let _ = wallet.store_persistent_data();
    Ok((block_id, false))
}

/// The block `hash` landed in, and whether it was reverted there. The wallet does not catch up
/// with the chain (0.5.1): a public send changes no private note, and a wallet that is a day
/// behind would read blocks for many minutes before it could say the send landed.
pub async fn wait_landed(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    hash: HashType,
) -> Result<(u64, bool)> {
    let budget = wait::wait_budget_from_env()?;
    let interval = Duration::from_millis(wait::DEFAULT_POLL_INTERVAL_MS);
    let inner = client.inner.clone();
    let (tx, block_id) = wait::wait_for_inclusion(
        hash,
        wallet.poll_transaction(hash),
        move |h| {
            let rpc = inner.clone();
            async move { rpc.get_transaction(h).await }
        },
        budget,
        interval,
    )
    .await?;
    let block = read_landed_block(
        || wallet.get_block(block_id),
        hash,
        block_id,
        BLOCK_READ_TRIES,
        BLOCK_READ_DELAY,
    )
    .await?;
    let reverted = block
        .body
        .transactions
        .iter()
        .position(|t| t.hash() == hash)
        .is_some_and(|i| block.body.is_reverted(i));
    if let LeeTransaction::PrivacyPreserving(ptx) = &tx {
        let key_chain = wallet.storage_mut().key_chain_mut();
        let mut index = key_chain.build_latest_nullifier_index();
        key_chain.follow_transaction(&ptx.message, reverted, false, &mut index);
        wallet.store_persistent_data()?;
    }
    Ok((block_id, reverted))
}

pub async fn shield_funds(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    from_public: AccountId,
    to_private: AccountId,
    amount: u128,
) -> Result<ShieldResult> {
    if amount == 0 {
        bail!("shield amount must be greater than zero");
    }
    wallet.sync_to_latest_block().await?;
    let sender = AccountIdentity::Public(from_public);
    let recipient = wallet
        .resolve_private_account(to_private)
        .ok_or_else(|| anyhow!("{to_private} is not a private account of this wallet"))?;

    let pub_before = read_balance(wallet, from_public).await?;
    let priv_before = read_balance(wallet, to_private).await?;

    // Dry run to measure shield fee reserve and fail fast if insufficient funds.
    wallet.set_dry_run(true);
    let sim = NativeTokenTransfer(wallet)
        .transfer(
            sender.clone(),
            recipient.clone(),
            amount,
            CreditDelivery::Automatic,
        )
        .await;
    wallet.set_dry_run(false);
    let dry_run_reserve = match sim {
        Err(ExecutionFailureKind::DryRun(report)) => match *report {
            DryRunReport::Public { fee, .. } => Some(fee.max_fee.to_string()),
            DryRunReport::Private {
                fee,
                headroom_reserve,
                ..
            } => Some(headroom_reserve.max(fee.reserve).to_string()),
        },
        Err(e) => bail!("shield dry-run failed: {e}"),
        Ok(_) => bail!("shield dry-run unexpectedly sent a transaction"),
    };

    let (hash, _) = NativeTokenTransfer(wallet)
        .transfer(sender, recipient, amount, CreditDelivery::Automatic)
        .await
        .map_err(|e| anyhow!("shield transfer failed: {e}"))?;
    let block = finish_guarded(wallet, client, hash).await?;

    let pub_after = read_balance(wallet, from_public).await?;
    let priv_after = read_balance(wallet, to_private).await?;
    let total_pub_delta = pub_before.saturating_sub(pub_after);
    let public_fee_paid = total_pub_delta.saturating_sub(amount);

    Ok(ShieldResult {
        tx: hash.to_string(),
        block,
        amount: amount.to_string(),
        public_fee_paid: public_fee_paid.to_string(),
        private_before: priv_before.to_string(),
        private_after: priv_after.to_string(),
        dry_run_reserve,
    })
}

async fn build_catalog(wallet: &GuardedWallet, programs: &[AccountId]) -> Result<ProgramCatalog> {
    use wallet::program_facades::program_loader::ProgramLoader;
    let mut catalog = ProgramCatalog::default();
    for &program in programs {
        if catalog.programs.contains_key(&program) {
            continue;
        }
        let deployed = ProgramLoader(wallet)
            .program(program)
            .await?
            .ok_or_else(|| anyhow!("{program} is not a deployed program"))?;
        catalog.programs.insert(
            program,
            Dependency {
                program: deployed,
                kind: ProgramKind::Disclosed,
            },
        );
    }
    Ok(catalog)
}

fn clone_async_delivery(d: &AsyncDelivery) -> AsyncDelivery {
    AsyncDelivery {
        recoveries: d.recoveries.clone(),
        seals: d.seals.clone(),
        clear_messages: d.clear_messages.clone(),
        promotions: wallet::Promotions {
            public: d.promotions.public.clone(),
            private: d.promotions.private.clone(),
            listed_only: d.promotions.listed_only,
        },
    }
}

/// Translates known NFT / mint claim refusals into plain-English user copy.
pub fn parse_closed_claim_reason(text: &str) -> Option<String> {
    if text.contains("insufficient print balance") || text.contains("sold out") {
        return Some("All 11,111 Logos Pioneers are claimed.".to_owned());
    }
    if text.contains("recipient already holds an NFT") {
        return Some("You already hold a Logos Pioneers NFT in your private account.".to_owned());
    }
    None
}

pub async fn claim_private_nft(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: PrivateClaimParams,
) -> Result<ClaimResult> {
    wallet.sync_to_latest_block().await?;
    let pay_identity = wallet
        .resolve_private_account(params.buyer_pay)
        .ok_or_else(|| {
            anyhow!(
                "{} is not a private account of this wallet",
                params.buyer_pay
            )
        })?;
    let hold_identity = wallet
        .resolve_private_account(params.buyer_hold)
        .ok_or_else(|| {
            anyhow!(
                "{} is not a private account of this wallet",
                params.buyer_hold
            )
        })?;
    let _ = wallet
        .resolve_private_account(params.fee_payer)
        .ok_or_else(|| {
            anyhow!(
                "{} is not a private account of this wallet",
                params.fee_payer
            )
        })?;

    let (salt, staging, cfg) = match (params.salt, params.staging, params.mint_config) {
        (Some(s), Some(st), _) => (s, st, config_pda(&params.mint_program, &s, &st)),
        (_, _, Some(cfg_id)) => {
            let raw = public_actor_state(wallet, cfg_id, params.mint_program).await?;
            let st =
                MintState::decode(&raw).ok_or_else(|| anyhow!("mint config {cfg_id} is empty"))?;
            (st.salt, st.staging, cfg_id)
        }
        _ => bail!("claim requires either (salt + staging) or mint_config"),
    };

    let cfg_raw = public_actor_state(wallet, cfg, params.mint_program).await?;
    let state = MintState::decode(&cfg_raw).ok_or_else(|| anyhow!("mint config {cfg} is empty"))?;

    let opening_hold = random32()?;
    let hold_alias = params.buyer_hold.blinded(&opening_hold);
    let opening_pay = (state.price > 0).then(random32).transpose()?;
    let payer_alias = opening_pay.map_or(hold_alias, |o| params.buyer_pay.blinded(&o));

    let mut hold_mention = if params.unpromoted {
        hold_identity
            .select_program_actor_state(params.nft_program)
            .without_authorization()
    } else {
        hold_identity.select_program_actor_state(params.nft_program)
    };
    hold_mention.address_openings.insert(opening_hold);

    let mut accounts = vec![
        AccountIdentity::PublicPda {
            program: params.mint_program,
            seed: config_seed(&salt, &staging),
        }
        .select_program_actor_state(params.mint_program)
        .without_authorization(),
        AccountIdentity::PublicNoSign(state.definition)
            .select_program_actor_state(params.nft_program)
            .without_authorization(),
        AccountIdentity::PublicPda {
            program: params.mint_program,
            seed: master_seed(&salt, &staging),
        }
        .select_program_actor_state(params.nft_program)
        .without_authorization(),
    ];
    if let Some(opening_pay) = opening_pay {
        let mut pay_mention = pay_identity.balance();
        pay_mention.address_openings.insert(opening_pay);
        accounts.push(
            AccountIdentity::PublicNoSign(state.treasury)
                .balance()
                .without_authorization(),
        );
        accounts.push(pay_mention);
    }

    let async_delivery = if params.unpromoted {
        let (_, delivery) = wallet
            .async_destination(hold_mention)
            .map_err(|e| anyhow!("async_destination: {e}"))?;
        delivery
    } else {
        accounts.push(hold_mention);
        AsyncDelivery::default()
    };

    let bytes = borsh::to_vec(&MintMessage::Claim {
        payer: payer_alias,
        to: hold_alias,
    })?;
    let prog_catalog = build_catalog(wallet, &[params.mint_program, params.nft_program]).await?;

    wallet.set_dry_run(true);
    let sim = wallet
        .send_tx_with_pre_check(
            accounts.clone(),
            0,
            bytes.clone(),
            &prog_catalog,
            None,
            clone_async_delivery(&async_delivery),
            Some(params.fee_payer),
            |_| Ok(()),
        )
        .await;
    wallet.set_dry_run(false);

    let (dry_run_fee, dry_run_reserve) = match sim {
        Err(ExecutionFailureKind::DryRun(report)) => {
            let text = report.to_string();
            if text.contains("action REVERTS:") {
                if let Some(plain) = parse_closed_claim_reason(&text) {
                    bail!("{plain}");
                }
                bail!("claim refused in simulation: {text}");
            }
            match *report {
                DryRunReport::Private {
                    fee,
                    headroom_reserve,
                    ..
                } => (fee.reserve, headroom_reserve.max(fee.reserve)),
                DryRunReport::Public { fee, .. } => (fee.max_fee, fee.max_fee),
            }
        }
        Err(e) => {
            let text = e.to_string();
            if let Some(plain) = parse_closed_claim_reason(&text) {
                bail!("{plain}");
            }
            bail!("claim simulation failed: {text}");
        }
        Ok(_) => bail!("dry run unexpectedly sent tx"),
    };

    if params.dry_run {
        return Ok(ClaimResult {
            tx: String::new(),
            block: 0,
            price: state.price.to_string(),
            treasury_delta: "0".to_owned(),
            pay_net_debit: "0".to_owned(),
            refund_pending: "0".to_owned(),
            new_nft_pending: 0,
            holds_nft: false,
            dry_run_fee: dry_run_fee.to_string(),
            dry_run_reserve: dry_run_reserve.to_string(),
        });
    }

    let treasury_before = read_balance(wallet, state.treasury).await?;
    let pay_before = read_balance(wallet, params.fee_payer).await?;
    let pending_before: BTreeSet<u64> = wallet
        .owned_pending_messages()
        .await?
        .into_iter()
        .map(|m| m.position)
        .collect();

    let (hash, _) = wallet
        .send_tx_with_pre_check(
            accounts,
            0,
            bytes,
            &prog_catalog,
            None,
            async_delivery,
            Some(params.fee_payer),
            |_| Ok(()),
        )
        .await
        .map_err(|e| anyhow!("{e}"))?;
    let block = finish_guarded(wallet, client, hash).await?;

    let treasury_after = read_balance(wallet, state.treasury).await?;
    let pay_after = read_balance(wallet, params.fee_payer).await?;
    let pending_after = wallet.owned_pending_messages().await?;
    let new_pending: Vec<_> = pending_after
        .iter()
        .filter(|m| !pending_before.contains(&m.position))
        .collect();
    let refund_credit: u128 = new_pending
        .iter()
        .filter(|m| m.recipient.account_id() == params.fee_payer)
        .filter_map(|m| m.native_credit())
        .sum();
    let new_nft_pending = new_pending
        .iter()
        .filter(|m| m.body.to.program_account_id == params.nft_program)
        .count();
    let hold_state = wallet
        .get_account_private(params.buyer_hold)
        .map(|a| a.data.actor_state(params.nft_program).to_vec())
        .unwrap_or_default();
    let holds_nft = matches!(
        (!hold_state.is_empty())
            .then(|| borsh::from_slice::<NftState>(&hold_state).ok())
            .flatten(),
        Some(NftState::Copy(c)) if c.definition_id == state.definition && c.owned
    );

    Ok(ClaimResult {
        tx: hash.to_string(),
        block,
        price: state.price.to_string(),
        treasury_delta: treasury_after.saturating_sub(treasury_before).to_string(),
        pay_net_debit: pay_before.saturating_sub(pay_after).to_string(),
        refund_pending: refund_credit.to_string(),
        new_nft_pending,
        holds_nft,
        dry_run_fee: dry_run_fee.to_string(),
        dry_run_reserve: dry_run_reserve.to_string(),
    })
}

fn step_from_boundary(s: &BoundaryStep) -> Step {
    let actor = |a: &Actor| (*a.account_id.value(), *a.program_account_id.value());
    match s {
        BoundaryStep::PrivateToPublic(d) => Step::PrivateToPublic {
            to: actor(&d.envelope.to),
            message: d.envelope.message.clone(),
        },
        BoundaryStep::PublicToPrivate(d) => Step::PublicToPrivate {
            to: actor(&d.envelope.to),
            message: d.envelope.message.clone(),
        },
        BoundaryStep::EndPrivateSubtree => Step::EndPrivateSubtree,
        BoundaryStep::EndPublicSubtree => Step::EndPublicSubtree,
    }
}

fn states_of(account: &Account) -> States {
    account
        .data
        .actor_states
        .iter()
        .map(|(p, s)| (*p.value(), s.to_vec()))
        .collect::<BTreeMap<_, _>>()
}

fn words(bytes: &[u8; 32]) -> [u32; 8] {
    let mut out = [0u32; 8];
    for (i, chunk) in bytes.chunks_exact(4).enumerate() {
        out[i] = u32::from_le_bytes(chunk.try_into().unwrap());
    }
    out
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

async fn read_header(
    wallet: &GuardedWallet,
    program: AccountId,
) -> Result<([u32; 8], bool, AccountId)> {
    let account = wallet
        .get_account_view(Actor::new(program, PROGRAM_LOADER_ACCOUNT_ID))
        .await?
        .ok_or_else(|| anyhow!("{program} has no header"))?;
    let header =
        ProgramHeader::from_loader_actor_state(account.data.actor_state(PROGRAM_LOADER_ACCOUNT_ID))
            .ok_or_else(|| anyhow!("{program} is not a program header"))?;
    Ok((
        header.image_id,
        header.immutable,
        header.program_first_segment,
    ))
}

async fn latest_timestamp(wallet: &GuardedWallet) -> Result<u64> {
    let id = wallet.get_last_block_id().await?;
    let block = wallet
        .get_block(id)
        .await?
        .ok_or_else(|| anyhow!("last block {id} missing"))?;
    Ok(block.header.timestamp)
}

async fn consumer_nonce(
    wallet: &GuardedWallet,
    actor: AccountId,
    consumer: AccountId,
) -> Result<u64> {
    let state = public_actor_state(wallet, actor, consumer).await?;
    if state.is_empty() {
        return Ok(0);
    }
    let s: ConsumerState = borsh::from_slice(&state).context("unreadable room actor state")?;
    Ok(s.nonce)
}

pub async fn prove_onchain_room(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: OnchainProveParams,
) -> Result<ProveResult> {
    let actor = params.actor;
    let p = prove_gate(
        wallet,
        client,
        GateProve {
            gate: params.gate,
            gate_image_id: params.gate_image_id,
            nft_program: params.nft_program,
            collection: params.collection,
            zone_id: params.zone_id,
            holder: params.holder,
            payer: params.payer,
            ttl_ms: params.ttl_ms,
            used: ProofUse::Onchain {
                room_program: params.room_program,
                submission_id: params.submission_id,
                actor,
            },
        },
    )
    .await?;
    Ok(ProveResult {
        tx: p.tx,
        block: p.block,
        slot: p.slot,
        slot_pda: p.slot_pda,
        actor: actor.to_string(),
        nonce: p.nonce,
        not_before: p.not_before,
        expires_at: p.expires_at,
        pay_net_debit: p.pay_net_debit,
        refund_pending: p.refund_pending,
        dry_run_fee: p.dry_run_fee,
        dry_run_reserve: p.dry_run_reserve,
        binding: p.binding,
    })
}

/// An app's off-chain proof (0.4.0): the same private Gate::Prove as the room's, with the
/// context built from the app's module name, purpose and nonce instead of a room action.
pub async fn prove_offchain(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: OffchainProveParams,
) -> Result<OffchainProveResult> {
    if params.caller_identity.is_empty() {
        bail!("give the asking app's module name (--caller-identity)");
    }
    let caller_identity = params.caller_identity.clone();
    let p = prove_gate(
        wallet,
        client,
        GateProve {
            gate: params.gate,
            gate_image_id: params.gate_image_id,
            nft_program: params.nft_program,
            collection: params.collection,
            zone_id: params.zone_id,
            holder: params.holder,
            payer: params.payer,
            ttl_ms: params.ttl_ms,
            used: ProofUse::Offchain {
                caller_identity: params.caller_identity,
                purpose: params.purpose,
                app_nonce: params.app_nonce,
            },
        },
    )
    .await?;
    Ok(OffchainProveResult {
        tx: p.tx,
        block: p.block,
        slot: p.slot,
        slot_pda: p.slot_pda,
        binding: p.binding,
        caller_identity,
        not_before: p.not_before,
        expires_at: p.expires_at,
        pay_net_debit: p.pay_net_debit,
        refund_pending: p.refund_pending,
        dry_run_fee: p.dry_run_fee,
        dry_run_reserve: p.dry_run_reserve,
    })
}

/// One private Gate::Prove from the holder's private NFT state, for either use.
async fn prove_gate(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: GateProve,
) -> Result<GateProved> {
    let holder_identity = wallet
        .resolve_private_account(params.holder)
        .ok_or_else(|| anyhow!("{} is not a private account of this wallet", params.holder))?;
    let _ = wallet
        .resolve_private_account(params.payer)
        .ok_or_else(|| anyhow!("{} is not a private account of this wallet", params.payer))?;

    // Check pinned gate header & immutability.
    let (image, immutable, _) = read_header(wallet, params.gate)
        .await
        .context("RPC_UNREACHABLE: reading the gate header")?;
    gate_wallet_rules::gate_is_pinned(
        &image,
        immutable,
        &words(&params.gate_image_id),
        params.nft_program.value(),
        params.nft_program.value(),
    )
    .map_err(|e| anyhow!("GATE_NOT_PINNED: {e}"))?;

    wallet.sync_to_latest_block().await?;
    let holder_account = wallet
        .get_account_private(params.holder)
        .unwrap_or_default();

    let nft_state = holder_account.data.actor_state(params.nft_program);
    let member = match (!nft_state.is_empty())
        .then(|| borsh::from_slice::<NftState>(nft_state.as_ref()).ok())
        .flatten()
    {
        Some(NftState::Copy(c)) => c.definition_id == params.collection && c.owned,
        Some(NftState::Master(m)) => {
            gate_core::MASTER_COUNTS && m.definition_id == params.collection && m.print_balance >= 1
        }
        _ => false,
    };
    if !member {
        bail!(
            "{}: your private account does not hold a Logos Pioneers NFT yet",
            WalletError::NotAMember.code()
        );
    }

    let wall_now = now_ms();
    let last_block_ms = latest_timestamp(wallet).await.ok();
    let plan = gate_wallet_rules::plan_for_submission(wall_now, last_block_ms, params.ttl_ms)
        .ok_or_else(|| anyhow!("ttl_ms is above the largest TTL class"))?;
    let not_before = plan.not_before;
    let ttl_class = plan.ttl_class;
    let expires_at =
        not_before.saturating_add(*gate_core::TTL_MS.get(usize::from(ttl_class)).unwrap_or(&0));

    let (secret, slot_secret) =
        match GateState::decode(holder_account.data.actor_state(params.gate).as_ref()) {
            Err(gate_core::DecodeError::Empty) => {
                let s = random32()?;
                (s, Some(s))
            }
            Ok(GateState::Holder {
                secret,
                pending: None,
            }) => (secret, None),
            other => bail!("holder gate state is {other:?}; refusing"),
        };
    let slot = gate_core::slot::<Sha2>(&secret);
    let pda = AccountId::new(gate_core::slot_pda::<Sha2>(params.gate.value(), &slot));

    let (context, nonce) = match &params.used {
        ProofUse::Onchain {
            room_program,
            submission_id,
            actor,
        } => {
            let nonce = consumer_nonce(wallet, *actor, *room_program).await?;
            let context = gate_core::context_onchain::<Sha2>(
                &params.zone_id,
                params.gate.value(),
                room_program.value(),
                submission_id,
                actor.value(),
                nonce,
            );
            (context, nonce)
        }
        ProofUse::Offchain {
            caller_identity,
            purpose,
            app_nonce,
        } => (
            offchain_context(
                &params.zone_id,
                &params.gate,
                caller_identity,
                purpose,
                app_nonce,
            ),
            0,
        ),
    };
    let binding = proof_binding(&params.nft_program, &params.collection, &context);

    let message = GateMessage::Prove {
        collection: params.collection,
        context,
        not_before,
        ttl_class,
        slot_secret,
    };
    let bytes = borsh::to_vec(&message)?;

    let build_accounts = || {
        vec![
            holder_identity
                .clone()
                .select_program_actor_state(params.gate),
            holder_identity
                .clone()
                .select_program_actor_state(params.nft_program)
                .without_authorization(),
            AccountIdentity::PublicPda {
                program: params.gate,
                seed: PdaSeed::new(slot),
            }
            .select_program_actor_state(params.gate)
            .without_authorization(),
        ]
    };

    let catalog = build_catalog(wallet, &[params.gate, params.nft_program]).await?;

    wallet.set_dry_run(true);
    let sim = wallet
        .send_tx_with_pre_check(
            build_accounts(),
            0,
            bytes.clone(),
            &catalog,
            None,
            AsyncDelivery::default(),
            Some(params.payer),
            |_| Ok(()),
        )
        .await;
    wallet.set_dry_run(false);

    let (dry_run_fee, reserve) = match sim {
        Err(ExecutionFailureKind::DryRun(report)) => match *report {
            DryRunReport::Private {
                fee,
                headroom_reserve,
                ..
            } => (fee.reserve, headroom_reserve.max(fee.reserve)),
            DryRunReport::Public { .. } => {
                bail!("simulation priced a public transaction: holder is not private")
            }
        },
        Err(e) => bail!("prove simulation failed: {e}"),
        Ok(_) => bail!("dry run unexpectedly sent tx"),
    };

    let pending_before_list = wallet
        .owned_pending_messages()
        .await
        .map_err(|e| anyhow!("RPC_UNREACHABLE: pending messages: {e}"))?;
    let pending_before: BTreeSet<u64> = pending_before_list.iter().map(|m| m.position).collect();
    let credit_to = |id: AccountId| -> u128 {
        pending_before_list
            .iter()
            .filter(|m| m.recipient.account_id() == id)
            .filter_map(|m| m.native_credit())
            .sum()
    };

    let payer_balance = wallet
        .get_account_private(params.payer)
        .and_then(|acc| acc.data.native_balance().ok())
        .unwrap_or(0);
    let payer_available = payer_balance.saturating_add(credit_to(params.payer));
    if !gate_wallet_rules::covers_reserve(payer_available, reserve) {
        bail!(
            "{}: private balance is {payer_balance} (+ {} pending refund), fee reserve needed is {reserve}",
            WalletError::FeeReserve.code(),
            credit_to(params.payer)
        );
    }

    // Arm fail-closed outcome check before proving.
    let expected = gate_wallet_rules::Expected {
        gate: *params.gate.value(),
        nft_program: *params.nft_program.value(),
        slot,
        fact: Fact {
            binding,
            not_before,
            expires_at,
        },
        secret,
        fee_inbox: *system_accounts::fee_inbox_account_id().value(),
        max_fee: reserve,
        holder_credit: credit_to(params.holder),
        payer_credit: if params.payer == params.holder {
            0
        } else {
            credit_to(params.payer)
        },
    };
    let key_chain = wallet.storage().key_chain().clone();
    let holder_account_post = wallet
        .get_account_private(params.holder)
        .unwrap_or_default();
    let holder_before = states_of(&holder_account_post);
    let payer_before = (params.payer != params.holder)
        .then(|| states_of(&wallet.get_account_private(params.payer).unwrap_or_default()));
    let holder_id = params.holder;
    let payer_id = params.payer;
    let check: GuardFn = Box::new(move |tx: &LeeTransaction| {
        let LeeTransaction::PrivacyPreserving(ptx) = tx else {
            return Err("not a privacy-preserving transaction".to_owned());
        };
        let m = &ptx.message;
        let e = &m.execution;
        let public = ObservedPublic {
            public_root: e.public_root.is_some(),
            public_actors: m
                .public_context
                .actors
                .keys()
                .map(|x| (*x.account_id.value(), *x.program_account_id.value()))
                .collect(),
            boundary: e.boundary.iter().map(step_from_boundary).collect(),
            window: (e.validity.timestamps.start(), e.validity.timestamps.end()),
            async_messages: e.async_messages.len(),
        };
        let mut kc = key_chain.clone();
        let mut index = kc.build_latest_nullifier_index();
        kc.follow_transaction(m, false, false, &mut index);
        let holder_after = kc
            .private_account(holder_id)
            .map(|f| states_of(f.account))
            .ok_or("holder is not in the key chain")?;
        let payer = payer_before.as_ref().map(|before| {
            (
                before.clone(),
                kc.private_account(payer_id)
                    .map(|f| states_of(f.account))
                    .unwrap_or_default(),
            )
        });
        gate_wallet_rules::outcome_check(
            &expected,
            &public,
            &ObservedPrivate {
                holder_before: holder_before.clone(),
                holder_after,
                payer,
            },
        )
        .map_err(|v| v.join("; "))
    });
    client.set_guard(Some(check));

    let pay_before = read_balance(wallet, params.payer).await?;
    let holder_nft_before = holder_account_post
        .data
        .actor_state(params.nft_program)
        .to_vec();
    let nft_prog = params.nft_program;
    eprintln!(
        "{}",
        sending_proof_line(&SentProof {
            slot: gate_verify::hex(&slot),
            slot_pda: pda.to_string(),
            not_before,
            expires_at,
            binding: gate_verify::hex(&binding),
        })
    );
    let sent = wallet
        .send_tx_with_pre_check(
            build_accounts(),
            0,
            bytes,
            &catalog,
            None,
            AsyncDelivery::default(),
            Some(params.payer),
            |pre| {
                for row in pre {
                    if row.selector == Actor::new(holder_id, nft_prog)
                        && row.data.as_ref() != holder_nft_before.as_slice()
                    {
                        return Err(ExecutionFailureKind::AccountDataError(holder_id));
                    }
                }
                Ok(())
            },
        )
        .await;
    client.set_guard(None);
    let (hash, _) = sent.map_err(|e| anyhow!("{e}"))?;
    let block = match finish_guarded(wallet, client, hash).await {
        Ok(block) => block,
        Err(e) if wait::find_not_seen_yet(&e).is_some() => {
            return Err(e.context(SentProof {
                slot: gate_verify::hex(&slot),
                slot_pda: pda.to_string(),
                not_before,
                expires_at,
                binding: gate_verify::hex(&binding),
            }))
        }
        Err(e) => return Err(e),
    };

    let pay_after = read_balance(wallet, params.payer).await?;
    let pending_after = wallet.owned_pending_messages().await.unwrap_or_default();
    let refund_credit: u128 = pending_after
        .iter()
        .filter(|m| !pending_before.contains(&m.position))
        .filter(|m| m.recipient.account_id() == params.payer)
        .filter_map(|m| m.native_credit())
        .sum();

    let swept_credit: u128 = pending_before_list
        .iter()
        .filter(|m| m.recipient.account_id() == params.payer)
        .filter(|m| !pending_after.iter().any(|a| a.position == m.position))
        .filter_map(|m| m.native_credit())
        .sum();
    let upfront_debit = pay_before
        .saturating_add(swept_credit)
        .saturating_sub(pay_after);

    Ok(GateProved {
        tx: hash.to_string(),
        block,
        slot: gate_verify::hex(&slot),
        slot_pda: pda.to_string(),
        binding: gate_verify::hex(&binding),
        nonce,
        not_before,
        expires_at,
        pay_net_debit: upfront_debit.to_string(),
        refund_pending: refund_credit.to_string(),
        dry_run_fee: dry_run_fee.to_string(),
        dry_run_reserve: reserve.to_string(),
    })
}

/// How many entry records a room entry declares. The room numbers entries as they land, so when
/// others enter first the entry takes a later number; one whose record was not declared reverts.
const ENTRY_RECORDS_DECLARED: u64 = 8;

/// The numbers an entry sent when the room had `total` of `cap` entries may get.
fn possible_entry_numbers(total: u64, cap: u64) -> Result<std::ops::RangeInclusive<u64>> {
    let next = total
        .checked_add(1)
        .ok_or_else(|| anyhow!("room total overflow"))?;
    let last = next.saturating_add(ENTRY_RECORDS_DECLARED - 1);
    // A full room still names one record: the simulation then answers "room: full".
    Ok(next..=last.min(cap.max(next)))
}

/// The entry `actor` made with `slot`, among the records of `numbers`. None if it can't be read:
/// the entry is on chain all the same.
async fn read_own_entry(
    wallet: &GuardedWallet,
    params: &RoomEnterParams,
    numbers: std::ops::RangeInclusive<u64>,
) -> Option<EntryRecord> {
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        for number in numbers.clone() {
            let pda = entry_pda(&params.room_program, number);
            let raw = public_actor_state(wallet, pda, params.room_program).await;
            let entry = raw.ok().and_then(|raw| EntryRecord::decode(&raw));
            if let Some(e) = entry.filter(|e| is_entry_of(e, &params.actor, &params.slot)) {
                return Some(e);
            }
        }
    }
    None
}

fn is_entry_of(entry: &EntryRecord, actor: &AccountId, slot: &[u8; 32]) -> bool {
    entry.actor == *actor && entry.slot == *slot
}

pub async fn enter_room(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: RoomEnterParams,
) -> Result<EnterResult> {
    validate_message(&params.message).map_err(|e| anyhow!("invalid message: {e}"))?;
    validate_username(&params.username).map_err(|e| anyhow!("room: bad username ({e})"))?;

    let state_pda = room_state_pda(&params.room_program);
    let state_raw = public_actor_state(wallet, state_pda, params.room_program).await?;
    let (total, cap) = RoomState::decode(&state_raw)
        .map_or((0, room_core::DEFAULT_ROOM_CAP), |s| (s.total, s.cap));
    let numbers = possible_entry_numbers(total, cap)?;

    let mut accounts = vec![
        AccountIdentity::Public(params.actor).select_program_actor_state(params.room_program),
        AccountIdentity::PublicNoSign(CLOCK_PROGRAM_ACCOUNT_ID)
            .select_program_actor_state(clock_program_id())
            .without_authorization(),
        AccountIdentity::PublicPda {
            program: params.gate,
            seed: PdaSeed::new(params.slot),
        }
        .select_program_actor_state(params.gate)
        .without_authorization(),
        AccountIdentity::PublicPda {
            program: params.room_program,
            seed: slot_marker_seed(&params.slot),
        }
        .select_program_actor_state(params.room_program)
        .without_authorization(),
        AccountIdentity::PublicPda {
            program: params.room_program,
            seed: actor_marker_seed(&params.actor),
        }
        .select_program_actor_state(params.room_program)
        .without_authorization(),
        AccountIdentity::PublicPda {
            program: params.room_program,
            seed: room_state_seed(),
        }
        .select_program_actor_state(params.room_program)
        .without_authorization(),
    ];
    accounts.extend(numbers.clone().map(|number| {
        AccountIdentity::PublicPda {
            program: params.room_program,
            seed: entry_seed(number),
        }
        .select_program_actor_state(params.room_program)
        .without_authorization()
    }));
    if !params.username.is_empty() {
        accounts.push(
            AccountIdentity::PublicPda {
                program: params.room_program,
                seed: username_marker_seed(&params.username),
            }
            .select_program_actor_state(params.room_program)
            .without_authorization(),
        );
    }
    let bytes = borsh::to_vec(&RoomMessage::Act {
        slot: params.slot,
        message: params.message.clone(),
        username: params.username.clone(),
    })?;

    wallet.set_dry_run(true);
    let sim = wallet
        .send_pub_tx_paid_by(accounts.clone(), 0, bytes.clone(), Some(params.payer))
        .await;
    wallet.set_dry_run(false);
    match sim {
        Err(ExecutionFailureKind::DryRun(report)) => {
            let text = report.to_string();
            if text.contains("action REVERTS:") {
                if text.contains("room: full") {
                    bail!("room: full");
                }
                if text.contains("room: username taken") {
                    bail!("room: username taken");
                }
                if text.contains("room: bad username") {
                    bail!("room: bad username");
                }
                if text.contains("room: actor already entered")
                    || text.contains("room: slot already entered")
                {
                    bail!("You are already in the room.");
                }
                bail!("room enter refused in simulation: {text}");
            }
        }
        Err(e) => bail!("room enter dry-run failed: {e}"),
        Ok(_) => bail!("room enter dry-run unexpectedly sent tx"),
    }

    let payer_before = read_balance(wallet, params.payer).await?;
    let hash = wallet
        .send_pub_tx_paid_by(accounts, 0, bytes, Some(params.payer))
        .await
        .map_err(|e| anyhow!("{e}"))?;
    let block = finish_guarded(wallet, client, hash).await?;
    // The entry landed (not reverted): a failed read from here on must not turn it into an error
    // the app would retry with a second paid proof. The fee is then unknown ("") (0.7.1).
    let fee_paid = match read_balance(wallet, params.payer).await {
        Ok(payer_after) => payer_before.saturating_sub(payer_after).to_string(),
        Err(e) => {
            eprintln!("warning: balance not readable after room entry {hash}: {e}");
            String::new()
        }
    };

    let entry = read_own_entry(wallet, &params, numbers).await;
    let block_time_ms = entry.as_ref().map_or(0, |e| e.block_time_ms);
    let block_id = entry.as_ref().map_or(block, |e| e.block_id);

    Ok(EnterResult {
        tx: hash.to_string(),
        block,
        // 0: entered, but the record could not be read back.
        number: entry.as_ref().map_or(0, |e| e.number),
        actor: params.actor.to_string(),
        slot: gate_verify::hex(&params.slot),
        block_time_ms,
        block_id,
        message: params.message,
        username: params.username,
        fee_paid,
    })
}

pub async fn check_tx(sequencer: &str, hash_hex: &str) -> Result<TxCheckResult> {
    let url: url::Url = sequencer
        .parse()
        .with_context(|| format!("invalid sequencer URL '{sequencer}'"))?;
    let rpc = sequencer_client(url.as_str())?;
    let hash: HashType = hash_hex
        .trim()
        .parse()
        .map_err(|e| anyhow!("invalid tx hash '{hash_hex}': {e}"))?;
    match rpc.get_transaction(hash).await? {
        Some((_, block_id)) => Ok(TxCheckResult {
            hash: hash.to_string(),
            found: true,
            block_id: Some(block_id),
        }),
        None => Ok(TxCheckResult {
            hash: hash.to_string(),
            found: false,
            block_id: None,
        }),
    }
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

pub fn prover_status(binary_path: Option<&Path>) -> ProverStatus {
    let dev_mode = std::env::var("RISC0_DEV_MODE").as_deref() == Ok("1");
    let mut found: Option<PathBuf> = None;
    if let Some(env_path) = std::env::var_os("RISC0_SERVER_PATH") {
        let p = PathBuf::from(env_path);
        if is_executable(&p) {
            found = Some(p);
        }
    }
    if found.is_none() {
        let exe = binary_path
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_exe().ok());
        if let Some(exe) = exe {
            let canon = exe.canonicalize().unwrap_or(exe);
            if let Some(dir) = canon.parent() {
                let candidate = dir.join("r0vm");
                if is_executable(&candidate) {
                    found = Some(candidate);
                }
            }
        }
    }
    let r0vm_version = found.as_ref().and_then(|p| {
        let out = ProcessCommand::new(p)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8(out.stdout)
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    });
    let version_ok = r0vm_version.as_deref().is_some_and(is_r0vm_version_line);
    let problem = match (&found, &r0vm_version) {
        _ if version_ok => None,
        (None, _) => {
            Some("No r0vm was found next to the helper or at RISC0_SERVER_PATH.".to_owned())
        }
        (Some(p), None) => Some(format!(
            "{} didn't answer --version (it stopped with an error or said nothing).",
            p.display()
        )),
        (Some(p), Some(line)) => Some(format!(
            "{} says \"{}\", not r0vm {REQUIRED_R0VM_VERSION}.",
            p.display(),
            line.lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(80)
                .collect::<String>()
        )),
    };
    ProverStatus {
        dev_mode,
        has_prover: dev_mode || version_ok,
        prover_path: found.map(|p| p.display().to_string()),
        r0vm_version,
        problem,
    }
}

fn random32() -> Result<[u8; 32]> {
    let mut out = [0u8; 32];
    #[cfg(unix)]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom")
            .context("opening /dev/urandom")?
            .read_exact(&mut out)
            .context("reading 32 random bytes")?;
    }
    #[cfg(not(unix))]
    {
        bail!("unsupported platform for random32");
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Pioneers Collections ops (fresh account, transfer, ChunkTech v2 upload, collection init/claim)
// ---------------------------------------------------------------------------------------------

pub const MAX_COLLECTION_COPIES: u128 = 11_111;
/// Copies of a collection with a minter (mint v3): its minter prints them one by one, so the
/// faucet-paid create cap above does not apply.
pub const MAX_MINTER_COLLECTION_COPIES: u128 = 1_000_000;
pub const MAX_COLLECTION_NAME_BYTES: usize = 64;
pub const MAX_COLLECTION_URI_BYTES: usize = 256;
pub const MAX_COLLECTION_IMAGE_STORED_BYTES: u64 = 1024 * 1024;
pub const MAX_COLLECTION_IMAGE_READ_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_COLLECTION_IMAGE_SIDE: u32 = 2048;
pub const AUTO_COMPRESS_MIN_GAIN: u64 = 5;
const FALLBACK_NEW_ACCOUNT_FUNDING: u128 = 3_000_000;
const FRESH_ACCOUNT_MAX_TRIES: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FreshPublicAccount {
    pub account: String,
    pub initial_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveFundsResult {
    pub tx: String,
    pub block: u64,
    pub from: String,
    pub to: String,
    pub amount: String,
    pub fee_paid: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PictureInfo {
    pub path: String,
    pub filename: String,
    pub mime: String,
    pub original_size: u64,
    pub stored_size: u64,
    pub compressed: bool,
    pub width: u32,
    pub height: u32,
    pub pieces: u32,
    pub piece_size: u32,
    pub version: u8,
    pub root: String,
}

pub struct PackedPicture {
    pub info: PictureInfo,
    pub prepared: lez_chunk_core::Prepared,
    pub version: u8,
}

#[derive(Debug, Clone)]
pub struct ChunkUploadParams {
    pub file: PathBuf,
    pub chunk_program: AccountId,
    pub payer: AccountId,
    pub existing_piece_txs: BTreeMap<u32, String>,
    /// The file is a per-copy picture list (`pioneers-art-list/v1`, text), not a picture.
    pub art_list: bool,
    /// The file is a game run record (`lns-game-replay/1`, JSON), not a picture (helper 0.3.1).
    pub replay: bool,
    /// Where to keep this upload's progress ([`ChunkUploadProgress`]). A resumed upload reads it,
    /// checks on chain whatever was sent but not confirmed, and sends only what is missing.
    pub progress_file: Option<PathBuf>,
    /// Helper 0.3.3 (`--no-simulate`, a game run record only): each send declares a pinned
    /// limit and fee cap instead of being simulated with RISC Zero's r0vm ([`pinned`]).
    pub pinned: Option<PinnedUpload>,
}

/// How a pinned upload ([`ChunkUploadParams::pinned`]) is checked before its first send.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PinnedUpload {
    /// The claim opens its NFT holding next, from the same payer: that send's reserve must be
    /// in the account too before the first piece goes out (`--then-open-holding`).
    pub then_open_holding: bool,
}

/// What a ChunkTech upload has sent so far, saved after every send (`--progress-file`), so a
/// resumed upload never pays again for a piece or a manifest that landed after the last attempt
/// stopped waiting. The cid is the manifest's tx hash, so it can't be worked out from the bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkUploadProgress {
    /// Bundle root (hex) of the file being stored; progress saved for other bytes is ignored.
    pub root: String,
    /// Pieces confirmed on chain: index -> tx hash.
    #[serde(default)]
    pub piece_txs: BTreeMap<u32, String>,
    /// A piece that was sent but not seen in a block yet: (index, tx hash).
    #[serde(default)]
    pub sent_piece: Option<(u32, String)>,
    /// The manifest's tx hash once it was sent (the file's cid once it lands).
    #[serde(default)]
    pub manifest_tx: Option<String>,
}

impl ChunkUploadProgress {
    /// The saved progress for the file whose bundle root is `root_hex`, or a fresh one.
    pub fn load(path: &Path, root_hex: &str) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .filter(|p| p.root == root_hex)
            .unwrap_or_else(|| Self {
                root: root_hex.to_owned(),
                ..Self::default()
            })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)
            .with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    }
}

/// Which upload step a send is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentMark {
    Piece(u32),
    Manifest,
}

/// Saves `hash` in the progress file as sent but not seen yet, just before the send goes out
/// (0.7.1): when the sequencer's reply is lost, Resume finds the hash and checks it on chain
/// instead of sending (and paying for) the same piece or manifest again.
pub fn mark_sending(path: &Path, root_hex: &str, mark: SentMark, hash: &HashType) -> Result<()> {
    let mut p = ChunkUploadProgress::load(path, root_hex);
    match mark {
        SentMark::Piece(i) => p.sent_piece = Some((i, hash.to_string())),
        SentMark::Manifest => p.manifest_tx = Some(hash.to_string()),
    }
    p.save(path)
}

fn sending_hook(path: &Path, root_hex: &str, mark: SentMark) -> OnSendFn {
    let path = path.to_path_buf();
    let root_hex = root_hex.to_owned();
    Box::new(move |h: &HashType| {
        if let Err(e) = mark_sending(&path, &root_hex, mark, h) {
            eprintln!("warning: could not save the upload progress before sending: {e}");
        }
    })
}

/// How long a resumed upload keeps checking a saved, not yet seen transaction before it sends
/// again (the app may have been closed seconds after sending it).
const RESUME_RECHECK: Duration = Duration::from_secs(120);

/// [`tx_landed`], checked every 15 s for up to [`RESUME_RECHECK`].
async fn tx_landed_soon(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    hash: HashType,
) -> Result<bool> {
    let started = std::time::Instant::now();
    loop {
        if tx_landed(wallet, client, hash).await? {
            return Ok(true);
        }
        if started.elapsed() >= RESUME_RECHECK {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(wait::DEFAULT_POLL_INTERVAL_MS)).await;
    }
}

/// Whether `hash` is in a block and was not reverted. An RPC error is an error, never "no":
/// a resumed upload must not send again when the chain can't say.
async fn tx_landed(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    hash: HashType,
) -> Result<bool> {
    match client.inner.get_transaction(hash).await {
        Ok(Some((_, block_id))) => {
            let block = wallet
                .get_block(block_id)
                .await?
                .ok_or_else(|| anyhow!("block {block_id} missing"))?;
            let reverted = block
                .body
                .transactions
                .iter()
                .position(|t| t.hash() == hash)
                .is_some_and(|i| block.body.is_reverted(i));
            Ok(!reverted)
        }
        Ok(None) => Ok(false),
        Err(e) => Err(anyhow!(
            "Could not check {hash} on chain ({e}). Try again shortly."
        )),
    }
}

fn parse_tx_hash(hex: &str) -> Result<HashType> {
    hex_decode_32(hex.trim())
        .map(HashType)
        .map_err(|e| anyhow!("invalid tx hash in the upload progress: {e}"))
}

/// First line of a per-copy picture list (the app's `artlist.rs`).
pub const ART_LIST_MAGIC: &str = "pioneers-art-list/v1";
/// Most bytes in a picture list: 1,000 `cid://` lines fit with room to spare.
pub const MAX_ART_LIST_BYTES: u64 = 128 * 1024;
/// Media type a picture list is stored with.
pub const ART_LIST_MIME: &str = "text/plain";

/// Checks a picture list's text: the magic first line, then one `cid://z…` per line (no blank
/// lines; one final line end allowed). Returns the number of pictures.
pub fn check_art_list_text(data: &[u8]) -> Result<usize> {
    let text = std::str::from_utf8(data).map_err(|_| anyhow!("The picture list is not text."))?;
    let body = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    let mut lines = body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    if lines.next() != Some(ART_LIST_MAGIC) {
        bail!("That is not a picture list (it must start with {ART_LIST_MAGIC}).");
    }
    let mut count = 0usize;
    for (i, line) in lines.enumerate() {
        let ok = line
            .strip_prefix("cid://z")
            .is_some_and(|b| !b.is_empty() && b.chars().all(|c| c.is_ascii_alphanumeric()));
        if !ok {
            bail!(
                "Line {} of the picture list is not a cid:// address.",
                i + 1
            );
        }
        count += 1;
    }
    if count == 0 {
        bail!("The picture list has no pictures.");
    }
    Ok(count)
}

/// Validates a per-copy picture list file and packs it for ChunkTech like a picture.
pub fn validate_and_pack_art_list(path: &Path) -> Result<PackedPicture> {
    let meta = std::fs::metadata(path).with_context(|| format!("reading {}", path.display()))?;
    if !meta.is_file() {
        bail!("The picture list must be a file.");
    }
    if meta.len() == 0 || meta.len() > MAX_ART_LIST_BYTES {
        bail!("The picture list must be 1 to {MAX_ART_LIST_BYTES} bytes.");
    }
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("File name must be valid UTF-8."))?
        .to_owned();
    if filename.len() > MAX_FILENAME || filename.chars().any(char::is_control) {
        bail!("File name must be at most {MAX_FILENAME} bytes with no control characters.");
    }
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    check_art_list_text(&data)?;
    pack_for_chunk(path, filename, ART_LIST_MIME, &data, 0, 0)
}

/// The Names Browser's record of a finished game run (helper 0.3.1, Finisher NFTs).
pub const REPLAY_FORMAT: &str = "lns-game-replay/1";
/// Most bytes in a stored replay (the Browser's own limit; Basecamp passes at most 65,536
/// characters, so a replay that reached the app is far below it).
pub const MAX_REPLAY_BYTES: u64 = 256 * 1024;
/// Media type a replay is stored with.
pub const REPLAY_MIME: &str = "application/json";

/// Checks a replay's text: UTF-8 JSON, one object, `"format": "lns-game-replay/1"` and a
/// `game_id` of 32 lowercase hex. Returns the game id. Nothing else is judged here: the referee
/// replays the run with its own engine.
pub fn check_replay_text(data: &[u8]) -> Result<String> {
    if data.is_empty() || data.len() as u64 > MAX_REPLAY_BYTES {
        bail!("The run record must be 1 to {MAX_REPLAY_BYTES} bytes.");
    }
    let text = std::str::from_utf8(data).map_err(|_| anyhow!("The run record is not text."))?;
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| anyhow!("The run record is not readable JSON."))?;
    let obj = value
        .as_object()
        .ok_or_else(|| anyhow!("The run record is not a JSON object."))?;
    if obj.get("format").and_then(serde_json::Value::as_str) != Some(REPLAY_FORMAT) {
        bail!("That is not a game run record (format must be {REPLAY_FORMAT}).");
    }
    let game_id = obj
        .get("game_id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if game_id.len() != 32
        || !game_id
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        bail!("The run record has no valid game id.");
    }
    Ok(game_id.to_owned())
}

/// Validates a replay file and packs it for ChunkTech (stored as `application/json`).
pub fn validate_and_pack_replay(path: &Path) -> Result<PackedPicture> {
    let meta = std::fs::metadata(path).with_context(|| format!("reading {}", path.display()))?;
    if !meta.is_file() {
        bail!("The run record must be a file.");
    }
    if meta.len() == 0 || meta.len() > MAX_REPLAY_BYTES {
        bail!("The run record must be 1 to {MAX_REPLAY_BYTES} bytes.");
    }
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("File name must be valid UTF-8."))?
        .to_owned();
    if filename.len() > MAX_FILENAME || filename.chars().any(char::is_control) {
        bail!("File name must be at most {MAX_FILENAME} bytes with no control characters.");
    }
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    check_replay_text(&data)?;
    pack_for_chunk(path, filename, REPLAY_MIME, &data, 0, 0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkUploadResult {
    pub cid: String,
    pub uri: String,
    pub manifest_tx: String,
    pub piece_txs: Vec<String>,
    pub stored_size: u64,
    pub original_size: u64,
    pub compressed: bool,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub piece_fee_paid: String,
    pub manifest_fee_paid: String,
    pub fee_paid: String,
}

#[derive(Debug, Clone)]
pub struct CollectionInitParams {
    pub mint_program: AccountId,
    pub nft_program: AccountId,
    pub name: String,
    pub copies: u128,
    pub uri: String,
    pub staging: Option<AccountId>,
    pub salt: Option<[u8; 32]>,
    pub treasury: Option<AccountId>,
    pub payer: AccountId,
    /// `Some`: a mint v3 collection (`MintMessageV3::Init`) with this minter and description.
    pub v3: Option<CollectionV3>,
    /// A mint v6 collection, whose copies are drawn: free, open to all and without a limit. Takes
    /// the description of `v3`, and no minter.
    pub random: bool,
}

/// The mint v3 fields of a new collection.
#[derive(Debug, Clone)]
pub struct CollectionV3 {
    /// The only account that may claim (print) copies; `None` lets anyone claim, as in v2.
    pub minter: Option<AccountId>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionInitResult {
    pub tx: String,
    pub block: u64,
    pub config: String,
    pub definition: String,
    pub master: String,
    pub staging: String,
    pub salt: String,
    pub treasury: String,
    pub name: String,
    pub uri: String,
    pub copies: String,
    pub supply: String,
    pub fee_paid: String,
    pub move_fee_paid: String,
    pub two_signer: bool,
}

#[derive(Debug, Clone)]
pub struct CollectionClaimParams {
    pub mint_program: AccountId,
    pub nft_program: AccountId,
    pub mint_config: AccountId,
    pub holding: Option<AccountId>,
    pub payer: AccountId,
    pub force_fallback: bool,
    /// The mint program is v2: the claim also writes the copy number to
    /// `copy_pda(config, holding)`, which this transaction must declare. Always on for a mint
    /// v3 config.
    pub record_copy: bool,
    /// Test only: send the claim even when its simulation reverts (it pays its fee), to show a
    /// refusal on chain. The result then has `reverted: true` and the simulated reason.
    pub allow_revert: bool,
    /// `Some`: the mint program is v4, and this note goes into the copy's record (it may be
    /// empty). The config does not tell v4 from v3, so the caller has to know.
    pub note: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionClaimResult {
    pub tx: String,
    pub block: u64,
    pub config: String,
    pub definition: String,
    pub holding: String,
    pub copy_number: u64,
    pub fee_paid: String,
    pub move_fee_paid: String,
    pub two_signer: bool,
    /// Only with `allow_revert`: the claim landed but reverted, for `refusal`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reverted: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub refusal: String,
}

/// Strictly identifies PNG, JPEG, GIF, or WebP from magic bytes (rejects SVG, HTML, etc.).
pub fn image_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Validates image magic bytes, decodes with strict 2048x2048 limits, and returns `(mime, w, h)`.
pub fn validate_image_bytes(bytes: &[u8]) -> Result<(&'static str, u32, u32)> {
    let mime = image_kind(bytes).ok_or_else(|| {
        anyhow!("Unsupported picture format. Choose a PNG, JPEG, GIF, or WebP image.")
    })?;
    let (w, h) = if mime == "image/png" {
        let limits = png::Limits {
            bytes: (MAX_COLLECTION_IMAGE_SIDE * MAX_COLLECTION_IMAGE_SIDE * 8) as usize,
        };
        let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), limits);
        let tf = png::Transformations::EXPAND | png::Transformations::STRIP_16;
        decoder.set_transformations(tf);
        let mut reader = decoder
            .read_info()
            .map_err(|_| anyhow!("Could not read PNG header; the file may be damaged."))?;
        let (w, h) = (reader.info().width, reader.info().height);
        if w == 0 || h == 0 || w > MAX_COLLECTION_IMAGE_SIDE || h > MAX_COLLECTION_IMAGE_SIDE {
            bail!("Picture dimensions ({w}x{h}) must be 1 to {MAX_COLLECTION_IMAGE_SIDE} px.");
        }
        let buf_size = reader
            .output_buffer_size()
            .ok_or_else(|| anyhow!("Picture buffer size overflow."))?;
        let mut buffer = vec![0u8; buf_size];
        reader
            .next_frame(&mut buffer)
            .map_err(|_| anyhow!("Could not decode PNG image data; the file may be damaged."))?;
        (w, h)
    } else {
        let format = match mime {
            "image/jpeg" => image::ImageFormat::Jpeg,
            "image/gif" => image::ImageFormat::Gif,
            "image/webp" => image::ImageFormat::WebP,
            _ => bail!("Unsupported picture format."),
        };
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
        let mut limits = image::Limits::no_limits();
        limits.max_image_width = Some(MAX_COLLECTION_IMAGE_SIDE);
        limits.max_image_height = Some(MAX_COLLECTION_IMAGE_SIDE);
        let max_side = u64::from(MAX_COLLECTION_IMAGE_SIDE);
        limits.max_alloc = Some(max_side * max_side * 8);
        reader.limits(limits);
        let decoded = reader.decode();
        let img = decoded.map_err(|_| {
            anyhow!("Could not decode picture (max {MAX_COLLECTION_IMAGE_SIDE} px per side).")
        })?;
        let (w, h) = (img.width(), img.height());
        if w == 0 || h == 0 || w > MAX_COLLECTION_IMAGE_SIDE || h > MAX_COLLECTION_IMAGE_SIDE {
            bail!("Picture dimensions ({w}x{h}) must be 1 to {MAX_COLLECTION_IMAGE_SIDE} px.");
        }
        (w, h)
    };
    Ok((mime, w, h))
}

/// Validates a local image file and packs it for ChunkTech v2 upload (auto zstd if >=5% smaller,
/// stored size <= 1 MiB, dimensions <= 2048 px/side).
pub fn validate_and_pack_picture(path: &Path) -> Result<PackedPicture> {
    let meta = std::fs::metadata(path).with_context(|| format!("reading {}", path.display()))?;
    if !meta.is_file() {
        bail!("Choose an image file, not a folder or special file.");
    }
    let size = meta.len();
    if size == 0 {
        bail!("That picture file is empty.");
    }
    if size > MAX_COLLECTION_IMAGE_READ_BYTES {
        bail!("That picture file is too large (over 2 MiB raw).");
    }
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("File name must be valid UTF-8."))?
        .to_owned();
    if filename.len() > MAX_FILENAME || filename.chars().any(char::is_control) {
        bail!("File name must be at most {MAX_FILENAME} bytes with no control characters.");
    }
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let (mime, width, height) = validate_image_bytes(&data)?;
    pack_for_chunk(path, filename, mime, &data, width, height)
}

/// Packs checked bytes for ChunkTech v2 (auto zstd if >=5% smaller, stored size <= 1 MiB).
fn pack_for_chunk(
    path: &Path,
    filename: String,
    mime: &str,
    data: &[u8],
    width: u32,
    height: u32,
) -> Result<PackedPicture> {
    let piece_size = if data.len() <= MAX_PIECE_V1 {
        MAX_PIECE_V1 as u32
    } else {
        MAX_PIECE as u32
    };
    let raw_res = lez_chunk_core::prepare(data, piece_size, ENCODING_NONE);
    let raw = raw_res.map_err(|e| anyhow!("{e}"))?;
    let zstd = lez_chunk_core::prepare(data, piece_size, ENCODING_ZSTD).ok();
    let raw_limit = u128::from(raw.bundle.total_size) * u128::from(100 - AUTO_COMPRESS_MIN_GAIN);
    let chosen = match zstd {
        Some(z) if u128::from(z.bundle.total_size) * 100 <= raw_limit => z,
        _ => raw,
    };
    if chosen.bundle.total_size > MAX_COLLECTION_IMAGE_STORED_BYTES {
        bail!(
            "That picture is {} bytes stored, over the 1 MiB ({}) limit.",
            chosen.bundle.total_size,
            MAX_COLLECTION_IMAGE_STORED_BYTES
        );
    }
    let version = if chosen.encoding == ENCODING_NONE
        && (chosen.bundle.piece_size as usize) <= MAX_PIECE_V1
    {
        VERSION_1
    } else {
        VERSION_2
    };
    let info = PictureInfo {
        path: path.display().to_string(),
        filename,
        mime: mime.to_owned(),
        original_size: chosen.original_size,
        stored_size: chosen.bundle.total_size,
        compressed: chosen.encoding == ENCODING_ZSTD,
        width,
        height,
        pieces: chosen.bundle.total,
        piece_size: chosen.bundle.piece_size,
        version,
        root: hex_encode(&chosen.bundle.root),
    };
    Ok(PackedPicture {
        info,
        prepared: chosen,
        version,
    })
}

pub fn validate_collection_name(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        bail!("Collection name cannot be empty.");
    }
    if name.len() > MAX_COLLECTION_NAME_BYTES {
        let len = name.len();
        bail!("Collection name is {len} bytes (max {MAX_COLLECTION_NAME_BYTES} bytes).");
    }
    if name.chars().any(char::is_control) {
        bail!("Collection name cannot contain control characters.");
    }
    Ok(())
}

/// Creates a fresh public account in `wallet` and verifies on chain that it has zero balance,
/// zero nonce, and empty NFT/mint actor states. Retries up to 20 times if a wallet collides
/// with an account used in an earlier test.
pub async fn ensure_fresh_public_account(
    wallet: &mut GuardedWallet,
    nft_program: Option<AccountId>,
    mint_program: Option<AccountId>,
) -> Result<FreshPublicAccount> {
    for _ in 0..FRESH_ACCOUNT_MAX_TRIES {
        let (id, _) = wallet.create_new_account_public(None);
        let bal = read_balance(wallet, id).await.unwrap_or(0);
        if bal > 0 {
            continue;
        }
        if let Ok(nonces) = wallet.get_accounts_nonces(&[id]).await {
            if nonces.first().is_some_and(|n| n.0 != 0) {
                continue;
            }
        }
        if let Some(nft) = nft_program {
            let st = public_actor_state(wallet, id, nft).await;
            if !st.unwrap_or_default().is_empty() {
                continue;
            }
        }
        if let Some(mint) = mint_program {
            let st = public_actor_state(wallet, id, mint).await;
            if !st.unwrap_or_default().is_empty() {
                continue;
            }
        }
        wallet.store_persistent_data()?;
        let initial_key = wallet
            .get_account_initial_key(id)
            .map(|k| k.to_string())
            .unwrap_or_default();
        return Ok(FreshPublicAccount {
            account: id.to_string(),
            initial_key,
        });
    }
    bail!("Could not generate an unused public account after {FRESH_ACCOUNT_MAX_TRIES} attempts.");
}

/// Transfers native LEZ between two public accounts. If `to` belongs to this wallet, passes
/// `AccountIdentity::Public(to)` so LEZ admits a brand-new destination account automatically.
/// What a dry run's error means for the fallback that funds a fresh account first (0.7.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DryRunRefusal {
    /// The chain could not be read or reached during the simulation: nothing was sent, and a
    /// fresh account's funding has nothing to do with it.
    Transport(String),
    /// Anything else: the fresh account may need funds of its own first.
    MayNeedFunding,
}

/// Sorts a dry run's error. Read from the v0.4.1 source, not seen on chain: an unadmitted
/// actor's refusal is chargeable there, so it seems to come back as a revert reason inside the
/// dry-run report, which is handled before this. What reaches here should then be a read
/// failure or a build refusal. Only a build refusal is still taken to mean "fund it first" (as
/// on older networks), so a brief RPC failure no longer moves funds.
pub fn classify_dry_run_error(e: &ExecutionFailureKind) -> DryRunRefusal {
    match e {
        ExecutionFailureKind::SequencerError(_)
        | ExecutionFailureKind::SequencerClientError(_)
        | ExecutionFailureKind::PrivateFeeBelowHead(_)
        | ExecutionFailureKind::MultiSequencerTransactionSendError
        | ExecutionFailureKind::JoinError(_)
        | ExecutionFailureKind::StorageError(_) => DryRunRefusal::Transport(e.to_string()),
        _ => DryRunRefusal::MayNeedFunding,
    }
}

fn nothing_sent_words(why: &str) -> String {
    format!("Nothing was sent: the chain could not be read ({why}). Try again in a minute.")
}

/// How much the fallback moves to a fresh account that holds `have`: up to
/// FALLBACK_NEW_ACCOUNT_FUNDING, so an account funded by an earlier try is not paid again.
pub fn fallback_top_up(have: u128) -> u128 {
    FALLBACK_NEW_ACCOUNT_FUNDING.saturating_sub(have)
}

/// Funds a fresh account for the fallback (only what it lacks) and returns the move's fee.
async fn fund_fallback_account(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    from: AccountId,
    to: AccountId,
) -> Result<u128> {
    let have = read_balance(wallet, to)
        .await
        .map_err(|e| anyhow!("{}", nothing_sent_words(&e.to_string())))?;
    let amount = fallback_top_up(have);
    if amount == 0 {
        return Ok(0);
    }
    let moved = move_public_funds(wallet, client, from, to, amount).await?;
    Ok(moved.fee_paid.parse::<u128>().unwrap_or(0))
}

pub async fn move_public_funds(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    from: AccountId,
    to: AccountId,
    amount: u128,
) -> Result<MoveFundsResult> {
    move_public_funds_with(wallet, client, from, to, amount, None).await
}

/// [`move_public_funds`], with pinned fees when `pinned` is given (helper 0.3.3: no simulation).
async fn move_public_funds_with(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    from: AccountId,
    to: AccountId,
    amount: u128,
    pinned: Option<(&PinnedPlan, PinnedSend)>,
) -> Result<MoveFundsResult> {
    if amount == 0 {
        bail!("transfer amount must be greater than zero");
    }
    let sender = AccountIdentity::Public(from);
    let recipient = if wallet.get_account_initial_key(to).is_some() {
        AccountIdentity::Public(to)
    } else {
        AccountIdentity::PublicNoSign(to)
    };
    let from_before = read_balance(wallet, from).await?;
    if let Some((plan, send)) = pinned {
        wallet.set_fee_params(plan.fee_params(client, &send).await);
    }
    let moved = NativeTokenTransfer(wallet)
        .transfer(sender, recipient, amount, CreditDelivery::Automatic)
        .await;
    wallet.set_fee_params(FeeParams::default());
    let (hash, _) = moved.map_err(|e| anyhow!("public transfer failed: {e}"))?;
    let block = finish_guarded(wallet, client, hash).await?;
    // The transfer landed: a failed read now only leaves its fee unknown (0.7.1).
    let fee_paid = match read_balance(wallet, from).await {
        Ok(from_after) => from_before
            .saturating_sub(from_after)
            .saturating_sub(amount),
        Err(e) => {
            eprintln!("warning: balance not readable after transfer {hash}: {e}");
            0
        }
    };
    Ok(MoveFundsResult {
        tx: hash.to_string(),
        block,
        from: from.to_string(),
        to: to.to_string(),
        amount: amount.to_string(),
        fee_paid: fee_paid.to_string(),
    })
}

/// Uploads a validated picture to ChunkTech v2 from `params.payer`. Supports resuming from
/// `params.existing_piece_txs` (map of piece index -> confirmed 64-hex tx hash).
pub async fn upload_chunk_picture(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: ChunkUploadParams,
) -> Result<ChunkUploadResult> {
    let packed = if params.replay {
        validate_and_pack_replay(&params.file)?
    } else if params.art_list {
        validate_and_pack_art_list(&params.file)?
    } else {
        validate_and_pack_picture(&params.file)?
    };
    let payer_id = AccountIdentity::Public(params.payer);
    let payer_chunk = payer_id.select_program_actor_state(params.chunk_program);
    let mentions = vec![payer_chunk];

    // Resume: confirmed pieces are reused; a piece or manifest that was sent but not seen is
    // checked on chain first and only sent again if it is not there.
    let progress_path = params.progress_file.clone();
    let root_hex = hex_encode(&packed.prepared.bundle.root);
    let mut progress = progress_path
        .as_deref()
        .map(|p| ChunkUploadProgress::load(p, &root_hex));
    let mut existing = params.existing_piece_txs.clone();
    if let Some(prog) = progress.as_mut() {
        for (i, h) in &prog.piece_txs {
            existing.entry(*i).or_insert_with(|| h.clone());
        }
        if let Some((idx, h)) = prog.sent_piece.take() {
            if tx_landed_soon(wallet, client, parse_tx_hash(&h)?).await? {
                existing.insert(idx, h.clone());
                prog.piece_txs.insert(idx, h);
            }
        }
        if let Some(m) = prog.manifest_tx.clone() {
            let hash = parse_tx_hash(&m)?;
            if tx_landed_soon(wallet, client, hash).await? {
                // Stored by an earlier attempt: nothing to send or pay.
                let cid = encode_cid(&hash.0);
                let piece_txs: Vec<String> = existing.values().cloned().collect();
                return Ok(ChunkUploadResult {
                    uri: format!("cid://{cid}"),
                    cid,
                    manifest_tx: hash.to_string(),
                    piece_txs,
                    stored_size: packed.info.stored_size,
                    original_size: packed.info.original_size,
                    compressed: packed.info.compressed,
                    mime: packed.info.mime,
                    width: packed.info.width,
                    height: packed.info.height,
                    piece_fee_paid: "0".to_owned(),
                    manifest_fee_paid: "0".to_owned(),
                    fee_paid: "0".to_owned(),
                });
            }
            prog.manifest_tx = None;
        }
        if let Some(path) = progress_path.as_deref() {
            prog.save(path)?;
        }
    }

    // Pinned (helper 0.3.3): what the simulation would have checked, checked before any send.
    let plan = match params.pinned {
        Some(how) => {
            Some(plan_pinned_upload(wallet, client, &params, &packed, &existing, how).await?)
        }
        None => None,
    };

    let mut piece_hashes: Vec<[u8; 32]> = Vec::with_capacity(packed.prepared.bundle.pieces.len());
    let mut piece_txs_hex: Vec<String> = Vec::with_capacity(packed.prepared.bundle.pieces.len());
    let mut piece_fee_total: u128 = 0;

    for (i, data) in packed.prepared.bundle.pieces.iter().enumerate() {
        let index = u32::try_from(i)?;
        if let Some(existing_hex) = existing.get(&index) {
            let h = hex_decode_32(existing_hex.trim())
                .map_err(|e| anyhow!("invalid existing piece tx {index}: {e}"))?;
            piece_hashes.push(h);
            piece_txs_hex.push(hex_encode(&h));
            continue;
        }
        let inst = lez_chunk_core::Instruction::Piece {
            root: packed.prepared.bundle.root,
            index,
            total: packed.prepared.bundle.total,
            data: data.clone(),
        };
        let bytes = borsh::to_vec(&inst)?;
        let before = read_balance(wallet, params.payer).await?;
        if let Some(path) = progress_path.as_deref() {
            client.set_on_send(Some(sending_hook(path, &root_hex, SentMark::Piece(index))));
        }
        if let Some(plan) = plan.as_ref() {
            let send = PinnedSend::piece(data.len(), bytes.len());
            wallet.set_fee_params(plan.fee_params(client, &send).await);
        }
        let sent = wallet
            .send_pub_tx_paid_by(mentions.clone(), 0, bytes, Some(params.payer))
            .await;
        wallet.set_fee_params(FeeParams::default());
        client.set_on_send(None);
        let hash = sent.map_err(|e| anyhow!("ChunkTech piece {index} send failed: {e}"))?;
        if let (Some(prog), Some(path)) = (progress.as_mut(), progress_path.as_deref()) {
            prog.sent_piece = Some((index, hash.to_string()));
            prog.save(path)?;
        }
        let _block = finish_guarded(wallet, client, hash).await?;
        if let (Some(prog), Some(path)) = (progress.as_mut(), progress_path.as_deref()) {
            prog.sent_piece = None;
            prog.piece_txs.insert(index, hash.to_string());
            prog.save(path)?;
        }
        let after = read_balance(wallet, params.payer).await?;
        piece_fee_total = piece_fee_total.saturating_add(before.saturating_sub(after));
        piece_hashes.push(hash.0);
        piece_txs_hex.push(hash.to_string());
    }

    let manifest = packed.prepared.manifest(
        packed.version,
        packed.info.filename.clone(),
        packed.info.mime.clone(),
        piece_hashes,
    );
    let manifest = manifest.map_err(|e| anyhow!("building ChunkTech manifest: {e}"))?;
    let manifest_bytes = borsh::to_vec(&lez_chunk_core::Instruction::Manifest(manifest))?;
    let before_manifest = read_balance(wallet, params.payer).await?;
    if let Some(path) = progress_path.as_deref() {
        client.set_on_send(Some(sending_hook(path, &root_hex, SentMark::Manifest)));
    }
    if let Some(plan) = plan.as_ref() {
        let send = PinnedSend::manifest(manifest_bytes.len());
        wallet.set_fee_params(plan.fee_params(client, &send).await);
    }
    let sent = wallet
        .send_pub_tx_paid_by(mentions, 0, manifest_bytes, Some(params.payer))
        .await;
    wallet.set_fee_params(FeeParams::default());
    client.set_on_send(None);
    let manifest_hash = sent.map_err(|e| anyhow!("ChunkTech manifest send failed: {e}"))?;
    if let (Some(prog), Some(path)) = (progress.as_mut(), progress_path.as_deref()) {
        prog.manifest_tx = Some(manifest_hash.to_string());
        prog.save(path)?;
    }
    let _manifest_block = finish_guarded(wallet, client, manifest_hash).await?;
    let after_manifest = read_balance(wallet, params.payer).await?;
    let manifest_fee_paid = before_manifest.saturating_sub(after_manifest);
    let total_fee = piece_fee_total.saturating_add(manifest_fee_paid);

    let cid = encode_cid(&manifest_hash.0);
    let uri = format!("cid://{cid}");

    Ok(ChunkUploadResult {
        cid,
        uri,
        manifest_tx: manifest_hash.to_string(),
        piece_txs: piece_txs_hex,
        stored_size: packed.info.stored_size,
        original_size: packed.info.original_size,
        compressed: packed.info.compressed,
        mime: packed.info.mime,
        width: packed.info.width,
        height: packed.info.height,
        piece_fee_paid: piece_fee_total.to_string(),
        manifest_fee_paid: manifest_fee_paid.to_string(),
        fee_paid: total_fee.to_string(),
    })
}

/// The fee quote a pinned upload or holding open was checked against, and the wallet's headroom.
pub struct PinnedPlan {
    quote: FeeStateQuote,
    headroom_blocks: u64,
}

impl PinnedPlan {
    /// The sequencer's fee quote now (an RPC error means nothing was sent yet).
    async fn read(wallet: &GuardedWallet, client: &GuardedClient) -> Result<Self> {
        let quote = client
            .get_fee_state()
            .await
            .map_err(|e| anyhow!("{}", nothing_sent_words(&format!("get_fee_state: {e}"))))?;
        Ok(Self {
            quote,
            headroom_blocks: wallet.config().fee_headroom_blocks,
        })
    }

    /// The fee parameters for `send`, its cap priced off a fresh quote (the base fees may have
    /// moved since the check), or off the checked one if the chain can't be read just now.
    async fn fee_params(&self, client: &GuardedClient, send: &PinnedSend) -> FeeParams {
        let fresh = client.get_fee_state().await.ok();
        let quote = fresh.as_ref().unwrap_or(&self.quote);
        send.fee_params(quote, self.headroom_blocks)
    }

    /// Refuses, before anything is sent, when `payer` holds less than `sends` need; otherwise
    /// what it holds.
    async fn check_balance(
        &self,
        wallet: &mut GuardedWallet,
        payer: AccountId,
        sends: &[PinnedSend],
    ) -> Result<u128> {
        let have = read_balance(wallet, payer)
            .await
            .map_err(|e| anyhow!("{}", nothing_sent_words(&e.to_string())))?;
        let need = pinned::need(sends, &self.quote);
        if have < need {
            bail!("{}", pinned::short_words(&payer.to_string(), have, need));
        }
        Ok(have)
    }
}

/// The bytes of an `InitializeHolding` of `definition` (its size is the same for any).
pub fn holding_open_instruction(definition: AccountId) -> Result<Vec<u8>> {
    Ok(borsh::to_vec(&nft_core::Message::InitializeHolding {
        definition,
    })?)
}

/// A pinned upload's checks (helper 0.3.3), before anything is sent: it is a game run record of
/// the shape the limits were measured for, and the payer holds the reserve of every send still
/// to go: the pieces not stored yet, the manifest and, with `then_open_holding`, the holding.
async fn plan_pinned_upload(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: &ChunkUploadParams,
    packed: &PackedPicture,
    stored: &BTreeMap<u32, String>,
    how: PinnedUpload,
) -> Result<PinnedPlan> {
    if !params.replay {
        bail!("Pinned fees (--no-simulate) are only for a game run record (--replay).");
    }
    let bundle = &packed.prepared.bundle;
    if bundle.total != 1 || bundle.pieces.len() != 1 {
        bail!(
            "A run record is stored in one piece; this one needs {}, so its limits are not pinned.",
            bundle.total
        );
    }
    if packed.info.filename.len() > pinned::MAX_PINNED_FILENAME {
        bail!("The run record's file name is too long for pinned fees.");
    }
    let mut sends = Vec::new();
    for (i, data) in bundle.pieces.iter().enumerate() {
        let index = u32::try_from(i)?;
        if data.len() > pinned::MAX_PINNED_PIECE {
            bail!("The run record is too large for pinned fees.");
        }
        if stored.contains_key(&index) {
            continue;
        }
        let inst = lez_chunk_core::Instruction::Piece {
            root: bundle.root,
            index,
            total: bundle.total,
            data: data.clone(),
        };
        sends.push(PinnedSend::piece(data.len(), borsh::to_vec(&inst)?.len()));
    }
    // Piece hashes are 32 bytes whatever they are: the manifest's size is known now.
    let manifest = packed
        .prepared
        .manifest(
            packed.version,
            packed.info.filename.clone(),
            packed.info.mime.clone(),
            vec![[0u8; 32]; bundle.pieces.len()],
        )
        .map_err(|e| anyhow!("building ChunkTech manifest: {e}"))?;
    let manifest_len = borsh::to_vec(&lez_chunk_core::Instruction::Manifest(manifest))?.len();
    sends.push(PinnedSend::manifest(manifest_len));
    if how.then_open_holding {
        sends.push(PinnedSend::holding_open(
            holding_open_instruction(params.chunk_program)?.len(),
        ));
    }
    let plan = PinnedPlan::read(wallet, client).await?;
    plan.check_balance(wallet, params.payer, &sends).await?;
    Ok(plan)
}

/// Initializes a new free (price 0) collection on the Logos Pioneers mint program.
/// Uses a fresh unused staging account (or `params.staging`) and random salt (or `params.salt`).
/// Tries a 2-signer public transaction paid directly by `params.payer` first; if LEZ requires
/// the staging account to be admitted/funded first, falls back to transferring funds and paying
/// from `staging`.
pub async fn init_collection(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: CollectionInitParams,
) -> Result<CollectionInitResult> {
    validate_collection_name(&params.name)?;
    let max_copies = match &params.v3 {
        Some(CollectionV3 {
            minter: Some(_), ..
        }) => MAX_MINTER_COLLECTION_COPIES,
        _ => MAX_COLLECTION_COPIES,
    };
    if params.copies == 0 || params.copies > max_copies {
        bail!("Copies must be between 1 and {max_copies}.");
    }
    if let Some(v3) = &params.v3 {
        if v3.description.len() > MAX_DESCRIPTION_LEN {
            bail!("The description is longer than {MAX_DESCRIPTION_LEN} bytes.");
        }
        if v3.description.chars().any(char::is_control) {
            bail!("The description cannot contain control characters or line breaks.");
        }
    }
    if params.random && params.v3.as_ref().is_some_and(|v3| v3.minter.is_some()) {
        bail!("A random collection has no minter.");
    }
    let uri = params.uri.trim().to_owned();
    if uri.is_empty() || uri.len() > MAX_COLLECTION_URI_BYTES {
        bail!("Collection picture URI must be 1 to {MAX_COLLECTION_URI_BYTES} bytes.");
    }
    if uri.chars().any(|c| c.is_control() || c.is_whitespace()) {
        bail!("Collection picture URI cannot contain spaces or control characters.");
    }

    let treasury = params.treasury.unwrap_or(params.payer);
    let staging = match params.staging {
        Some(id) => id,
        None => {
            let fresh = ensure_fresh_public_account(
                wallet,
                Some(params.nft_program),
                Some(params.mint_program),
            )
            .await?;
            fresh.account.parse::<AccountId>()?
        }
    };
    let salt = match params.salt {
        Some(s) => s,
        None => random32()?,
    };
    let supply = params
        .copies
        .checked_add(1)
        .ok_or_else(|| anyhow!("supply overflow"))?;

    let cfg = config_pda(&params.mint_program, &salt, &staging);
    let def = definition_pda(&params.mint_program, &salt, &staging);
    let mstr = master_pda(&params.mint_program, &salt, &staging);

    let metadata = NftMetadata {
        standard: MetadataStandard::Simple,
        uri: uri.clone(),
        creators: treasury.to_string(),
    };
    let bytes = match &params.v3 {
        _ if params.random => borsh::to_vec(&draw::free_init(
            salt,
            &params.name,
            supply,
            metadata,
            treasury,
            params.v3.as_ref().map_or("", |v3| &v3.description),
        ))?,
        None => borsh::to_vec(&MintMessage::Init {
            salt,
            name: params.name.clone(),
            printable_supply: supply,
            metadata,
            price: 0,
            treasury,
        })?,
        Some(v3) => borsh::to_vec(&MintMessageV3::Init {
            salt,
            name: params.name.clone(),
            printable_supply: supply,
            metadata,
            price: 0,
            treasury,
            minter: v3.minter,
            description: v3.description.clone(),
        })?,
    };

    let accounts = vec![
        AccountIdentity::Public(staging).select_program_actor_state(params.mint_program),
        AccountIdentity::Public(staging).select_program_actor_state(params.nft_program),
        AccountIdentity::PublicPda {
            program: params.mint_program,
            seed: config_seed(&salt, &staging),
        }
        .select_program_actor_state(params.mint_program)
        .without_authorization(),
        AccountIdentity::PublicPda {
            program: params.mint_program,
            seed: definition_seed(&salt, &staging),
        }
        .select_program_actor_state(params.nft_program)
        .without_authorization(),
        AccountIdentity::PublicPda {
            program: params.mint_program,
            seed: master_seed(&salt, &staging),
        }
        .select_program_actor_state(params.nft_program)
        .without_authorization(),
    ];

    wallet.set_dry_run(true);
    let sim = wallet
        .send_pub_tx_paid_by(accounts.clone(), 0, bytes.clone(), Some(params.payer))
        .await;
    wallet.set_dry_run(false);

    let mut two_signer = true;
    let mut move_fee_paid: u128 = 0;
    let mut effective_payer = params.payer;

    match sim {
        Err(ExecutionFailureKind::DryRun(report)) => {
            let text = report.to_string();
            if text.contains("action REVERTS:") {
                bail!("Collection creation refused in simulation: {text}");
            }
        }
        Err(e) if staging != params.payer => {
            // Fall back to funding the fresh staging account first, then paying from staging,
            // but never because the chain couldn't be read (0.7.1).
            if let DryRunRefusal::Transport(why) = classify_dry_run_error(&e) {
                bail!("{}", nothing_sent_words(&why));
            }
            move_fee_paid = fund_fallback_account(wallet, client, params.payer, staging).await?;
            effective_payer = staging;
            two_signer = false;
        }
        Err(e) => bail!("Collection init dry-run failed: {e}"),
        Ok(_) => bail!("Collection init dry-run unexpectedly sent a transaction"),
    }

    let payer_before = read_balance(wallet, effective_payer).await?;
    let hash = wallet
        .send_pub_tx_paid_by(accounts, 0, bytes, Some(effective_payer))
        .await
        .map_err(|e| anyhow!("Collection init send failed: {e}"))?;
    let block = finish_guarded(wallet, client, hash).await?;
    let payer_after = read_balance(wallet, effective_payer).await?;
    let fee_paid = payer_before.saturating_sub(payer_after);

    let cfg_raw = public_actor_state(wallet, cfg, params.mint_program).await?;
    let empty =
        || anyhow!("Collection init confirmed in block {block} but config PDA {cfg} is empty.");
    if params.random {
        MintStateV6::decode(&cfg_raw).ok_or_else(empty)?;
    } else if let (stored, Some(v3)) = (
        MintStateV3::decode_any(&cfg_raw).ok_or_else(empty)?,
        &params.v3,
    ) {
        if stored.minter != v3.minter || stored.description != v3.description {
            bail!("Collection init confirmed in block {block} but config {cfg} is not the v3 one sent.");
        }
    }

    Ok(CollectionInitResult {
        tx: hash.to_string(),
        block,
        config: cfg.to_string(),
        definition: def.to_string(),
        master: mstr.to_string(),
        staging: staging.to_string(),
        salt: hex_encode(&salt),
        treasury: treasury.to_string(),
        name: params.name,
        uri,
        copies: params.copies.to_string(),
        supply: supply.to_string(),
        fee_paid: fee_paid.to_string(),
        move_fee_paid: move_fee_paid.to_string(),
        two_signer,
    })
}

/// Claims 1 copy of a listed collection (`params.mint_config`) into a fresh unused public
/// holding account (or `params.holding`), folding `InitializeHolding` + `PrintNft` into one
/// transaction. Tries 2-signer paid by `params.payer` first and falls back to moving funds if
/// needed. Verifies the resulting `NftState::Copy` on chain.
pub async fn claim_collection_copy(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: CollectionClaimParams,
) -> Result<CollectionClaimResult> {
    let cfg = params.mint_config;
    let cfg_raw = public_actor_state(wallet, cfg, params.mint_program).await?;
    // Any version: v1/v2 (no minter) or v3 (copy records always, maybe a minter).
    let state = MintStateV3::decode_any(&cfg_raw)
        .ok_or_else(|| anyhow!("Collection config {cfg} was not found on chain."))?;
    let is_v3 = state.version == mint_core::MINT_STATE_V3_VERSION;
    let record_copy = params.record_copy || is_v3;
    if let Some(minter) = state.minter {
        if minter != params.payer && !params.allow_revert {
            bail!("Only this collection's minter can give out its copies.");
        }
    }

    if let Some(note) = &params.note {
        if note.len() > MAX_NOTE_LEN {
            bail!(
                "The note is {} bytes; the most is {MAX_NOTE_LEN}.",
                note.len()
            );
        }
        if !is_v3 {
            bail!("Only a mint v4 collection's copies carry a note.");
        }
    }

    let expected_cfg = config_pda(&params.mint_program, &state.salt, &state.staging);
    if expected_cfg != cfg {
        bail!("Account {cfg} is not a valid config PDA of this mint program.");
    }
    if state.supply <= 1 || u128::from(state.minted) >= state.supply - 1 {
        bail!("All copies are taken.");
    }

    let holding = match params.holding {
        Some(id) => id,
        None => {
            let fresh = ensure_fresh_public_account(
                wallet,
                Some(params.nft_program),
                Some(params.mint_program),
            )
            .await?;
            fresh.account.parse::<AccountId>()?
        }
    };

    let mut accounts = vec![
        AccountIdentity::PublicPda {
            program: params.mint_program,
            seed: config_seed(&state.salt, &state.staging),
        }
        .select_program_actor_state(params.mint_program)
        .without_authorization(),
        AccountIdentity::PublicNoSign(state.definition)
            .select_program_actor_state(params.nft_program)
            .without_authorization(),
        AccountIdentity::PublicPda {
            program: params.mint_program,
            seed: master_seed(&state.salt, &state.staging),
        }
        .select_program_actor_state(params.nft_program)
        .without_authorization(),
        // A holding of this wallet authorizes its folded InitializeHolding; another account's
        // (a minter printing to a player) must already be open and is only declared.
        if holds_public_key(wallet, holding) {
            AccountIdentity::Public(holding).select_program_actor_state(params.nft_program)
        } else {
            AccountIdentity::PublicNoSign(holding)
                .select_program_actor_state(params.nft_program)
                .without_authorization()
        },
    ];
    // The payer's native balance as a signer: lent to the price transfer, and, for a collection
    // with a minter, the grant by which the program knows the minter signed (even at price 0).
    if state.price > 0 || state.minter.is_some() {
        accounts.push(AccountIdentity::Public(params.payer).balance());
    }
    if state.price > 0 {
        accounts.push(
            AccountIdentity::PublicNoSign(state.treasury)
                .balance()
                .without_authorization(),
        );
    }
    let copy_account = copy_pda(&params.mint_program, &cfg, &holding);
    if record_copy {
        accounts.push(
            AccountIdentity::PublicPda {
                program: params.mint_program,
                seed: copy_seed(&cfg, &holding),
            }
            .select_program_actor_state(params.mint_program)
            .without_authorization(),
        );
    }
    let bytes = match params.note {
        Some(note) => borsh::to_vec(&MintMessageV4::Claim {
            payer: params.payer,
            to: holding,
            note,
        })?,
        // Same bytes as `MintMessageV3::Claim`.
        None => borsh::to_vec(&MintMessage::Claim {
            payer: params.payer,
            to: holding,
        })?,
    };

    let mut two_signer = true;
    let mut move_fee_paid: u128 = 0;
    let mut effective_payer = params.payer;
    // A minter's claim is paid and signed by the minter: never moved to the holding.
    let may_fall_back = holding != params.payer && state.price == 0 && state.minter.is_none();
    let mut refusal = String::new();

    if params.force_fallback && may_fall_back {
        move_fee_paid = fund_fallback_account(wallet, client, params.payer, holding).await?;
        effective_payer = holding;
        two_signer = false;
    } else {
        wallet.set_dry_run(true);
        let sim = wallet
            .send_pub_tx_paid_by(accounts.clone(), 0, bytes.clone(), Some(params.payer))
            .await;
        wallet.set_dry_run(false);

        match sim {
            Err(ExecutionFailureKind::DryRun(report)) => {
                let text = report.to_string();
                if text.contains("action REVERTS:") {
                    if params.allow_revert {
                        refusal = text;
                    } else if text.contains("insufficient print balance")
                        || text.contains("sold out")
                    {
                        bail!("All copies are taken.");
                    } else if text.contains("recipient already holds an NFT") {
                        bail!("That holding account already holds an NFT.");
                    } else if text.contains("recipient has no NFT holding") {
                        bail!("That account has not opened its holding for this collection yet.");
                    } else if text.contains("minter") {
                        bail!("Only this collection's minter can give out its copies.");
                    } else {
                        bail!("Claim refused in simulation: {text}");
                    }
                }
            }
            Err(e) if may_fall_back => {
                if let DryRunRefusal::Transport(why) = classify_dry_run_error(&e) {
                    bail!("{}", nothing_sent_words(&why));
                }
                move_fee_paid =
                    fund_fallback_account(wallet, client, params.payer, holding).await?;
                effective_payer = holding;
                two_signer = false;
            }
            Err(e) => bail!("Claim dry-run failed: {e}"),
            Ok(_) => bail!("Claim dry-run unexpectedly sent a transaction"),
        }
    }

    let payer_before = read_balance(wallet, effective_payer).await?;
    if !refusal.is_empty() {
        // Test only: put the refused claim on chain. It reverts and pays its fee.
        wallet.set_allow_revert(true);
        let sent = wallet
            .send_pub_tx_paid_by(accounts, 0, bytes, Some(effective_payer))
            .await;
        wallet.set_allow_revert(false);
        let hash = sent.map_err(|e| anyhow!("Claim send failed: {e}"))?;
        let (block, reverted) = finish_guarded_status(wallet, client, hash).await?;
        let fee_paid = read_balance(wallet, effective_payer)
            .await
            .map(|after| payer_before.saturating_sub(after).to_string())
            .unwrap_or_default();
        return Ok(CollectionClaimResult {
            tx: hash.to_string(),
            block,
            config: params.mint_config.to_string(),
            definition: state.definition.to_string(),
            holding: holding.to_string(),
            copy_number: 0,
            fee_paid,
            move_fee_paid: "0".to_owned(),
            two_signer,
            reverted,
            refusal,
        });
    }
    let hash = wallet
        .send_pub_tx_paid_by(accounts, 0, bytes, Some(effective_payer))
        .await
        .map_err(|e| anyhow!("Claim send failed: {e}"))?;
    let block = finish_guarded(wallet, client, hash).await?;
    // The claim landed (not reverted): from here a failed read must not turn it into an error
    // the app would retry with a second claim. The fee is then unknown ("") (0.7.1).
    let price_paid = if effective_payer == params.payer {
        state.price
    } else {
        0
    };
    let fee_paid = match read_balance(wallet, effective_payer).await {
        Ok(payer_after) => payer_before
            .saturating_sub(payer_after)
            .saturating_sub(price_paid)
            .to_string(),
        Err(e) => {
            eprintln!("warning: balance not readable after claim {hash}: {e}");
            String::new()
        }
    };

    match public_actor_state(wallet, holding, params.nft_program).await {
        Ok(hold_raw) => {
            let owns_copy = (!hold_raw.is_empty())
                .then(|| borsh::from_slice::<NftState>(&hold_raw).ok())
                .flatten()
                .is_some_and(|st| {
                    matches!(st, NftState::Copy(c) if c.definition_id == state.definition && c.owned)
                });
            if !owns_copy {
                bail!(
                    "Claim confirmed in block {block} but holding {holding} does not show the copy."
                );
            }
        }
        Err(e) => eprintln!("warning: holding {holding} not readable after claim {hash}: {e}"),
    }

    let copy_number = if record_copy {
        // v2: the number the program wrote in this same transaction; exact even when
        // other claims land in the same block.
        // If the record can't be read right now the claim still landed: report number 0 (the
        // app fills it in from the record later) rather than an error a retry would act on.
        match public_actor_state(wallet, copy_account, params.mint_program).await {
            Ok(raw) => copy_number_from_record(&raw, &cfg, &holding).unwrap_or(0),
            Err(e) => {
                eprintln!("warning: copy record {copy_account} not readable yet: {e}");
                0
            }
        }
    } else {
        match public_actor_state(wallet, params.mint_config, params.mint_program).await {
            Ok(raw) => MintStateV3::decode_any(&raw)
                .map(|s| s.minted)
                .unwrap_or_else(|| state.minted.saturating_add(1)),
            Err(e) => {
                eprintln!("warning: config {cfg} not readable after claim {hash}: {e}");
                0
            }
        }
    };

    Ok(CollectionClaimResult {
        tx: hash.to_string(),
        block,
        config: params.mint_config.to_string(),
        definition: state.definition.to_string(),
        holding: holding.to_string(),
        copy_number,
        fee_paid,
        move_fee_paid: move_fee_paid.to_string(),
        two_signer,
        reverted: false,
        refusal: String::new(),
    })
}

/// Whether this wallet holds the signing key of public account `account`.
fn holds_public_key(wallet: &GuardedWallet, account: AccountId) -> bool {
    wallet
        .storage()
        .key_chain()
        .public_account_ids()
        .any(|(id, _)| id == account)
}

// ---------------------------------------------------------------------------------------------
// Opening a holding (helper 0.3.1): a collection with a minter (mint v3) prints only into a
// holding its owner opened first, since the minter holds no key for it (Finisher NFTs).
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct HoldingOpenParams {
    pub nft_program: AccountId,
    /// The collection's NFT definition the holding is opened for.
    pub definition: AccountId,
    /// A public account of this wallet; `None` makes a fresh one.
    pub holding: Option<AccountId>,
    /// Pays the fee (the wallet's main public account).
    pub payer: AccountId,
    /// Helper 0.3.3 (`--no-simulate`): the send declares a pinned limit and fee cap instead of
    /// being simulated with RISC Zero's r0vm ([`pinned`]).
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HoldingOpenResult {
    pub holding: String,
    pub definition: String,
    /// True when this run opened it; false when it was open already (nothing sent).
    pub opened: bool,
    /// The holding already holds its copy (a print landed).
    pub owns_copy: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tx: String,
    pub block: u64,
    pub fee_paid: String,
    pub move_fee_paid: String,
    pub two_signer: bool,
}

/// What an account's state under the NFT program says about a holding of `definition`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldingState {
    /// No NFT state: it can be opened.
    Empty,
    /// An open holding of `definition` with nothing in it yet.
    Open,
    /// It holds its copy of `definition`.
    Owns,
    /// It holds something else (another collection's holding or copy, or unreadable state).
    Other,
}

pub fn holding_state(raw: &[u8], definition: &AccountId) -> HoldingState {
    if raw.is_empty() {
        return HoldingState::Empty;
    }
    match borsh::from_slice::<NftState>(raw) {
        Ok(NftState::Copy(c)) if c.definition_id == *definition && c.owned => HoldingState::Owns,
        Ok(NftState::Copy(c)) if c.definition_id == *definition => HoldingState::Open,
        _ => HoldingState::Other,
    }
}

/// Opens `params.holding` (or a fresh account) as an empty holding of `params.definition`
/// (`InitializeHolding`): the holding signs, `params.payer` pays (two signers), or, if the chain
/// won't take that, the holding is funded first and pays itself. An open holding is left as it is.
pub async fn open_holding(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: HoldingOpenParams,
) -> Result<HoldingOpenResult> {
    let holding = match params.holding {
        Some(id) => {
            if !holds_public_key(wallet, id) {
                bail!("This wallet has no key for account {id}, so it can't open it.");
            }
            id
        }
        None => ensure_fresh_public_account(wallet, Some(params.nft_program), None)
            .await?
            .account
            .parse::<AccountId>()?,
    };
    let done = |opened: bool, owns_copy: bool| HoldingOpenResult {
        holding: holding.to_string(),
        definition: params.definition.to_string(),
        opened,
        owns_copy,
        tx: String::new(),
        block: 0,
        fee_paid: "0".to_owned(),
        move_fee_paid: "0".to_owned(),
        two_signer: true,
    };
    let raw = public_actor_state(wallet, holding, params.nft_program)
        .await
        .map_err(|e| anyhow!("{}", nothing_sent_words(&e.to_string())))?;
    match holding_state(&raw, &params.definition) {
        HoldingState::Open => return Ok(done(false, false)),
        HoldingState::Owns => return Ok(done(false, true)),
        HoldingState::Other => {
            bail!("Account {holding} already holds another NFT, so it can't hold this one.")
        }
        HoldingState::Empty => {}
    }

    let accounts = vec![
        AccountIdentity::Public(holding).select_program_actor_state(params.nft_program),
        AccountIdentity::PublicNoSign(params.definition)
            .select_program_actor_state(params.nft_program)
            .without_authorization(),
    ];
    let bytes = holding_open_instruction(params.definition)?;

    let mut effective_payer = params.payer;
    let mut two_signer = true;
    let mut move_fee_paid: u128 = 0;
    if params.pinned {
        return open_holding_pinned(wallet, client, &params, holding, accounts, bytes).await;
    }
    wallet.set_dry_run(true);
    let sim = wallet
        .send_pub_tx_paid_by(accounts.clone(), 0, bytes.clone(), Some(params.payer))
        .await;
    wallet.set_dry_run(false);
    match sim {
        Err(ExecutionFailureKind::DryRun(report)) => {
            let text = report.to_string();
            if text.contains("action REVERTS:") {
                bail!("Opening the holding was refused in simulation: {text}");
            }
        }
        Err(e) => {
            if let DryRunRefusal::Transport(why) = classify_dry_run_error(&e) {
                bail!("{}", nothing_sent_words(&why));
            }
            move_fee_paid = fund_fallback_account(wallet, client, params.payer, holding).await?;
            effective_payer = holding;
            two_signer = false;
        }
        Ok(_) => bail!("Holding dry-run unexpectedly sent a transaction"),
    }

    let payer_before = read_balance(wallet, effective_payer).await?;
    let hash = wallet
        .send_pub_tx_paid_by(accounts, 0, bytes, Some(effective_payer))
        .await
        .map_err(|e| anyhow!("Opening the holding failed to send: {e}"))?;
    holding_opened(
        wallet,
        client,
        &params,
        holding,
        hash,
        (effective_payer, payer_before),
        move_fee_paid,
        two_signer,
    )
    .await
}

/// After an `InitializeHolding` went out: waits for its block, reads what it cost and checks on
/// chain that the holding is open.
#[allow(clippy::too_many_arguments)]
async fn holding_opened(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: &HoldingOpenParams,
    holding: AccountId,
    hash: HashType,
    (payer, payer_before): (AccountId, u128),
    move_fee_paid: u128,
    two_signer: bool,
) -> Result<HoldingOpenResult> {
    let block = finish_guarded(wallet, client, hash).await?;
    // It landed: a failed read now only leaves the fee unknown.
    let fee_paid = match read_balance(wallet, payer).await {
        Ok(after) => payer_before.saturating_sub(after).to_string(),
        Err(e) => {
            eprintln!("warning: balance not readable after holding open {hash}: {e}");
            String::new()
        }
    };
    match public_actor_state(wallet, holding, params.nft_program).await {
        Ok(after) if holding_state(&after, &params.definition) == HoldingState::Empty => {
            bail!("Opening the holding confirmed in block {block} but {holding} shows no holding.")
        }
        Ok(_) => {}
        Err(e) => eprintln!("warning: holding {holding} not readable after {hash}: {e}"),
    }
    Ok(HoldingOpenResult {
        holding: holding.to_string(),
        definition: params.definition.to_string(),
        opened: true,
        owns_copy: false,
        tx: hash.to_string(),
        block,
        fee_paid,
        move_fee_paid: move_fee_paid.to_string(),
        two_signer,
    })
}

/// [`open_holding`] with pinned fees (helper 0.3.3): no simulation. What it checked is checked
/// here before anything is sent: the holding is this wallet's and empty (read by the caller just
/// now), and the payer holds the send's reserve. The holding signs and the payer pays (two
/// signers). Only when the wallet won't build or sign that, before anything went out, is the
/// holding funded first to pay itself; never after a send.
async fn open_holding_pinned(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: &HoldingOpenParams,
    holding: AccountId,
    accounts: Vec<AccountMention>,
    bytes: Vec<u8>,
) -> Result<HoldingOpenResult> {
    if !holds_public_key(wallet, holding) {
        bail!("This wallet has no key for account {holding}, so it can't open it.");
    }
    let plan = PinnedPlan::read(wallet, client).await?;
    let send = PinnedSend::holding_open(bytes.len());
    let payer_before = plan.check_balance(wallet, params.payer, &[send]).await?;
    let tried = client.sends_tried();
    wallet.set_fee_params(plan.fee_params(client, &send).await);
    let sent = wallet
        .send_pub_tx_paid_by(accounts.clone(), 0, bytes.clone(), Some(params.payer))
        .await;
    wallet.set_fee_params(FeeParams::default());
    let err = match sent {
        Ok(hash) => {
            let paid_by = (params.payer, payer_before);
            return holding_opened(wallet, client, params, holding, hash, paid_by, 0, true).await;
        }
        Err(e) => e,
    };
    if client.sends_tried() != tried {
        // It reached the sequencer: it may land, so nothing else is sent for it.
        bail!("Opening the holding failed to send: {err}");
    }
    if let DryRunRefusal::Transport(why) = classify_dry_run_error(&err) {
        bail!("{}", nothing_sent_words(&why));
    }
    // The wallet refused to build or sign the two-signer send, and nothing went out: the
    // holding is funded (only what it lacks) and pays for itself. Both sends checked first.
    let have = read_balance(wallet, holding)
        .await
        .map_err(|e| anyhow!("{}", nothing_sent_words(&e.to_string())))?;
    let top_up = fallback_top_up(have);
    let own = PinnedSend::holding_open(bytes.len());
    if top_up > 0 {
        plan.check_balance(wallet, params.payer, &[PinnedSend::transfer(top_up)])
            .await?;
    }
    let after_top_up = have.saturating_add(top_up);
    let own_need = pinned::need(&[own], &plan.quote);
    if after_top_up < own_need {
        bail!(
            "{}",
            pinned::short_words(&holding.to_string(), after_top_up, own_need)
        );
    }
    let move_fee_paid = if top_up > 0 {
        let moved = move_public_funds_with(
            wallet,
            client,
            params.payer,
            holding,
            top_up,
            Some((&plan, PinnedSend::transfer(top_up))),
        )
        .await?;
        moved.fee_paid.parse::<u128>().unwrap_or(0)
    } else {
        0
    };
    let holding_before = read_balance(wallet, holding).await.unwrap_or(after_top_up);
    wallet.set_fee_params(plan.fee_params(client, &own).await);
    let sent = wallet
        .send_pub_tx_paid_by(accounts, 0, bytes, Some(holding))
        .await;
    wallet.set_fee_params(FeeParams::default());
    let hash = sent.map_err(|e| anyhow!("Opening the holding failed to send: {e}"))?;
    let paid_by = (holding, holding_before);
    holding_opened(
        wallet,
        client,
        params,
        holding,
        hash,
        paid_by,
        move_fee_paid,
        false,
    )
    .await
}

// ---------------------------------------------------------------------------------------------
// Measuring a game claim's public sends (helper 0.3.3, test only): the wallet's own simulation of
// each, dry runs only. Gives the cycles the pinned limits in `network.rs` were set from.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct MeasureParams {
    pub chunk_program: AccountId,
    pub nft_program: AccountId,
    /// Collections' NFT definitions to simulate `InitializeHolding` for.
    pub definitions: Vec<AccountId>,
    /// Run records to simulate storing (their piece and manifest).
    pub files: Vec<PathBuf>,
    /// Also simulate storing records of these many bytes that don't compress (the largest piece
    /// a run record can make is 256 KiB, stored as it is).
    pub raw_sizes: Vec<usize>,
    /// The wallet's main public account.
    pub payer: AccountId,
    /// Pay from a fresh account of this wallet, never stored, instead of `payer`.
    pub fresh_payer: bool,
}

/// What the wallet's simulation of one send said.
#[derive(Debug, Clone, Serialize)]
pub struct MeasuredSend {
    pub what: String,
    pub instruction_bytes: u64,
    /// The bytes it carries (a piece's data; 0 otherwise).
    pub data_bytes: u64,
    pub cycles: u64,
    pub wire_bytes: u64,
    pub declared_gas: u64,
    pub fee_at_head: String,
    pub reserve_at_head: String,
    pub base_fee_exec: u64,
    pub base_fee_stor: u64,
    /// Why the action would revert ("" when it wouldn't), or why it could not be simulated.
    pub revert: String,
    pub error: String,
}

/// `len` bytes that don't compress (xorshift), for measuring the largest pieces.
fn noise(len: usize) -> Vec<u8> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15 ^ len as u64;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        })
        .collect()
}

fn measured(
    what: &str,
    instruction_bytes: usize,
    data_bytes: usize,
    sim: std::result::Result<HashType, ExecutionFailureKind>,
) -> MeasuredSend {
    let mut m = MeasuredSend {
        what: what.to_owned(),
        instruction_bytes: instruction_bytes as u64,
        data_bytes: data_bytes as u64,
        cycles: 0,
        wire_bytes: 0,
        declared_gas: 0,
        fee_at_head: String::new(),
        reserve_at_head: String::new(),
        base_fee_exec: 0,
        base_fee_stor: 0,
        revert: String::new(),
        error: String::new(),
    };
    match sim {
        Err(ExecutionFailureKind::DryRun(report)) => {
            if let DryRunReport::Public {
                fee,
                quote,
                cycles,
                wire_bytes,
                fee_at_head,
                reserve_at_head,
                revert_reason,
                ..
            } = *report
            {
                m.cycles = cycles;
                m.wire_bytes = wire_bytes;
                m.declared_gas = fee.gas_limit;
                m.fee_at_head = fee_at_head.to_string();
                m.reserve_at_head = reserve_at_head.to_string();
                m.base_fee_exec = quote.base_fee_exec;
                m.base_fee_stor = quote.base_fee_stor;
                m.revert = revert_reason.unwrap_or_default();
            } else {
                m.error = "a private dry-run report".to_owned();
            }
        }
        Err(e) => m.error = e.to_string(),
        Ok(_) => m.error = "SENT (it should never be)".to_owned(),
    }
    m
}

/// Simulates every public send of a game claim and reports each (test only). Never sends: the
/// wallet is in dry-run mode, and the client refuses any transaction anyway.
pub async fn measure_claim_sends(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    p: MeasureParams,
) -> Result<serde_json::Value> {
    client.set_guard(Some(Box::new(|_: &LeeTransaction| {
        Err("measuring only: nothing is sent".to_owned())
    })));
    wallet.set_dry_run(true);
    let payer = if p.fresh_payer {
        wallet.create_new_account_public(None).0
    } else {
        p.payer
    };
    let balance = read_balance(wallet, payer).await.unwrap_or(0);
    let mut out: Vec<MeasuredSend> = Vec::new();
    let payer_chunk = AccountIdentity::Public(payer).select_program_actor_state(p.chunk_program);
    let mut records: Vec<(String, PackedPicture)> = Vec::new();
    for file in &p.files {
        records.push((file.display().to_string(), validate_and_pack_replay(file)?));
    }
    for &size in &p.raw_sizes {
        if size == 0 || size as u64 > MAX_REPLAY_BYTES {
            bail!("--raw-bytes must be 1 to {MAX_REPLAY_BYTES}");
        }
        let packed = pack_for_chunk(
            Path::new("replay.json"),
            "replay.json".to_owned(),
            REPLAY_MIME,
            &noise(size),
            0,
            0,
        )?;
        records.push((format!("{size} raw bytes"), packed));
    }
    for (name, packed) in &records {
        let bundle = &packed.prepared.bundle;
        for (i, data) in bundle.pieces.iter().enumerate() {
            let inst = lez_chunk_core::Instruction::Piece {
                root: bundle.root,
                index: u32::try_from(i)?,
                total: bundle.total,
                data: data.clone(),
            };
            let bytes = borsh::to_vec(&inst)?;
            let n = bytes.len();
            let sim = wallet
                .send_pub_tx_paid_by(vec![payer_chunk.clone()], 0, bytes, Some(payer))
                .await;
            out.push(measured(
                &format!("piece {i} of {name}"),
                n,
                data.len(),
                sim,
            ));
        }
        // The manifest, with the file's own name and with the longest name allowed.
        for filename in [packed.info.filename.clone(), "r".repeat(MAX_FILENAME)] {
            let manifest = packed
                .prepared
                .manifest(
                    packed.version,
                    filename.clone(),
                    packed.info.mime.clone(),
                    vec![[7u8; 32]; bundle.pieces.len()],
                )
                .map_err(|e| anyhow!("building ChunkTech manifest: {e}"))?;
            let bytes = borsh::to_vec(&lez_chunk_core::Instruction::Manifest(manifest))?;
            let n = bytes.len();
            let sim = wallet
                .send_pub_tx_paid_by(vec![payer_chunk.clone()], 0, bytes, Some(payer))
                .await;
            let what = format!("manifest of {name} (name {} bytes)", filename.len());
            out.push(measured(&what, n, 0, sim));
        }
    }
    for definition in &p.definitions {
        // A fresh holding of this wallet, only in memory: never stored, never funded.
        let holding = wallet.create_new_account_public(None).0;
        let accounts = vec![
            AccountIdentity::Public(holding).select_program_actor_state(p.nft_program),
            AccountIdentity::PublicNoSign(*definition)
                .select_program_actor_state(p.nft_program)
                .without_authorization(),
        ];
        let bytes = holding_open_instruction(*definition)?;
        let n = bytes.len();
        let sim = wallet
            .send_pub_tx_paid_by(accounts.clone(), 0, bytes.clone(), Some(payer))
            .await;
        out.push(measured(
            &format!("holding-open of {definition}, two signers"),
            n,
            0,
            sim,
        ));
        let sim = wallet
            .send_pub_tx_paid_by(accounts, 0, bytes, Some(holding))
            .await;
        out.push(measured(
            &format!("holding-open of {definition}, the holding pays"),
            n,
            0,
            sim,
        ));
        let sim = NativeTokenTransfer(wallet)
            .transfer(
                AccountIdentity::Public(payer),
                AccountIdentity::Public(holding),
                FALLBACK_NEW_ACCOUNT_FUNDING,
                CreditDelivery::Automatic,
            )
            .await
            .map(|(h, _)| h);
        out.push(measured("transfer to a fresh holding", 0, 0, sim));
    }
    wallet.set_dry_run(false);
    client.set_guard(None);
    Ok(serde_json::json!({
        "payer": payer.to_string(),
        "fresh_payer": p.fresh_payer,
        "payer_balance": balance.to_string(),
        "headroom_blocks": wallet.config().fee_headroom_blocks,
        "sends": out,
    }))
}

/// The copy number in a copy record of any mint version, if the record is for this collection and holding.
pub fn copy_number_from_record(raw: &[u8], config: &AccountId, holding: &AccountId) -> Option<u64> {
    let rec = CopyRecordV2::decode_any(raw)?;
    (rec.config == *config && rec.holding == *holding && rec.number > 0).then_some(rec.number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_sequencer_that_never_answers_is_given_up_on() {
        // 0.7.2: a helper hung 15 minutes on a sequencer connection that never answered. Every
        // client the helper builds has a connect and a per-call limit (here a short one, against
        // a listener that accepts and stays silent).
        assert_eq!(RPC_REQUEST_TIMEOUT, Duration::from_secs(60));
        assert_eq!(RPC_CONNECT_TIMEOUT, Duration::from_secs(10));
        assert!(sequencer_client("not a url").is_err());
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", silent.local_addr().unwrap());
        let held = std::thread::spawn(move || {
            let conn = silent.accept();
            std::thread::sleep(Duration::from_secs(3));
            drop(conn);
        });
        let rpc = sequencer_client_within(&url, Duration::from_secs(1), Duration::from_millis(300))
            .unwrap();
        let started = std::time::Instant::now();
        let hash = HashType([7u8; 32]);
        let res = tokio::time::timeout(Duration::from_secs(10), rpc.get_transaction(hash)).await;
        assert!(matches!(res, Ok(Err(_))), "the call itself gives up");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        held.join().unwrap();
    }

    fn id32(hex: &str) -> AccountId {
        AccountId::new(gate_verify::unhex32(hex).unwrap())
    }

    fn b58id(text: &str) -> AccountId {
        text.parse().unwrap()
    }

    /// The off-chain context and binding the helper writes match every off-chain derivation in
    /// vectors/gate-vectors.json (the vectors the JS verifier and gate_verify are checked with).
    #[test]
    fn offchain_context_and_binding_match_the_gate_vectors() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../../vectors/gate-vectors.json")).unwrap();
        let mut seen = 0;
        for d in v["derivations"].as_array().unwrap() {
            if !d["name"].as_str().unwrap().starts_with("offchain") {
                continue;
            }
            let text = |k: &str| d[k].as_str().unwrap().to_owned();
            let caller = String::from_utf8(unhex_exact(&text("caller_identity")).unwrap()).unwrap();
            let purpose = String::from_utf8(unhex_exact(&text("purpose")).unwrap()).unwrap();
            let zone = gate_verify::unhex32(&text("zone_id")).unwrap();
            let nonce = gate_verify::unhex32(&text("app_nonce")).unwrap();
            let ctx = offchain_context(&zone, &id32(&text("gate")), &caller, &purpose, &nonce);
            assert_eq!(gate_verify::hex(&ctx), text("context"), "{}", text("name"));
            let bind = proof_binding(
                &id32(&text("nft_program")),
                &id32(&text("collection")),
                &ctx,
            );
            assert_eq!(gate_verify::hex(&bind), text("binding"), "{}", text("name"));
            seen += 1;
        }
        assert_eq!(seen, 2, "both off-chain vectors");
    }

    /// Fixed testnet inputs, the same as sdk/gate/test/wallet-binding.test.mjs: the binding the
    /// helper writes for an app is the one the app's JS verifier rebuilds. A purpose with edge
    /// spaces and a leading '-' is bound as given; another app's name gives another binding.
    #[test]
    fn offchain_binding_matches_the_js_verifier_for_fixed_testnet_inputs() {
        let zone = gate_verify::unhex32(
            "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb",
        )
        .unwrap();
        let gate = b58id("2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je");
        let nft = b58id("DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w");
        let col = b58id("BbxXG4eshE44L9CyyRfvGp9Cf8RucgEMoaNBWgDJk4mb");
        let nonce = gate_verify::unhex32(
            "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0",
        )
        .unwrap();
        for (app, purpose, context, binding) in [
            (
                "my_club_ui",
                "Open the members' lounge",
                "7e80cd83b35827627f96954b27ea733893ff1bbe02dc26853bb3ead81f028920",
                "b6c855b0809a3589f25b09f825952bec1361f144c46bff5b1fd276e71931154d",
            ),
            (
                "my_club_ui",
                "  -Open the lounge, \u{fc}n\u{ef}code \u{2713} ",
                "64c8aa775f7081cd045a22c30d843ccac2b7cb4c613700eb8b3d269f6059261e",
                "7e2d78ab7e6d1a3d5159884c9a92b05b31abdec98e699a29141ec97b2368a967",
            ),
            (
                "other_ui",
                "Open the members' lounge",
                "0d0128b06c5af9b4e85ccaa9c7a19b045a4c6a7987c2f57837126d11b1b7a822",
                "0fe9a5f68ccd79f1a90f249a28b4306f791d78f920b0036cd4e73107617e865c",
            ),
        ] {
            let ctx = offchain_context(&zone, &gate, app, purpose, &nonce);
            assert_eq!(gate_verify::hex(&ctx), context, "{app} {purpose:?}");
            assert_eq!(gate_verify::hex(&proof_binding(&nft, &col, &ctx)), binding);
        }
        // Trimming the purpose would bind something else.
        let trimmed = offchain_context(
            &zone,
            &gate,
            "my_club_ui",
            "-Open the lounge, \u{fc}n\u{ef}code \u{2713}",
            &nonce,
        );
        assert_ne!(
            gate_verify::hex(&trimmed),
            "64c8aa775f7081cd045a22c30d843ccac2b7cb4c613700eb8b3d269f6059261e"
        );
    }

    #[test]
    fn unhex_exact_takes_only_plain_even_hex() {
        assert_eq!(unhex_exact("").unwrap(), Vec::<u8>::new());
        assert_eq!(unhex_exact("00ff2d").unwrap(), vec![0, 255, 45]);
        assert_eq!(unhex_exact("ABcd").unwrap(), vec![0xab, 0xcd]);
        for bad in ["0", " 00", "00 ", "0x00", "zz", "\u{e9}\u{e9}"] {
            assert!(unhex_exact(bad).is_err(), "{bad:?}");
        }
    }

    fn temp(label: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "pio-client-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Finding 27: one run per wallet folder across processes. A lock held elsewhere (another
    /// process; here a second open of the file) makes the run give up with WalletBusy.
    #[test]
    fn a_wallet_folder_held_by_another_run_is_refused_as_busy() {
        let dir = temp("lock");
        let other = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(WALLET_LOCK_FILE))
            .unwrap();
        other.lock().unwrap();
        let err = lock_wallet_dir(&dir, Duration::from_millis(300)).unwrap_err();
        assert!(err.downcast_ref::<WalletBusy>().is_some(), "{err:#}");
        assert!(err.to_string().starts_with("WALLET_BUSY"), "{err}");
        drop(other);
        lock_wallet_dir(&dir, Duration::from_millis(300)).unwrap();
        // A second open in the same run is fine; another run now finds it held.
        lock_wallet_dir(&dir, Duration::ZERO).unwrap();
        let probe = std::fs::File::open(dir.join(WALLET_LOCK_FILE)).unwrap();
        assert!(matches!(
            probe.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
    }

    /// Finding 29: the hash is in the progress file before the send goes out, so a lost reply
    /// leaves something for Resume to check on chain.
    #[test]
    fn a_send_is_saved_in_the_progress_file_before_it_goes_out() {
        let dir = temp("progress");
        let path = dir.join("p.json");
        let mut p = ChunkUploadProgress::load(&path, "root1");
        p.piece_txs.insert(0, "aa".repeat(32));
        p.save(&path).unwrap();
        let h = HashType([7; 32]);
        mark_sending(&path, "root1", SentMark::Piece(1), &h).unwrap();
        let got = ChunkUploadProgress::load(&path, "root1");
        assert_eq!(got.sent_piece, Some((1, h.to_string())));
        assert_eq!(
            got.piece_txs.get(&0),
            Some(&"aa".repeat(32)),
            "earlier pieces kept"
        );
        let m = HashType([8; 32]);
        sending_hook(&path, "root1", SentMark::Manifest)(&m);
        assert_eq!(
            ChunkUploadProgress::load(&path, "root1").manifest_tx,
            Some(m.to_string())
        );
    }

    /// Finding 24: a landed transaction whose block can't be read ends as NOT_SEEN_YET with its
    /// hash, never a plain error; a read that recovers returns the block.
    #[tokio::test]
    async fn a_landed_tx_whose_block_cant_be_read_is_not_seen_yet_not_failed() {
        let hash = HashType([9; 32]);
        let mut n = 0;
        let err = read_landed_block::<u8, String, _, _>(
            || {
                n += 1;
                std::future::ready(Err("502 Bad Gateway".to_owned()))
            },
            hash,
            12,
            3,
            Duration::ZERO,
        )
        .await
        .unwrap_err();
        assert_eq!(n, 3);
        let ns = wait::find_not_seen_yet(&err).expect("NOT_SEEN_YET");
        assert_eq!(ns.hash.to_string(), hash.to_string());
        let mut m = 0;
        let ok = read_landed_block::<u8, String, _, _>(
            || {
                m += 1;
                std::future::ready(if m < 2 { Ok(None) } else { Ok(Some(5u8)) })
            },
            hash,
            12,
            3,
            Duration::ZERO,
        )
        .await
        .unwrap();
        assert_eq!(ok, 5);
    }

    /// Finding 26: a read failure in the dry run is "nothing was sent", never a reason to move
    /// 3,000,000 to a fresh account; and a funded account is only topped up.
    #[test]
    fn only_a_build_refusal_may_fund_a_fresh_account_and_only_by_what_it_lacks() {
        let rpc = ExecutionFailureKind::SequencerError(anyhow!("timeout"));
        assert!(matches!(
            classify_dry_run_error(&rpc),
            DryRunRefusal::Transport(_)
        ));
        let client = ExecutionFailureKind::SequencerClientError("502".to_owned());
        assert!(matches!(
            classify_dry_run_error(&client),
            DryRunRefusal::Transport(_)
        ));
        assert_eq!(
            classify_dry_run_error(&ExecutionFailureKind::InsufficientFundsError),
            DryRunRefusal::MayNeedFunding
        );
        let build = ExecutionFailureKind::TransactionBuildError(
            lee::error::LeeError::InvalidInput("Signer X fails authentication".to_owned()),
        );
        assert_eq!(
            classify_dry_run_error(&build),
            DryRunRefusal::MayNeedFunding
        );
        assert!(nothing_sent_words("timeout").starts_with("Nothing was sent"));
        assert_eq!(fallback_top_up(0), FALLBACK_NEW_ACCOUNT_FUNDING);
        assert_eq!(fallback_top_up(2_000_000), 1_000_000);
        assert_eq!(fallback_top_up(FALLBACK_NEW_ACCOUNT_FUNDING), 0);
        assert_eq!(fallback_top_up(u128::MAX), 0);
    }

    #[test]
    fn copy_pda_matches_the_app_core_vector() {
        // Same vector as the app core's `copy_pda_vector_matches_mint_core` test.
        let mint = AccountId::new([0x11; 32]);
        let cfg = AccountId::new([0x22; 32]);
        let hold = AccountId::new([0x33; 32]);
        assert_eq!(
            mint_core::copy_pda(&mint, &cfg, &hold).to_string(),
            "8RdrfSJRAs1gSrExweuqAAZNyiYP96UmDXf1vzomLDBC"
        );
    }

    #[test]
    fn an_entry_declares_the_next_eight_numbers_within_the_cap() {
        let numbers = |total, cap| possible_entry_numbers(total, cap).unwrap();
        assert_eq!(numbers(14, 1111), 15..=22);
        assert_eq!(numbers(1108, 1111), 1109..=1111);
        assert_eq!(numbers(1111, 1111), 1112..=1112);
        assert!(possible_entry_numbers(u64::MAX, 1111).is_err());
    }

    #[tokio::test]
    async fn a_failed_room_read_is_an_error_never_not_entered() {
        let (room, me, other) = (
            AccountId::new([9; 32]),
            AccountId::new([1; 32]),
            AccountId::new([2; 32]),
        );
        let entry = |number, actor| EntryRecord {
            version: 1,
            number,
            actor,
            slot: [7; 32],
            block_time_ms: 5,
            block_id: 6,
            message: "hi".to_owned(),
            username: String::new(),
        };
        let state = RoomState {
            version: 1,
            total: 3,
            cap: 1111,
            first_line: 100,
            gate: other,
            gate_image_id: [0; 32],
            nft_program: other,
            collection: other,
            submission_id: [0; 32],
            zone_id: [0; 32],
        };
        let (state_pda, marker_pda) = (room_state_pda(&room), actor_marker_pda(&room, &me));
        let chain = std::collections::HashMap::from([
            (state_pda, borsh::to_vec(&state).unwrap()),
            (marker_pda, vec![1]),
            (
                entry_pda(&room, 1),
                borsh::to_vec(&entry(1, other)).unwrap(),
            ),
            (entry_pda(&room, 2), borsh::to_vec(&entry(2, me)).unwrap()),
            (
                entry_pda(&room, 3),
                borsh::to_vec(&entry(3, other)).unwrap(),
            ),
        ]);
        let summary = async |actor, down: Option<AccountId>| {
            let read = async |pda| match down {
                Some(d) if d == pda => bail!("connection refused"),
                _ => Ok(chain.get(&pda).cloned().unwrap_or_default()),
            };
            read_room_summary(read, room, actor).await
        };

        let ok = summary(me, None).await.unwrap();
        assert_eq!((ok.entered, ok.entry_number, ok.total), (true, Some(2), 3));
        for down in [state_pda, marker_pda, entry_pda(&room, 2)] {
            assert!(summary(me, Some(down)).await.is_err(), "{down}");
        }
        // Someone else's entry can't be read: mine is still found.
        let ok = summary(me, Some(entry_pda(&room, 1))).await.unwrap();
        assert_eq!(ok.entry_number, Some(2));
        // Read and really absent: not entered.
        let newcomer = summary(AccountId::new([3; 32]), None).await.unwrap();
        assert!(newcomer.initialized && !newcomer.entered);
    }

    #[tokio::test]
    async fn a_status_without_the_network_is_an_error_never_zeros() {
        let dir = std::env::temp_dir().join(format!("pioneers-status-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Nothing listens on port 9.
        let sequencer = "http://127.0.0.1:9";
        // A wallet made earlier, while the network was there.
        let (mut wallet, _, created) = open_guarded_wallet(sequencer, &dir, "test", true).unwrap();
        add_app_accounts(&mut wallet, created).unwrap();
        // Its accounts are still known without the network.
        assert!(
            !ensure_app_wallet(sequencer, &dir, "test")
                .await
                .unwrap()
                .created
        );
        let err = read_app_status(&mut wallet, None, None, None)
            .await
            .unwrap_err();
        let words = format!("{err:#}");
        assert!(words.starts_with(STATUS_UNREACHABLE), "{words}");
        assert!(words.contains("refused"), "{words}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 0.9.1: a wallet saved without the tip started at block 0 and had the whole chain to read.
    #[tokio::test]
    async fn a_new_wallet_is_not_saved_until_the_network_says_where_the_chain_is() {
        let dir = std::env::temp_dir().join(format!("pioneers-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for _ in 0..2 {
            let err = ensure_app_wallet("http://127.0.0.1:9", &dir, "test")
                .await
                .err()
                .expect("no wallet without the network");
            let words = format!("{err:#}");
            assert!(words.starts_with(STATUS_UNREACHABLE), "{words}");
            assert!(!wallet_paths(&dir).1.exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_record_with_this_actor_and_slot_is_ours() {
        let (me, other) = (AccountId::new([1; 32]), AccountId::new([2; 32]));
        let entry = EntryRecord {
            version: 1,
            number: 15,
            actor: other,
            slot: [7; 32],
            block_time_ms: 0,
            block_id: 0,
            message: String::new(),
            username: String::new(),
        };
        assert!(is_entry_of(&entry, &other, &[7; 32]));
        assert!(!is_entry_of(&entry, &me, &[7; 32]));
        assert!(!is_entry_of(&entry, &other, &[8; 32]));
    }

    #[test]
    fn a_proof_not_seen_yet_still_tells_its_slot() {
        let proof = SentProof {
            slot: "51".repeat(32),
            slot_pda: "Slot".to_owned(),
            not_before: 1_000,
            expires_at: 3_601_000,
            binding: "b1".repeat(32),
        };
        let not_seen = wait::NotSeenYet {
            hash: HashType([0xab; 32]),
            last_rpc_error: None,
        };
        let err = anyhow::Error::from(not_seen.clone()).context(proof.clone());
        assert!(wait::find_not_seen_yet(&err).is_some());
        let line = sent_proof_line(&err).unwrap();
        let json = line.strip_prefix("SENT_PROOF ").unwrap();
        assert_eq!(serde_json::from_str::<SentProof>(json).unwrap(), proof);
        assert_eq!(sent_proof_line(&anyhow::Error::from(not_seen)), None);
    }

    /// 0.4.0: the line written just before a proof is sent carries its slot, slot account,
    /// window and binding as one JSON object on one line, as the app reads it.
    #[test]
    fn the_line_before_a_proof_is_sent_tells_its_slot_window_and_binding() {
        let proof = SentProof {
            slot: "51".repeat(32),
            slot_pda: "Slot".to_owned(),
            not_before: 1_200_000,
            expires_at: 4_800_000,
            binding: "b1".repeat(32),
        };
        let line = sending_proof_line(&proof);
        assert!(!line.contains('\n'), "{line}");
        let json = line.strip_prefix("SENDING_PROOF ").unwrap();
        assert_eq!(serde_json::from_str::<SentProof>(json).unwrap(), proof);
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        for key in ["slot", "slot_pda", "not_before", "expires_at", "binding"] {
            assert!(v.get(key).is_some(), "{key}: {v}");
        }
        // Not the send mark the app counts sends by.
        assert!(!line.starts_with(crate::guard::SENDING_MARK));
    }

    #[test]
    fn art_list_text_is_checked_before_upload() {
        let cid = "cid://zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9RLDMspf56r2zK3nN5";
        let good = format!("{ART_LIST_MAGIC}\n{cid}\n{cid}\n");
        assert_eq!(check_art_list_text(good.as_bytes()).unwrap(), 2);
        let crlf = format!("{ART_LIST_MAGIC}\r\n{cid}\r\n");
        assert_eq!(check_art_list_text(crlf.as_bytes()).unwrap(), 1);
        assert!(check_art_list_text(format!("not-a-list\n{cid}\n").as_bytes()).is_err());
        assert!(
            check_art_list_text(format!("{ART_LIST_MAGIC}\n{cid}\n\n{cid}\n").as_bytes()).is_err()
        );
        assert!(check_art_list_text(format!("{ART_LIST_MAGIC}\nhttps://x\n").as_bytes()).is_err());
        assert!(check_art_list_text(format!("{ART_LIST_MAGIC}\n").as_bytes()).is_err());
        assert!(check_art_list_text(&[0xff, 0xfe]).is_err());

        let dir = std::env::temp_dir().join(format!("pio-artlist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("list.txt");
        std::fs::write(&path, good.as_bytes()).unwrap();
        let packed = validate_and_pack_art_list(&path).unwrap();
        assert_eq!(packed.info.mime, ART_LIST_MIME);
        assert_eq!(packed.info.original_size, good.len() as u64);
        std::fs::write(&path, vec![b'a'; (MAX_ART_LIST_BYTES + 1) as usize]).unwrap();
        assert!(validate_and_pack_art_list(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replay_text_is_checked_before_upload() {
        let good = r#"{"format":"lns-game-replay/1","game_id":"fe1ceb2d5b6231c208f69ac7aabaf102","root":"zR","steps":3,"runs":[[2,3]]}"#;
        assert_eq!(
            check_replay_text(good.as_bytes()).unwrap(),
            "fe1ceb2d5b6231c208f69ac7aabaf102"
        );
        // Wrong format, no or bad game id, not an object, not JSON, not text, empty, too long.
        for bad in [
            r#"{"format":"lns-game-replay/2","game_id":"fe1ceb2d5b6231c208f69ac7aabaf102"}"#,
            r#"{"format":"lns-game-replay/1"}"#,
            r#"{"format":"lns-game-replay/1","game_id":"FE1CEB2D5B6231C208F69AC7AABAF102"}"#,
            r#"{"format":"lns-game-replay/1","game_id":"fe1ceb2d"}"#,
            r#"["lns-game-replay/1"]"#,
            "not json",
            "",
        ] {
            assert!(check_replay_text(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(check_replay_text(&[0xff, 0xfe]).is_err());
        let long = format!(
            r#"{{"format":"lns-game-replay/1","game_id":"fe1ceb2d5b6231c208f69ac7aabaf102","pad":"{}"}}"#,
            "a".repeat(MAX_REPLAY_BYTES as usize)
        );
        assert!(check_replay_text(long.as_bytes()).is_err());

        let dir = temp("replay");
        let path = dir.join("replay.json");
        std::fs::write(&path, good.as_bytes()).unwrap();
        let packed = validate_and_pack_replay(&path).unwrap();
        assert_eq!(packed.info.mime, REPLAY_MIME);
        assert_eq!(packed.info.original_size, good.len() as u64);
        std::fs::write(&path, b"{}").unwrap();
        assert!(validate_and_pack_replay(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn holding_state_tells_empty_open_owned_and_other_apart() {
        let def = AccountId::new([7; 32]);
        let other = AccountId::new([8; 32]);
        let copy = |d: AccountId, owned: bool| {
            borsh::to_vec(&NftState::Copy(nft_core::NftCopy {
                definition_id: d,
                owned,
            }))
            .unwrap()
        };
        assert_eq!(holding_state(&[], &def), HoldingState::Empty);
        assert_eq!(holding_state(&copy(def, false), &def), HoldingState::Open);
        assert_eq!(holding_state(&copy(def, true), &def), HoldingState::Owns);
        assert_eq!(
            holding_state(&copy(other, false), &def),
            HoldingState::Other
        );
        assert_eq!(holding_state(&copy(other, true), &def), HoldingState::Other);
        assert_eq!(holding_state(&[9, 9, 9], &def), HoldingState::Other);
    }

    #[test]
    fn upload_progress_is_kept_only_for_the_same_file() {
        let dir = std::env::temp_dir().join(format!("chunk-progress-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("picture-00001.json");
        let _ = std::fs::remove_file(&path);
        let fresh = ChunkUploadProgress::load(&path, "aa");
        assert_eq!(fresh.root, "aa");
        assert!(
            fresh.piece_txs.is_empty() && fresh.sent_piece.is_none() && fresh.manifest_tx.is_none()
        );

        let mut p = fresh.clone();
        p.piece_txs.insert(0, "11".repeat(32));
        p.sent_piece = Some((1, "22".repeat(32)));
        p.manifest_tx = Some("33".repeat(32));
        p.save(&path).unwrap();
        assert_eq!(ChunkUploadProgress::load(&path, "aa"), p);
        // Other bytes (another bundle root): start over, never reuse another file's pieces.
        let other = ChunkUploadProgress::load(&path, "bb");
        assert_eq!(other.root, "bb");
        assert!(other.piece_txs.is_empty() && other.manifest_tx.is_none());
        // A damaged file reads as fresh.
        std::fs::write(&path, b"{not json").unwrap();
        assert!(ChunkUploadProgress::load(&path, "aa").piece_txs.is_empty());
        assert!(parse_tx_hash(&"ab".repeat(32)).is_ok());
        assert!(parse_tx_hash("xyz").is_err());
        // What the upload saves (a hash's Display) reads back as the same hash.
        let h = HashType([0xab; 32]);
        assert_eq!(parse_tx_hash(&h.to_string()).unwrap(), h);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_record_gives_the_number_only_for_its_own_collection_and_holding() {
        let cfg = AccountId::new([1; 32]);
        let hold = AccountId::new([2; 32]);
        let other = AccountId::new([3; 32]);
        let raw = mint_core::CopyRecord {
            version: mint_core::COPY_RECORD_VERSION,
            config: cfg,
            holding: hold,
            number: 7,
        }
        .encode();
        assert_eq!(copy_number_from_record(&raw, &cfg, &hold), Some(7));
        assert_eq!(copy_number_from_record(&raw, &other, &hold), None);
        assert_eq!(copy_number_from_record(&raw, &cfg, &other), None);
        assert_eq!(copy_number_from_record(&[], &cfg, &hold), None);
        assert_eq!(
            copy_number_from_record(&raw[..raw.len() - 1], &cfg, &hold),
            None
        );
    }

    #[test]
    fn claim_refusal_reasons_translate_plainly() {
        assert_eq!(
            parse_closed_claim_reason("action REVERTS: Guest panicked: insufficient print balance")
                .as_deref(),
            Some("All 11,111 Logos Pioneers are claimed.")
        );
        assert_eq!(
            parse_closed_claim_reason("sold out").as_deref(),
            Some("All 11,111 Logos Pioneers are claimed.")
        );
        assert!(parse_closed_claim_reason("recipient already holds an NFT")
            .unwrap()
            .contains("already hold"));
        assert!(parse_closed_claim_reason("some other error").is_none());
    }

    #[test]
    fn prover_status_detects_executable_r0vm_sibling() {
        let dir = std::env::temp_dir().join(format!("pioneers-prover-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let helper = dir.join("pioneers");
        let r0vm = dir.join("r0vm");
        std::fs::write(&helper, "#!/bin/sh\necho ok\n").unwrap();
        std::fs::write(&r0vm, "#!/bin/sh\necho 'r0vm 3.1.0'\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::set_permissions(&r0vm, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let st = prover_status(Some(&helper));
        assert!(st.has_prover);
        assert_eq!(st.r0vm_version.as_deref(), Some("r0vm 3.1.0"));
        assert!(st.problem.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An r0vm counts only when `--version` exits 0 with an r0vm 3.1.0 line: a stub that
    /// exits 1 (even after printing the version) or says something else is no prover.
    #[test]
    fn prover_status_needs_a_clean_r0vm_3_1_0_answer() {
        if std::env::var_os("RISC0_SERVER_PATH").is_some()
            || std::env::var("RISC0_DEV_MODE").as_deref() == Ok("1")
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pioneers-prover-stub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let helper = dir.join("pioneers");
        std::fs::write(&helper, "#!/bin/sh\necho ok\n").unwrap();
        let r0vm = dir.join("r0vm");
        let run = |script: &str| {
            let _ = std::fs::remove_file(&r0vm);
            std::fs::write(&r0vm, script).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&r0vm, std::fs::Permissions::from_mode(0o755)).unwrap();
                std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            prover_status(Some(&helper))
        };
        for bad in [
            "#!/bin/sh\necho 'r0vm 3.1.0'\nexit 1\n",
            "#!/bin/sh\nexit 1\n",
            "#!/bin/sh\necho anything\n",
            "#!/bin/sh\necho 'cargo 3.1.0'\n",
            "#!/bin/sh\necho 'r0vm 3.0.2'\n",
        ] {
            let st = run(bad);
            assert!(!st.has_prover, "{bad}");
            assert!(st.problem.is_some(), "{bad}");
        }
        assert!(run("#!/bin/sh\necho 'r0vm 3.1.0'\nexit 1\n")
            .problem
            .unwrap()
            .contains("didn't answer --version"));
        for good in ["r0vm 3.1.0", "risc0-r0vm 3.1.0", "3.1.0"] {
            let st = run(&format!("#!/bin/sh\necho '{good}'\n"));
            assert!(st.has_prover && st.problem.is_none(), "{good}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wallet_paths_are_under_home_dir() {
        let (cfg, store) = wallet_paths(Path::new("/tmp/pioneers-home"));
        assert_eq!(cfg, PathBuf::from("/tmp/pioneers-home/wallet_config.json"));
        assert_eq!(store, PathBuf::from("/tmp/pioneers-home/storage.json"));
    }

    fn make_test_png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, width, height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            let mut data = vec![0u8; (width * height * 4) as usize];
            for (i, b) in data.iter_mut().enumerate() {
                *b = ((i * 37) & 0xff) as u8;
            }
            writer.write_image_data(&data).unwrap();
        }
        out
    }

    /// Incompressible pixels (xorshift noise), so stored size ~= width * height * 4.
    fn make_noise_png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, width, height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            let mut x: u32 = 0x9E37_79B9;
            let data: Vec<u8> = (0..width * height * 4)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    (x & 0xff) as u8
                })
                .collect();
            writer.write_image_data(&data).unwrap();
        }
        out
    }

    #[test]
    fn image_validation_rejects_svg_and_oversized_dimensions() {
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg'/>";
        assert_eq!(image_kind(svg), None);
        assert_eq!(image_kind(b"<html><body>hi</body></html>"), None);
        assert!(validate_image_bytes(b"<svg/>").is_err());

        let ok_png = make_test_png(32, 32);
        let (mime, w, h) = validate_image_bytes(&ok_png).unwrap();
        assert_eq!((mime, w, h), ("image/png", 32, 32));

        // Up to 2048 px a side is accepted; one more is refused.
        let wide_png = make_test_png(2048, 4);
        assert_eq!(validate_image_bytes(&wide_png).unwrap().1, 2048);
        let big_png = make_test_png(2049, 4);
        assert!(validate_image_bytes(&big_png).is_err());
    }

    #[test]
    fn validate_and_pack_picture_enforces_1mib_limit_and_packs_v2() {
        let dir = std::env::temp_dir().join(format!("pioneers-pic-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let p = dir.join("small.png");
        std::fs::write(&p, make_test_png(64, 64)).unwrap();
        let packed = validate_and_pack_picture(&p).unwrap();
        assert_eq!(packed.info.mime, "image/png");
        assert_eq!((packed.info.width, packed.info.height), (64, 64));
        assert!(packed.info.stored_size <= MAX_COLLECTION_IMAGE_STORED_BYTES);
        assert_eq!(packed.info.pieces, 1);

        // Over 256 KiB but under 1 MiB stored (noise PNG, ~400 KB): accepted now.
        let mid = dir.join("mid.png");
        std::fs::write(&mid, make_noise_png(330, 330)).unwrap();
        let packed_mid = validate_and_pack_picture(&mid).unwrap();
        assert!(packed_mid.info.stored_size > 256 * 1024);
        assert!(packed_mid.info.stored_size <= MAX_COLLECTION_IMAGE_STORED_BYTES);
        // Over 1 MiB stored (noise PNG, ~1.4 MB): refused with the size.
        let huge = dir.join("huge.png");
        std::fs::write(&huge, make_noise_png(600, 600)).unwrap();
        let err = match validate_and_pack_picture(&huge) {
            Ok(_) => panic!("a 1.4 MB stored picture must be refused"),
            Err(e) => e.to_string(),
        };
        assert!(err.contains("over the 1 MiB"), "{err}");

        assert!(validate_collection_name("My Collection").is_ok());
        assert!(validate_collection_name("   ").is_err());
        assert!(validate_collection_name("bad\nname").is_err());
        assert!(validate_collection_name(&"a".repeat(65)).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
