// SPDX-License-Identifier: MIT OR Apache-2.0
//! `pioneers-cli`: Logos Pioneers client for the mint and room programs on LEZ v0.4.1.
//!
//! Uses stock LEZ v0.4.1 `wallet::WalletCore` and shares `network.rs` profiles and `wait.rs`
//! post-submission inclusion polling (`NOT_SEEN_YET` exit code 3 on slow transactions, never
//! reporting a sent transaction as failed).

use pioneers_client::{network, ops, wait};

use std::collections::BTreeSet;
use std::time::Duration;

use anyhow::{anyhow, bail, Context as _, Result};
use clap::{Parser, Subcommand};
use common::{transaction::LeeTransaction, HashType};
use lee::privacy_preserving_transaction::circuit::{Dependency, ProgramCatalog, ProgramKind};
use lee_core::{
    account::{AccountId, Actor},
    native_token::NATIVE_TOKEN_PROGRAM_ID,
    program::PdaSeed,
};
use mint_core::{
    config_pda, config_seed, definition_pda, definition_seed, master_pda, master_seed,
    nft_wire::{MetadataStandard, NftMetadata},
    MintMessage, MintState, DEFAULT_PIONEERS_SUPPLY, PIONEERS_ART_URI,
};
use network::NetworkProfile;
use nft_core::NftState;
use room_core::{
    actor_marker_pda, actor_marker_seed,
    clock_wire::{clock_program_id, CLOCK_PROGRAM_ACCOUNT_ID},
    entry_pda, entry_seed, room_state_pda, room_state_seed, slot_marker_pda, slot_marker_seed,
    username_marker_pda, username_marker_seed, validate_label, validate_message, validate_username,
    EntryRecord, RoomMessage, RoomState, UsernameMarker,
};
use wallet::{
    account::{AccountIdWithPrivacy, Label},
    config::{SequencerConnectionData, WalletConfigOverrides},
    utils::{fetch_config_path, fetch_persistent_storage_path, read_password},
    AccountIdentity, AccountMention, AsyncDelivery, ExecutionFailureKind, WalletCore,
    WalletSequencerClient as _,
};

type Wallet = WalletCore<jsonrpsee::http_client::HttpClient>;

#[derive(Parser)]
#[command(
    name = "pioneers-cli",
    version,
    about = "Logos Pioneers mint and room client on LEZ v0.4.1"
)]
struct Cli {
    /// Network profile (`lez-testnet` default, `local` for loopback-only testing, or a JSON profile path).
    #[arg(long, env = "GATE_NETWORK", default_value = network::DEFAULT_NETWORK)]
    network: String,
    /// Optional sequencer RPC URL override (subject to the profile's loopback_only rule).
    #[arg(long, env = "GATE_CLI_SEQUENCER")]
    sequencer: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Mint program commands (`pdas`, `init`, `claim`, `state`, `receive-pending`).
    Mint {
        #[command(subcommand)]
        cmd: MintCommand,
    },
    /// Room program commands (`pdas`, `init`, `enter`, `state`, `entry`, `list`, `username`).
    Room {
        #[command(subcommand)]
        cmd: RoomCommand,
    },
    /// Print latest block id and timestamp (ms) from the sequencer.
    ClockNow,
    /// Print native LEZ balance of a public or private account.
    Balance {
        #[arg(long)]
        account: String,
    },
    /// List pending async messages owned by this wallet.
    ListPending,
    /// Report whether RISC Zero's `r0vm` prover (or dev mode) is available.
    ProverStatus,
    /// Machine-readable JSON subcommands used by `logos_pioneers_core` (shared client library).
    App {
        #[command(subcommand)]
        cmd: AppCommand,
    },
}

#[derive(Subcommand)]
enum AppCommand {
    /// Ensure wallet exists with one public and one private account; outputs JSON (no secrets).
    EnsureWallet {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
    },
    /// Read wallet accounts, balances, private NFT holding, and room entry status as JSON.
    Status {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        nft_program: Option<String>,
        #[arg(long)]
        collection: Option<String>,
        #[arg(long)]
        room_program: Option<String>,
    },
    /// Shield native LEZ from the wallet's public account to its private account; outputs JSON.
    Shield {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        amount: u128,
    },
    /// Claim one Logos Pioneers NFT privately (Mode 3A 1-tx, folded InitializeHolding); outputs JSON.
    Claim {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        mint_program: String,
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        salt: Option<String>,
        #[arg(long)]
        staging: Option<String>,
        #[arg(long)]
        mint_config: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Prove private membership, on chain for the room (`--room-program`, `--submission-id`) or
    /// off chain for an app (`--offchain`, `--caller-identity`, `--purpose`/`--purpose-hex`,
    /// `--app-nonce`); outputs JSON.
    Prove {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        gate: String,
        #[arg(long)]
        gate_image_id: String,
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        collection: String,
        /// On chain: the consumer program (the Logos Pioneers room).
        #[arg(long, conflicts_with = "offchain")]
        room_program: Option<String>,
        #[arg(long)]
        zone_id: String,
        /// On chain: the consumer's pinned SUBMISSION_ID (64 hex).
        #[arg(long, conflicts_with = "offchain")]
        submission_id: Option<String>,
        #[arg(long, default_value_t = 3_600_000)]
        ttl_ms: u64,
        /// An app's off-chain proof (0.4.0) instead of the room's on-chain one.
        #[arg(long)]
        offchain: bool,
        /// Off chain: the asking app's module name, as the wallet saw the caller (bound as given).
        #[arg(long, requires = "offchain", allow_hyphen_values = true)]
        caller_identity: Option<String>,
        /// Off chain: the app's purpose, exactly as it asked (give it as one argument,
        /// `--purpose=<text>`). Empty when neither this nor --purpose-hex is given.
        #[arg(
            long,
            requires = "offchain",
            allow_hyphen_values = true,
            conflicts_with = "purpose_hex"
        )]
        purpose: Option<String>,
        /// Off chain: the purpose as hex of its UTF-8 bytes (what the wallet sends).
        #[arg(long, requires = "offchain")]
        purpose_hex: Option<String>,
        /// Off chain: the app's 32 random bytes (64 hex).
        #[arg(long, requires = "offchain")]
        app_nonce: Option<String>,
    },
    /// Enter the Logos Pioneers room with a proven slot, optional note, and optional username; outputs JSON.
    Enter {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        room_program: String,
        #[arg(long)]
        gate: String,
        #[arg(long)]
        slot: String,
        #[arg(long, default_value = "", allow_hyphen_values = true)]
        message: String,
        #[arg(long, default_value = "")]
        username: String,
    },
    /// Check whether a previously submitted transaction hash is on chain; outputs JSON.
    CheckTx {
        #[arg(long)]
        hash: String,
    },
    /// Create a fresh public account verified unused on chain; outputs JSON.
    NewPublicAccount {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        nft_program: Option<String>,
        #[arg(long)]
        mint_program: Option<String>,
    },
    /// Move native LEZ between two public accounts; outputs JSON.
    Transfer {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        /// Source public account (defaults to wallet's `public` room account).
        #[arg(long)]
        from: Option<String>,
        /// Destination public account ID.
        #[arg(long)]
        to: String,
        #[arg(long)]
        amount: u128,
    },
    /// Validate and pack a local picture file (checks magic, <=2048 px, <=1 MiB stored); outputs JSON.
    PreparePicture {
        #[arg(long)]
        file: std::path::PathBuf,
    },
    /// Upload a validated picture to ChunkTech v2 from the room account; outputs JSON.
    ChunkUpload {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        file: std::path::PathBuf,
        #[arg(long)]
        chunk_program: Option<String>,
        /// Optional JSON object mapping piece index strings to already-confirmed tx hashes.
        #[arg(long)]
        existing_pieces_json: Option<String>,
        /// The file is a one-picture-per-copy list (`pioneers-art-list/v1`), not a picture.
        #[arg(long)]
        art_list: bool,
        /// The file is a game run record (`lns-game-replay/1` JSON), not a picture.
        #[arg(long, conflicts_with = "art_list")]
        replay: bool,
        /// Keep this upload's progress in this file. A rerun with the same file checks on chain
        /// what was sent but not seen, and sends only what is missing.
        #[arg(long)]
        progress_file: Option<std::path::PathBuf>,
        /// Game claims (0.3.3): declare each send's pinned gas limit and fee cap instead of
        /// simulating it with RISC Zero's r0vm, after checking the balance covers every send.
        #[arg(long, requires = "replay", conflicts_with = "art_list")]
        no_simulate: bool,
        /// With --no-simulate: the claim opens its NFT holding next from the same account, so
        /// that send's reserve is checked too before the first piece goes out.
        #[arg(long, requires = "no_simulate")]
        then_open_holding: bool,
    },
    /// Initialize a new free collection on the Logos Pioneers mint program; outputs JSON.
    CollectionInit {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        mint_program: String,
        #[arg(long)]
        nft_program: String,
        #[arg(long, allow_hyphen_values = true)]
        name: String,
        /// Number of claimable copies (1..=11111, or up to 1,000,000 with `--minter`; supply =
        /// copies + 1).
        #[arg(long)]
        copies: u128,
        #[arg(long)]
        uri: String,
        #[arg(long)]
        staging: Option<String>,
        #[arg(long)]
        salt: Option<String>,
        /// Mint v3 only: the one account that may give out copies (`--mint-program` must be the
        /// v3 program). With `--minter` or `--description` the create is a v3 Init.
        #[arg(long)]
        minter: Option<String>,
        /// Mint v3 and v6: plain text about the collection (at most 280 bytes).
        #[arg(long, allow_hyphen_values = true)]
        description: Option<String>,
        /// A mint v6 collection, whose copies are drawn after each claim (`--mint-program` must be
        /// the v6 program).
        #[arg(long, conflicts_with = "minter")]
        random: bool,
    },
    /// Open an empty NFT holding of a collection (`InitializeHolding`) in a public account of
    /// this wallet (a fresh one unless `--holding`), paid by the room account; outputs JSON.
    /// A holding that is already open is left as it is.
    HoldingOpen {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        nft_program: String,
        /// The collection's NFT definition.
        #[arg(long)]
        definition: String,
        #[arg(long)]
        holding: Option<String>,
        /// Game claims (0.3.3): declare a pinned gas limit and fee cap instead of simulating the
        /// send with RISC Zero's r0vm, after checking the holding and the balance.
        #[arg(long)]
        no_simulate: bool,
    },
    /// Test only: simulates a game claim's public sends (a run record's piece and manifest,
    /// `InitializeHolding`, the fallback's transfer) with the wallet's own dry runs, and prints
    /// what each measured as JSON. Sends nothing. Needs RISC Zero's r0vm.
    #[command(hide = true)]
    MeasureClaimSends {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        /// Reads the wallet password from this file (never printed) instead of the environment.
        #[arg(long)]
        password_file: Option<std::path::PathBuf>,
        #[arg(long)]
        chunk_program: Option<String>,
        #[arg(long)]
        nft_program: Option<String>,
        /// A collection's NFT definition (repeat for more).
        #[arg(long)]
        definition: Vec<String>,
        /// A run record (repeat for more).
        #[arg(long)]
        file: Vec<std::path::PathBuf>,
        /// A record of this many bytes that doesn't compress, stored as it is (repeat for more).
        #[arg(long)]
        raw_bytes: Vec<usize>,
        /// Pay from a fresh account of the wallet (kept in memory only) instead of the main one.
        #[arg(long)]
        fresh_payer: bool,
    },
    /// Claim a copy made from a prompt (a mint v5 collection), with a pinned fee; outputs JSON.
    PromptClaim {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        mint_program: String,
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        mint_config: String,
        /// The account of this wallet that will hold the copy; a new one without it.
        #[arg(long)]
        holding: Option<String>,
        /// What the copy is made from, kept as typed in its record.
        #[arg(long)]
        prompt: String,
        /// Test only: simulate the claim (needs RISC Zero's r0vm), print what it measured and
        /// send nothing.
        #[arg(long, hide = true)]
        measure: bool,
    },
    /// Claim a copy of a random (mint v6) collection, with a pinned fee; outputs JSON. Which piece
    /// it is comes out after its block.
    DrawClaim {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        mint_program: String,
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        mint_config: String,
        /// The account of this wallet that will hold the copy; a new one without it. Asked again
        /// with the same one, a claim that landed is told and not made twice.
        #[arg(long)]
        holding: Option<String>,
        /// Test only: simulate the claim (needs RISC Zero's r0vm), print what it measured and
        /// send nothing.
        #[arg(long, hide = true)]
        measure: bool,
    },
    /// Send a copy this wallet holds in a public account to another public account that is open
    /// for its collection, with a pinned fee; outputs JSON.
    NftSend {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        definition: String,
        /// The account of this wallet that holds the copy.
        #[arg(long)]
        from: String,
        /// The receiving account (`Public/<id>` or the id alone).
        #[arg(long)]
        to: String,
        /// Test only: simulate the send (needs RISC Zero's r0vm), print what it measured and
        /// send nothing.
        #[arg(long, hide = true)]
        measure: bool,
    },
    /// Claim 1 copy of a listed collection into a fresh unused public account; outputs JSON.
    CollectionClaim {
        #[arg(long, env = "LEE_WALLET_HOME_DIR")]
        wallet_dir: std::path::PathBuf,
        #[arg(long)]
        mint_program: String,
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        mint_config: String,
        #[arg(long)]
        holding: Option<String>,
        /// Test-only switch: force the move-funds-first fallback claim path instead of 2-signer.
        #[arg(long, hide = true)]
        force_fallback: bool,
        /// The mint program records each copy's number (mint v2); declare the copy record.
        /// Always on for a mint v3 collection.
        #[arg(long)]
        record_copy: bool,
        /// Test-only switch: send the claim even if its simulation reverts (it pays its fee),
        /// to show a refusal on chain.
        #[arg(long, hide = true)]
        allow_revert: bool,
        /// Mint v4: the text this copy's record keeps (at most 1,024 bytes). Give it for every
        /// v4 collection, even empty; a v3 collection refuses it.
        #[arg(long)]
        note: Option<String>,
    },
}

#[derive(Subcommand)]
enum MintCommand {
    /// Compute initializer-bound config, definition, and master PDAs (works offline with base58 IDs).
    Pdas {
        #[arg(long)]
        mint_program: String,
        /// 64-hex salt.
        #[arg(long)]
        salt: String,
        /// Staging initializer account (base58 ID or wallet label).
        #[arg(long)]
        staging: String,
    },
    /// Initialize a Logos Pioneers mint collection in one atomic transaction (`MintMessage::Init`).
    Init {
        #[arg(long)]
        mint_program: String,
        /// Reference NFT program ID (defaults to active network profile's `programs.nft`).
        #[arg(long, env = "GATE_NFT_PROGRAM")]
        nft_program: Option<String>,
        #[arg(long)]
        staging: String,
        #[arg(long)]
        treasury: String,
        /// 64-hex salt identifying this mint instance's PDAs.
        #[arg(long)]
        salt: String,
        #[arg(long, default_value = "Logos Pioneers")]
        name: String,
        /// Total printable supply including the master's own unit (11112 = 11,111 claimable copies).
        #[arg(long, default_value_t = DEFAULT_PIONEERS_SUPPLY)]
        supply: u128,
        /// Price per copy in atomic native LEZ (default: 0, fees only).
        #[arg(long, default_value_t = 0)]
        price: u128,
        /// Collection art URI (defaults to Logos Pioneers ChunkTech CID).
        #[arg(long, default_value = PIONEERS_ART_URI)]
        uri: String,
        #[arg(long, default_value = "Logos Pioneers")]
        creators: String,
        #[arg(long)]
        payer: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Claim one Logos Pioneers NFT copy in one transaction (public or private Mode 3A promoted).
    Claim {
        #[arg(long)]
        mint_program: String,
        /// Reference NFT program ID (defaults to active network profile's `programs.nft`).
        #[arg(long, env = "GATE_NFT_PROGRAM")]
        nft_program: Option<String>,
        /// 64-hex salt.
        #[arg(long)]
        salt: String,
        /// Staging initializer account (base58 ID or wallet label) used to derive the config PDA.
        #[arg(long)]
        staging: String,
        /// Paying account (public or private; private mode is selected automatically for private accounts).
        #[arg(long)]
        buyer: String,
        /// Optional separate holding account (default: same as `--buyer`).
        #[arg(long)]
        holding: Option<String>,
        /// Optional separate fee payer (default: same as `--buyer`).
        #[arg(long)]
        fee_payer: Option<String>,
        /// Force private mode (errors if `--buyer` is not a private wallet account).
        #[arg(long)]
        private: bool,
        /// Private Mode 3B client option: publish ReceivePrint as a durable async credit via
        /// `async_destination` (for a third party's pre-initialized private holding).
        #[arg(long)]
        unpromoted: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Read mint config, NFT definition, and NFT master PDA states from the chain.
    State {
        #[arg(long)]
        mint_program: String,
        /// Reference NFT program ID (defaults to active network profile's `programs.nft`).
        #[arg(long, env = "GATE_NFT_PROGRAM")]
        nft_program: Option<String>,
        #[arg(long)]
        salt: String,
        #[arg(long)]
        staging: String,
    },
    /// Receive pending async messages for this wallet's private accounts (e.g. Mode 3B NFT print).
    ReceivePending {
        #[arg(long, env = "GATE_NFT_PROGRAM")]
        nft_program: Option<String>,
        #[arg(long)]
        fee_payer: Option<String>,
        /// Filter pending messages: `nft`, `native`, or `all`.
        #[arg(long, default_value = "nft")]
        kind: String,
    },
}

#[derive(Subcommand)]
enum RoomCommand {
    /// Compute room state, entry, slot marker, actor marker, and username marker PDAs (works offline with base58 IDs).
    Pdas {
        #[arg(long)]
        room_program: String,
        #[arg(long)]
        slot: Option<String>,
        #[arg(long)]
        actor: Option<String>,
        #[arg(long)]
        number: Option<u64>,
        #[arg(long)]
        username: Option<String>,
    },
    /// Initialize the singleton room state PDA (`RoomMessage::Init`).
    Init {
        #[arg(long)]
        room_program: String,
        /// Any admitted public account used as root carrier (its state is not modified).
        #[arg(long)]
        caller: String,
        #[arg(long)]
        payer: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Enter the Logos Pioneers room (`RoomMessage::Act { slot, message, username }`), after `gate-cli prove`.
    Enter {
        #[arg(long)]
        room_program: String,
        /// Gate program ID (defaults to active network profile's `programs.gate`).
        #[arg(long, env = "GATE_PROGRAM")]
        gate: Option<String>,
        /// Public acting account that signed the on-chain gate proof.
        #[arg(long)]
        actor: String,
        /// Gate slot (64 hex) written by `gate-cli prove --onchain-actor <actor>`.
        #[arg(long)]
        slot: String,
        /// Optional room entry note (UTF-8, 0..=140 bytes, no control characters).
        #[arg(long, default_value = "")]
        message: String,
        /// Optional unique room username (1..=32 bytes, LNS label rules: lowercase a-z, 0-9, -).
        #[arg(long, default_value = "")]
        username: String,
        /// Optional separate public fee payer (default: same as `--actor`).
        #[arg(long)]
        payer: Option<String>,
        /// Skip local message/username validation (for testing on-chain refusal paths).
        #[arg(long)]
        skip_local_check: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Read the room state PDA via `getAccountView`.
    State {
        #[arg(long)]
        room_program: String,
    },
    /// Read entry record `#<number>` via `getAccountView`.
    Entry {
        #[arg(long)]
        room_program: String,
        /// 1-based entry number.
        number: u64,
    },
    /// List all entries `1..=total` by reading entry PDAs via `getAccountView`.
    List {
        #[arg(long)]
        room_program: String,
    },
    /// Check whether a username is taken in the room (and by which entry number) via `getAccountView`.
    Username {
        #[arg(long)]
        room_program: String,
        /// Username to check (LNS label).
        name: String,
    },
}

fn main() {
    // Before the runtime starts its threads (0.3.4).
    pioneers_client::certs::install();
    async_main()
}

#[tokio::main]
async fn async_main() {
    if let Err(e) = real_main().await {
        if let Some(not_seen) = wait::find_not_seen_yet(&e) {
            println!("{not_seen}");
            if let Some(line) = ops::sent_proof_line(&e) {
                println!("{line}");
            }
            std::process::exit(wait::EXIT_NOT_SEEN_YET);
        }
        // Another run still has the wallet (0.7.1): a plain line and its own exit code.
        if let Some(busy) = e.chain().find_map(|c| c.downcast_ref::<ops::WalletBusy>()) {
            eprintln!("{busy}");
            std::process::exit(ops::EXIT_WALLET_BUSY);
        }
        eprintln!("FAILED: {e:#}");
        std::process::exit(1);
    }
}

async fn real_main() -> Result<()> {
    let cli = Cli::parse();

    if matches!(cli.command, Command::ProverStatus) {
        let status = ops::prover_status(None);
        println!("{}", serde_json::to_string(&status)?);
        return Ok(());
    }

    if let Command::App { cmd } = cli.command {
        // The app reads this (0.7.2): every send below is announced first.
        eprintln!("{}", pioneers_client::guard::SENDS_MARKED_LINE);
        let profile = NetworkProfile::load(&cli.network)?;
        let rpc_str = cli
            .sequencer
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&profile.rpc);
        let url = profile.validate_rpc(rpc_str)?;
        return handle_app(url.as_str(), &profile, cmd).await;
    }

    // Handle offline PDA computation before opening wallet or RPC if base58 IDs are given directly.
    match &cli.command {
        Command::Mint {
            cmd:
                MintCommand::Pdas {
                    mint_program,
                    salt,
                    staging,
                },
        } => {
            if let (Ok(mp), Ok(st)) = (
                mint_program.parse::<AccountId>(),
                staging.parse::<AccountId>(),
            ) {
                let salt_bytes = unhex32(salt)?;
                print_mint_pdas(&mp, &salt_bytes, &st);
                return Ok(());
            }
        }
        Command::Room {
            cmd:
                RoomCommand::Pdas {
                    room_program,
                    slot,
                    actor,
                    number,
                    username,
                },
        } => {
            let actor_parsed = match actor {
                None => Some(None),
                Some(a) => a.parse::<AccountId>().ok().map(Some),
            };
            if let (Ok(rp), Some(act)) = (room_program.parse::<AccountId>(), actor_parsed) {
                let slot_bytes = slot.as_deref().map(unhex32).transpose()?;
                print_room_pdas(
                    &rp,
                    slot_bytes.as_ref(),
                    act.as_ref(),
                    *number,
                    username.as_deref(),
                );
                return Ok(());
            }
        }
        _ => {}
    }

    let profile = NetworkProfile::load(&cli.network)?;
    let rpc_raw = cli.sequencer.as_deref().unwrap_or(&profile.rpc);
    let url = profile.validate_rpc(rpc_raw)?;

    let config_path = fetch_config_path()?;
    let storage_path = fetch_persistent_storage_path()?;
    let overrides = WalletConfigOverrides {
        sequencer: Some(SequencerConnectionData {
            sequencer_addr: url.clone(),
            basic_auth: None,
        }),
        seq_tx_poll_max_blocks: Some(60),
        ..Default::default()
    };
    let password = read_password(&storage_path)?;
    // Every sequencer call has a connect and a request limit (0.7.2): never a silent hang.
    let mut wallet = WalletCore::new_update_chain_with_client(
        config_path,
        storage_path,
        Some(overrides),
        &password,
        ops::sequencer_client(url.as_str())?,
    )?;
    let fallback_rpc =
        ops::sequencer_client(url.as_str()).context("building fallback RPC client")?;

    match cli.command {
        Command::ClockNow => {
            let block_id = wallet.get_last_block_id().await?;
            let block = wallet
                .get_block(block_id)
                .await?
                .ok_or_else(|| anyhow!("block {block_id} missing"))?;
            println!(
                "block_id {block_id} timestamp_ms {}",
                block.header.timestamp
            );
            Ok(())
        }
        Command::Balance { account } => {
            let id = resolve(&wallet, &account)?;
            let bal = read_balance(&mut wallet, id).await?;
            println!("balance {id} {bal}");
            Ok(())
        }
        Command::ListPending => {
            let pending = wallet.owned_pending_messages().await?;
            println!("{} pending message(s)", pending.len());
            for m in pending {
                println!(
                    "  pos {} recipient {} to_actor {} prog {} native_credit {:?}",
                    m.position,
                    m.recipient.account_id(),
                    m.body.to.account_id,
                    m.body.to.program_account_id,
                    m.native_credit()
                );
            }
            Ok(())
        }
        Command::Mint { cmd } => handle_mint(&mut wallet, &fallback_rpc, &profile, cmd).await,
        Command::Room { cmd } => handle_room(&mut wallet, &fallback_rpc, &profile, cmd).await,
        Command::ProverStatus | Command::App { .. } => unreachable!("handled above"),
    }
}

async fn handle_app(sequencer: &str, profile: &NetworkProfile, cmd: AppCommand) -> Result<()> {
    let password = std::env::var(wallet::PASSWORD_ENV_VAR).unwrap_or_default();
    match cmd {
        AppCommand::EnsureWallet { wallet_dir } => {
            let accounts = ops::ensure_app_wallet(sequencer, &wallet_dir, &password).await?;
            println!("{}", serde_json::to_string(&accounts)?);
            Ok(())
        }
        AppCommand::Status {
            wallet_dir,
            nft_program,
            collection,
            room_program,
        } => {
            let _ = ops::ensure_app_wallet(sequencer, &wallet_dir, &password).await?;
            let (mut wallet, _client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let nft_id = nft_program
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| {
                    s.parse::<AccountId>()
                        .map_err(|e| anyhow!("nft_program: {e}"))
                })
                .transpose()?;
            let col_id = collection
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| {
                    s.parse::<AccountId>()
                        .map_err(|e| anyhow!("collection: {e}"))
                })
                .transpose()?;
            let room_id = room_program
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| {
                    s.parse::<AccountId>()
                        .map_err(|e| anyhow!("room_program: {e}"))
                })
                .transpose()?;
            let status = ops::read_app_status(&mut wallet, nft_id, col_id, room_id).await?;
            println!("{}", serde_json::to_string(&status)?);
            Ok(())
        }
        AppCommand::Shield { wallet_dir, amount } => {
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (pub_id, priv_id) = ops::resolve_app_accounts(&wallet)?;
            let res = ops::shield_funds(&mut wallet, &client, pub_id, priv_id, amount).await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::Claim {
            wallet_dir,
            mint_program,
            nft_program,
            salt,
            staging,
            mint_config,
            dry_run,
        } => {
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (_pub_id, priv_id) = ops::resolve_app_accounts(&wallet)?;
            let mint_id = mint_program
                .parse::<AccountId>()
                .map_err(|e| anyhow!("mint_program: {e}"))?;
            let nft_id = nft_program
                .parse::<AccountId>()
                .map_err(|e| anyhow!("nft_program: {e}"))?;
            let salt_bytes = salt
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(unhex32)
                .transpose()?;
            let staging_id = staging
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.parse::<AccountId>().map_err(|e| anyhow!("staging: {e}")))
                .transpose()?;
            let config_id = mint_config
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| {
                    s.parse::<AccountId>()
                        .map_err(|e| anyhow!("mint_config: {e}"))
                })
                .transpose()?;
            let res = ops::claim_private_nft(
                &mut wallet,
                &client,
                ops::PrivateClaimParams {
                    mint_program: mint_id,
                    nft_program: nft_id,
                    salt: salt_bytes,
                    staging: staging_id,
                    mint_config: config_id,
                    buyer_pay: priv_id,
                    buyer_hold: priv_id,
                    fee_payer: priv_id,
                    unpromoted: false,
                    dry_run,
                },
            )
            .await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::Prove {
            wallet_dir,
            gate,
            gate_image_id,
            nft_program,
            collection,
            room_program,
            zone_id,
            submission_id,
            ttl_ms,
            offchain,
            caller_identity,
            purpose,
            purpose_hex,
            app_nonce,
        } => {
            let gate: AccountId = gate.parse().map_err(|e| anyhow!("gate: {e}"))?;
            let gate_image_id = unhex32(&gate_image_id)?;
            let nft_program: AccountId = nft_program
                .parse()
                .map_err(|e| anyhow!("nft_program: {e}"))?;
            let collection: AccountId =
                collection.parse().map_err(|e| anyhow!("collection: {e}"))?;
            let zone_id = unhex32(&zone_id)?;
            if offchain {
                let use_ = offchain_use(caller_identity, purpose, purpose_hex, app_nonce)?;
                let (mut wallet, client, _) =
                    ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
                let (_pub_id, priv_id) = ops::resolve_app_accounts(&wallet)?;
                let res = ops::prove_offchain(
                    &mut wallet,
                    &client,
                    ops::OffchainProveParams {
                        gate,
                        gate_image_id,
                        nft_program,
                        collection,
                        zone_id,
                        holder: priv_id,
                        payer: priv_id,
                        caller_identity: use_.0,
                        purpose: use_.1,
                        app_nonce: use_.2,
                        ttl_ms,
                    },
                )
                .await?;
                println!("{}", serde_json::to_string(&res)?);
                return Ok(());
            }
            let (Some(room_program), Some(submission_id)) = (room_program, submission_id) else {
                bail!("give --room-program and --submission-id (on chain), or --offchain");
            };
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (pub_id, priv_id) = ops::resolve_app_accounts(&wallet)?;
            let res = ops::prove_onchain_room(
                &mut wallet,
                &client,
                ops::OnchainProveParams {
                    gate,
                    gate_image_id,
                    nft_program,
                    collection,
                    room_program: room_program
                        .parse()
                        .map_err(|e| anyhow!("room_program: {e}"))?,
                    zone_id,
                    submission_id: unhex32(&submission_id)?,
                    holder: priv_id,
                    payer: priv_id,
                    actor: pub_id,
                    ttl_ms,
                },
            )
            .await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::Enter {
            wallet_dir,
            room_program,
            gate,
            slot,
            message,
            username,
        } => {
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (pub_id, _priv_id) = ops::resolve_app_accounts(&wallet)?;
            let res = ops::enter_room(
                &mut wallet,
                &client,
                ops::RoomEnterParams {
                    room_program: room_program
                        .parse()
                        .map_err(|e| anyhow!("room_program: {e}"))?,
                    gate: gate.parse().map_err(|e| anyhow!("gate: {e}"))?,
                    actor: pub_id,
                    payer: pub_id,
                    slot: unhex32(&slot)?,
                    message,
                    username,
                },
            )
            .await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::CheckTx { hash } => {
            let res = ops::check_tx(sequencer, &hash).await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::NewPublicAccount {
            wallet_dir,
            nft_program,
            mint_program,
        } => {
            let _ = ops::ensure_app_wallet(sequencer, &wallet_dir, &password).await?;
            let (mut wallet, _client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let nft_id = nft_program
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| {
                    s.parse::<AccountId>()
                        .map_err(|e| anyhow!("nft_program: {e}"))
                })
                .transpose()?;
            let mint_id = mint_program
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| {
                    s.parse::<AccountId>()
                        .map_err(|e| anyhow!("mint_program: {e}"))
                })
                .transpose()?;
            let res = ops::ensure_fresh_public_account(&mut wallet, nft_id, mint_id).await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::Transfer {
            wallet_dir,
            from,
            to,
            amount,
        } => {
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (pub_id, _priv_id) = ops::resolve_app_accounts(&wallet)?;
            let from_id = from
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.parse::<AccountId>().map_err(|e| anyhow!("from: {e}")))
                .transpose()?
                .unwrap_or(pub_id);
            let to_id = to
                .trim()
                .strip_prefix("Public/")
                .unwrap_or(to.trim())
                .parse::<AccountId>()
                .map_err(|e| anyhow!("to: {e}"))?;
            let res = ops::move_public_funds(&mut wallet, &client, from_id, to_id, amount).await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::PreparePicture { file } => {
            let packed = ops::validate_and_pack_picture(&file)?;
            println!("{}", serde_json::to_string(&packed.info)?);
            Ok(())
        }
        AppCommand::ChunkUpload {
            wallet_dir,
            file,
            chunk_program,
            existing_pieces_json,
            art_list,
            replay,
            progress_file,
            no_simulate,
            then_open_holding,
        } => {
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (pub_id, _priv_id) = ops::resolve_app_accounts(&wallet)?;
            let prog_str = chunk_program
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| profile.programs.lez_chunk.first().map(String::as_str))
                .ok_or_else(|| anyhow!("chunk_program is required for this network profile"))?;
            let chunk_id = prog_str
                .parse::<AccountId>()
                .map_err(|e| anyhow!("chunk_program: {e}"))?;
            let raw_pieces = existing_pieces_json.as_deref().unwrap_or("").trim();
            let existing_piece_txs = if raw_pieces.is_empty() {
                std::collections::BTreeMap::new()
            } else {
                serde_json::from_str(raw_pieces).context("parsing --existing-pieces-json")?
            };
            let res = ops::upload_chunk_picture(
                &mut wallet,
                &client,
                ops::ChunkUploadParams {
                    file,
                    chunk_program: chunk_id,
                    payer: pub_id,
                    existing_piece_txs,
                    art_list,
                    replay,
                    progress_file,
                    pinned: no_simulate.then_some(ops::PinnedUpload { then_open_holding }),
                },
            )
            .await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::HoldingOpen {
            wallet_dir,
            nft_program,
            definition,
            holding,
            no_simulate,
        } => {
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (pub_id, _priv_id) = ops::resolve_app_accounts(&wallet)?;
            let parse = |what: &str, s: &str| {
                s.trim()
                    .trim_start_matches("Public/")
                    .parse::<AccountId>()
                    .map_err(|e| anyhow!("{what}: {e}"))
            };
            let nft_id = parse("nft_program", &nft_program)?;
            let def_id = parse("definition", &definition)?;
            let holding_id = holding
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| parse("holding", s))
                .transpose()?;
            let res = ops::open_holding(
                &mut wallet,
                &client,
                ops::HoldingOpenParams {
                    nft_program: nft_id,
                    definition: def_id,
                    holding: holding_id,
                    payer: pub_id,
                    pinned: no_simulate,
                },
            )
            .await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::MeasureClaimSends {
            wallet_dir,
            password_file,
            chunk_program,
            nft_program,
            definition,
            file,
            raw_bytes,
            fresh_payer,
        } => {
            let password = match password_file {
                Some(path) => std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))?
                    .trim()
                    .to_owned(),
                None => password,
            };
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (pub_id, _priv_id) = ops::resolve_app_accounts(&wallet)?;
            let parse = |what: &str, s: &str| {
                s.trim()
                    .trim_start_matches("Public/")
                    .parse::<AccountId>()
                    .map_err(|e| anyhow!("{what}: {e}"))
            };
            let chunk = chunk_program
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| profile.programs.lez_chunk.first().map(String::as_str))
                .ok_or_else(|| anyhow!("chunk_program is required for this network profile"))?;
            let nft = nft_program
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&profile.programs.nft);
            let definitions = definition
                .iter()
                .map(|d| parse("definition", d))
                .collect::<Result<Vec<_>>>()?;
            let res = ops::measure_claim_sends(
                &mut wallet,
                &client,
                ops::MeasureParams {
                    chunk_program: parse("chunk_program", chunk)?,
                    nft_program: parse("nft_program", nft)?,
                    definitions,
                    files: file,
                    raw_sizes: raw_bytes,
                    payer: pub_id,
                    fresh_payer,
                },
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&res)?);
            Ok(())
        }
        AppCommand::CollectionInit {
            wallet_dir,
            mint_program,
            nft_program,
            name,
            copies,
            uri,
            staging,
            salt,
            minter,
            description,
            random,
        } => {
            let minter_id = minter
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| {
                    s.trim()
                        .trim_start_matches("Public/")
                        .parse::<AccountId>()
                        .map_err(|e| anyhow!("minter: {e}"))
                })
                .transpose()?;
            let v3 = (minter_id.is_some() || description.is_some()).then(|| ops::CollectionV3 {
                minter: minter_id,
                description: description.unwrap_or_default(),
            });
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (pub_id, _priv_id) = ops::resolve_app_accounts(&wallet)?;
            let mint_id = mint_program
                .parse::<AccountId>()
                .map_err(|e| anyhow!("mint_program: {e}"))?;
            let nft_id = nft_program
                .parse::<AccountId>()
                .map_err(|e| anyhow!("nft_program: {e}"))?;
            let staging_id = staging
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.parse::<AccountId>().map_err(|e| anyhow!("staging: {e}")))
                .transpose()?;
            let salt_bytes = salt
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(unhex32)
                .transpose()?;
            let res = ops::init_collection(
                &mut wallet,
                &client,
                ops::CollectionInitParams {
                    mint_program: mint_id,
                    nft_program: nft_id,
                    name,
                    copies,
                    uri,
                    staging: staging_id,
                    salt: salt_bytes,
                    treasury: Some(pub_id),
                    payer: pub_id,
                    v3,
                    random,
                },
            )
            .await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::PromptClaim {
            wallet_dir,
            mint_program,
            nft_program,
            mint_config,
            holding,
            prompt,
            measure,
        } => {
            // A prompt no copy can have is refused before the wallet is opened.
            ops::prompt::words_of(&prompt)?;
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (payer, _) = ops::resolve_app_accounts(&wallet)?;
            let id = |what: &str, s: &str| {
                s.trim()
                    .parse::<AccountId>()
                    .map_err(|e| anyhow!("{what}: {e}"))
            };
            let params = ops::prompt::PromptClaimParams {
                mint_program: id("mint_program", &mint_program)?,
                nft_program: id("nft_program", &nft_program)?,
                mint_config: id("mint_config", &mint_config)?,
                holding: holding.as_deref().map(|h| id("holding", h)).transpose()?,
                payer,
                prompt,
                measure,
            };
            let res = ops::prompt::claim_prompt_copy(&mut wallet, &client, params).await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::DrawClaim {
            wallet_dir,
            mint_program,
            nft_program,
            mint_config,
            holding,
            measure,
        } => {
            let id = |what: &str, s: &str| {
                s.trim()
                    .parse::<AccountId>()
                    .map_err(|e| anyhow!("{what}: {e}"))
            };
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (payer, _) = ops::resolve_app_accounts(&wallet)?;
            let params = ops::draw::DrawClaimParams {
                mint_program: id("mint_program", &mint_program)?,
                nft_program: id("nft_program", &nft_program)?,
                mint_config: id("mint_config", &mint_config)?,
                holding: holding.as_deref().map(|h| id("holding", h)).transpose()?,
                payer,
                measure,
            };
            let res = ops::draw::claim_drawn_copy(&mut wallet, &client, params).await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::NftSend {
            wallet_dir,
            nft_program,
            definition,
            from,
            to,
            measure,
        } => {
            let id = |what: &str, s: &str| {
                let s = s.trim();
                s.strip_prefix("Public/")
                    .unwrap_or(s)
                    .parse::<AccountId>()
                    .map_err(|_| anyhow!("{what} isn't a valid account."))
            };
            let (nft_program, definition, from, to) = (
                id("The NFT program", &nft_program)?,
                id("The collection", &definition)?,
                id("The sending account", &from)?,
                id("The receiving account", &to)?,
            );
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (payer, _) = ops::resolve_app_accounts(&wallet)?;
            let params = ops::send::NftSendParams {
                nft_program,
                definition,
                from,
                to,
                payer,
                measure,
            };
            let res = ops::send::send_copy(&mut wallet, &client, params).await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
        AppCommand::CollectionClaim {
            wallet_dir,
            mint_program,
            nft_program,
            mint_config,
            holding,
            force_fallback,
            record_copy,
            allow_revert,
            note,
        } => {
            let (mut wallet, client, _) =
                ops::open_guarded_wallet(sequencer, &wallet_dir, &password, false)?;
            let (pub_id, _priv_id) = ops::resolve_app_accounts(&wallet)?;
            let mint_id = mint_program
                .parse::<AccountId>()
                .map_err(|e| anyhow!("mint_program: {e}"))?;
            let nft_id = nft_program
                .parse::<AccountId>()
                .map_err(|e| anyhow!("nft_program: {e}"))?;
            let cfg_id = mint_config
                .parse::<AccountId>()
                .map_err(|e| anyhow!("mint_config: {e}"))?;
            let holding_id = holding
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.parse::<AccountId>().map_err(|e| anyhow!("holding: {e}")))
                .transpose()?;
            let res = ops::claim_collection_copy(
                &mut wallet,
                &client,
                ops::CollectionClaimParams {
                    mint_program: mint_id,
                    nft_program: nft_id,
                    mint_config: cfg_id,
                    holding: holding_id,
                    payer: pub_id,
                    force_fallback,
                    record_copy,
                    allow_revert,
                    note: note.map(String::into_bytes),
                },
            )
            .await?;
            println!("{}", serde_json::to_string(&res)?);
            Ok(())
        }
    }
}

fn print_mint_pdas(mint_program: &AccountId, salt: &[u8; 32], staging: &AccountId) {
    let cfg = config_pda(mint_program, salt, staging);
    let def = definition_pda(mint_program, salt, staging);
    let mstr = master_pda(mint_program, salt, staging);
    println!("config_pda     {cfg} ({})", hex32(cfg.value()));
    println!("definition_pda {def} ({})", hex32(def.value()));
    println!("master_pda     {mstr} ({})", hex32(mstr.value()));
}

fn print_room_pdas(
    room_program: &AccountId,
    slot: Option<&[u8; 32]>,
    actor: Option<&AccountId>,
    number: Option<u64>,
    username: Option<&str>,
) {
    let state = room_state_pda(room_program);
    println!("room_state_pda  {state} ({})", hex32(state.value()));
    if let Some(s) = slot {
        let sm = slot_marker_pda(room_program, s);
        println!("slot_marker     {sm} ({})", hex32(sm.value()));
    }
    if let Some(a) = actor {
        let am = actor_marker_pda(room_program, a);
        println!("actor_marker    {am} ({})", hex32(am.value()));
    }
    if let Some(n) = number {
        let ep = entry_pda(room_program, n);
        println!("entry_pda[{n}]   {ep} ({})", hex32(ep.value()));
    }
    if let Some(u) = username {
        let um = username_marker_pda(room_program, u);
        println!("username_marker {um} ({})", hex32(um.value()));
    }
}

async fn handle_mint(
    wallet: &mut Wallet,
    fallback_rpc: &jsonrpsee::http_client::HttpClient,
    profile: &NetworkProfile,
    cmd: MintCommand,
) -> Result<()> {
    match cmd {
        MintCommand::Pdas {
            mint_program,
            salt,
            staging,
        } => {
            let mp = resolve(wallet, &mint_program)?;
            let st = resolve(wallet, &staging)?;
            let salt_bytes = unhex32(&salt)?;
            print_mint_pdas(&mp, &salt_bytes, &st);
            Ok(())
        }
        MintCommand::Init {
            mint_program,
            nft_program,
            staging,
            treasury,
            salt,
            name,
            supply,
            price,
            uri,
            creators,
            payer,
            dry_run,
        } => {
            let mint_program = resolve(wallet, &mint_program)?;
            let nft_program =
                resolve_program(wallet, nft_program.as_deref(), &profile.programs.nft, "nft")?;
            let staging = resolve(wallet, &staging)?;
            let treasury = resolve(wallet, &treasury)?;
            let payer = payer
                .as_deref()
                .map(|p| resolve(wallet, p))
                .transpose()?
                .unwrap_or(staging);
            let salt = unhex32(&salt)?;

            let cfg = config_pda(&mint_program, &salt, &staging);
            let def = definition_pda(&mint_program, &salt, &staging);
            let mstr = master_pda(&mint_program, &salt, &staging);
            println!("derived config_pda {cfg} definition_pda {def} master_pda {mstr}");

            let msg = MintMessage::Init {
                salt,
                name,
                printable_supply: supply,
                metadata: NftMetadata {
                    standard: MetadataStandard::Simple,
                    uri,
                    creators,
                },
                price,
                treasury,
            };
            let bytes = borsh::to_vec(&msg)?;

            let accounts = vec![
                identity(wallet, staging).select_program_actor_state(mint_program),
                identity(wallet, staging).select_program_actor_state(nft_program),
                AccountIdentity::PublicPda {
                    program: mint_program,
                    seed: config_seed(&salt, &staging),
                }
                .select_program_actor_state(mint_program)
                .without_authorization(),
                AccountIdentity::PublicPda {
                    program: mint_program,
                    seed: definition_seed(&salt, &staging),
                }
                .select_program_actor_state(nft_program)
                .without_authorization(),
                AccountIdentity::PublicPda {
                    program: mint_program,
                    seed: master_seed(&salt, &staging),
                }
                .select_program_actor_state(nft_program)
                .without_authorization(),
            ];

            print_public_dry_run(wallet, accounts.clone(), 0, bytes.clone(), Some(payer)).await?;
            if dry_run {
                return Ok(());
            }
            let payer_before = read_balance(wallet, payer).await?;
            let hash = wallet
                .send_pub_tx_paid_by(accounts, 0, bytes, Some(payer))
                .await
                .map_err(|e| anyhow!("{e}"))?;
            let block = finish(wallet, fallback_rpc, hash).await?;
            let payer_after = read_balance(wallet, payer).await?;
            let fee_paid = payer_before.saturating_sub(payer_after);

            let cfg_raw = public_actor_state(wallet, cfg, mint_program).await?;
            let mstr_raw = public_actor_state(wallet, mstr, nft_program).await?;
            println!("init_ok tx {hash} block {block} actual_fee {fee_paid}");
            println!("  config_state: {:?}", MintState::decode(&cfg_raw));
            println!(
                "  master_nft:   {:?}",
                (!mstr_raw.is_empty()).then(|| borsh::from_slice::<NftState>(&mstr_raw).ok())
            );
            Ok(())
        }
        MintCommand::State {
            mint_program,
            nft_program,
            salt,
            staging,
        } => {
            let mint_program = resolve(wallet, &mint_program)?;
            let nft_program =
                resolve_program(wallet, nft_program.as_deref(), &profile.programs.nft, "nft")?;
            let staging = resolve(wallet, &staging)?;
            let salt = unhex32(&salt)?;
            let cfg = config_pda(&mint_program, &salt, &staging);
            let def = definition_pda(&mint_program, &salt, &staging);
            let mstr = master_pda(&mint_program, &salt, &staging);
            let cfg_raw = public_actor_state(wallet, cfg, mint_program).await?;
            let def_raw = public_actor_state(wallet, def, nft_program).await?;
            let mstr_raw = public_actor_state(wallet, mstr, nft_program).await?;
            let block_id = wallet.get_last_block_id().await?;
            let block = wallet
                .get_block(block_id)
                .await?
                .ok_or_else(|| anyhow!("block {block_id} missing"))?;
            println!("block {block_id} timestamp_ms {}", block.header.timestamp);
            println!("config_pda {cfg} state {:?}", MintState::decode(&cfg_raw));
            println!(
                "definition_pda {def} state {:?}",
                (!def_raw.is_empty()).then(|| borsh::from_slice::<NftState>(&def_raw).ok())
            );
            println!(
                "master_pda {mstr} state {:?}",
                (!mstr_raw.is_empty()).then(|| borsh::from_slice::<NftState>(&mstr_raw).ok())
            );
            Ok(())
        }
        MintCommand::Claim {
            mint_program,
            nft_program,
            salt,
            staging,
            buyer,
            holding,
            fee_payer,
            private,
            unpromoted,
            dry_run,
        } => {
            let mint_program = resolve(wallet, &mint_program)?;
            let nft_program =
                resolve_program(wallet, nft_program.as_deref(), &profile.programs.nft, "nft")?;
            let staging = resolve(wallet, &staging)?;
            let salt = unhex32(&salt)?;
            let buyer = resolve(wallet, &buyer)?;
            let holding = holding
                .as_deref()
                .map(|h| resolve(wallet, h))
                .transpose()?
                .unwrap_or(buyer);
            let fee_payer = fee_payer
                .as_deref()
                .map(|p| resolve(wallet, p))
                .transpose()?
                .unwrap_or(buyer);

            let is_private = private || wallet.resolve_private_account(buyer).is_some();
            if is_private {
                claim_private(
                    wallet,
                    fallback_rpc,
                    mint_program,
                    nft_program,
                    salt,
                    staging,
                    buyer,
                    holding,
                    fee_payer,
                    unpromoted,
                    dry_run,
                )
                .await
            } else {
                if unpromoted {
                    bail!("--unpromoted is only valid for private claims");
                }
                claim_public(
                    wallet,
                    fallback_rpc,
                    mint_program,
                    nft_program,
                    salt,
                    staging,
                    buyer,
                    holding,
                    fee_payer,
                    dry_run,
                )
                .await
            }
        }
        MintCommand::ReceivePending {
            nft_program,
            fee_payer,
            kind,
        } => {
            let nft_program =
                resolve_program(wallet, nft_program.as_deref(), &profile.programs.nft, "nft")?;
            if let Some(p) = fee_payer.as_deref() {
                let id = resolve(wallet, p)?;
                let with_privacy = if wallet.resolve_private_account(id).is_some() {
                    AccountIdWithPrivacy::Private(id)
                } else {
                    AccountIdWithPrivacy::Public(id)
                };
                wallet.set_fee_params(wallet::FeeParams {
                    payer: Some(with_privacy),
                    ..Default::default()
                });
            }
            let prog_catalog = build_catalog(wallet, &[nft_program]).await?;
            let pending: Vec<_> = wallet
                .owned_pending_messages()
                .await?
                .into_iter()
                .filter(|m| match kind.as_str() {
                    "nft" => m.body.to.program_account_id == nft_program,
                    "native" => m.body.to.program_account_id == NATIVE_TOKEN_PROGRAM_ID,
                    "all" => true,
                    _ => false,
                })
                .collect();
            println!(
                "receiving {} pending message(s) (kind={kind})",
                pending.len()
            );
            let positions: Vec<u64> = pending.iter().map(|m| m.position).collect();
            for msg in pending {
                println!(
                    "  pos {} to {} program {}",
                    msg.position, msg.body.to.account_id, msg.body.to.program_account_id
                );
                wallet.set_dry_run(true);
                let sim = wallet
                    .receive_pending_message_with(
                        msg,
                        Vec::new(),
                        &prog_catalog,
                        None,
                        AsyncDelivery::default(),
                    )
                    .await;
                wallet.set_dry_run(false);
                if let Err(ExecutionFailureKind::DryRun(report)) = sim {
                    println!("{report}");
                }
            }
            for pos in positions {
                let msg = wallet
                    .owned_pending_messages()
                    .await?
                    .into_iter()
                    .find(|m| m.position == pos)
                    .ok_or_else(|| anyhow!("pending message {pos} disappeared"))?;
                let (hash, _) = wallet
                    .receive_pending_message_with(
                        msg,
                        Vec::new(),
                        &prog_catalog,
                        None,
                        AsyncDelivery::default(),
                    )
                    .await
                    .map_err(|e| anyhow!("{e}"))?;
                let block = finish(wallet, fallback_rpc, hash).await?;
                println!("  received pos {pos} tx {hash} block {block}");
            }
            Ok(())
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn claim_public(
    wallet: &mut Wallet,
    fallback_rpc: &jsonrpsee::http_client::HttpClient,
    mint_program: AccountId,
    nft_program: AccountId,
    salt: [u8; 32],
    staging: AccountId,
    buyer: AccountId,
    holding: AccountId,
    payer: AccountId,
    dry_run: bool,
) -> Result<()> {
    let cfg = config_pda(&mint_program, &salt, &staging);
    let cfg_raw = public_actor_state(wallet, cfg, mint_program).await?;
    let state = MintState::decode(&cfg_raw).ok_or_else(|| anyhow!("mint config {cfg} is empty"))?;

    // If this wallet holds the signing key for `holding`, authorize its NFT actor so Claim
    // folds InitializeHolding + payment + PrintNft into one atomic transaction.
    let holding_mention = if has_public_key(wallet, holding) {
        AccountIdentity::Public(holding).select_program_actor_state(nft_program)
    } else {
        AccountIdentity::PublicNoSign(holding)
            .select_program_actor_state(nft_program)
            .without_authorization()
    };

    let mut accounts = vec![
        AccountIdentity::PublicPda {
            program: mint_program,
            seed: config_seed(&salt, &staging),
        }
        .select_program_actor_state(mint_program)
        .without_authorization(),
        AccountIdentity::PublicNoSign(state.definition)
            .select_program_actor_state(nft_program)
            .without_authorization(),
        AccountIdentity::PublicPda {
            program: mint_program,
            seed: master_seed(&salt, &staging),
        }
        .select_program_actor_state(nft_program)
        .without_authorization(),
        holding_mention,
    ];
    if state.price > 0 {
        accounts.push(identity(wallet, buyer).balance());
        accounts.push(
            AccountIdentity::PublicNoSign(state.treasury)
                .balance()
                .without_authorization(),
        );
    }
    let bytes = borsh::to_vec(&MintMessage::Claim {
        payer: buyer,
        to: holding,
    })?;

    print_public_dry_run(wallet, accounts.clone(), 0, bytes.clone(), Some(payer)).await?;
    if dry_run {
        return Ok(());
    }

    let buyer_before = read_balance(wallet, buyer).await?;
    let payer_before = read_balance(wallet, payer).await?;
    let treasury_before = read_balance(wallet, state.treasury).await?;

    let hash = wallet
        .send_pub_tx_paid_by(accounts, 0, bytes, Some(payer))
        .await
        .map_err(|e| anyhow!("{e}"))?;
    let block = finish(wallet, fallback_rpc, hash).await?;

    let buyer_after = read_balance(wallet, buyer).await?;
    let payer_after = read_balance(wallet, payer).await?;
    let treasury_after = read_balance(wallet, state.treasury).await?;
    let fee_paid = if payer == buyer {
        buyer_before
            .saturating_sub(buyer_after)
            .saturating_sub(state.price)
    } else {
        payer_before.saturating_sub(payer_after)
    };
    let hold_raw = public_actor_state(wallet, holding, nft_program).await?;
    println!(
        "claim_public_ok tx {hash} block {block} price {} actual_fee {fee_paid} treasury_delta {}",
        state.price,
        treasury_after.saturating_sub(treasury_before)
    );
    println!(
        "  holding_nft: {:?}",
        (!hold_raw.is_empty()).then(|| borsh::from_slice::<NftState>(&hold_raw).ok())
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn claim_private(
    wallet: &mut Wallet,
    fallback_rpc: &jsonrpsee::http_client::HttpClient,
    mint_program: AccountId,
    nft_program: AccountId,
    salt: [u8; 32],
    staging: AccountId,
    buyer_pay: AccountId,
    buyer_hold: AccountId,
    fee_payer: AccountId,
    unpromoted: bool,
    dry_run: bool,
) -> Result<()> {
    wallet.sync_to_latest_block().await?;
    let pay_identity = wallet
        .resolve_private_account(buyer_pay)
        .ok_or_else(|| anyhow!("{buyer_pay} is not a private account of this wallet"))?;
    let hold_identity = wallet
        .resolve_private_account(buyer_hold)
        .ok_or_else(|| anyhow!("{buyer_hold} is not a private account of this wallet"))?;
    let _ = wallet
        .resolve_private_account(fee_payer)
        .ok_or_else(|| anyhow!("{fee_payer} is not a private account of this wallet"))?;

    let cfg = config_pda(&mint_program, &salt, &staging);
    let cfg_raw = public_actor_state(wallet, cfg, mint_program).await?;
    let state = MintState::decode(&cfg_raw).ok_or_else(|| anyhow!("mint config {cfg} is empty"))?;

    let opening_hold = random32()?;
    let hold_alias = buyer_hold.blinded(&opening_hold);
    let opening_pay = (state.price > 0).then(random32).transpose()?;
    let payer_alias = opening_pay.map_or(hold_alias, |o| buyer_pay.blinded(&o));
    println!(
        "private claim mode={} price={} payer_alias={payer_alias} hold_alias={hold_alias}",
        if unpromoted {
            "unpromoted_async_3b"
        } else {
            "promoted_same_tx_3a"
        },
        state.price
    );

    // Mode 3A (promoted): authorize `hold_mention` so Claim folds `InitializeHolding { definition }`
    // + `PrintNft` + auto-promoted `ReceivePrint` into ONE single private transaction, even for
    // a brand-new private account!
    let mut hold_mention = if unpromoted {
        hold_identity
            .select_program_actor_state(nft_program)
            .without_authorization()
    } else {
        hold_identity.select_program_actor_state(nft_program)
    };
    hold_mention.address_openings.insert(opening_hold);

    let mut accounts = vec![
        AccountIdentity::PublicPda {
            program: mint_program,
            seed: config_seed(&salt, &staging),
        }
        .select_program_actor_state(mint_program)
        .without_authorization(),
        AccountIdentity::PublicNoSign(state.definition)
            .select_program_actor_state(nft_program)
            .without_authorization(),
        AccountIdentity::PublicPda {
            program: mint_program,
            seed: master_seed(&salt, &staging),
        }
        .select_program_actor_state(nft_program)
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

    let async_delivery = if unpromoted {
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
    let prog_catalog = build_catalog(wallet, &[mint_program, nft_program]).await?;

    wallet.set_dry_run(true);
    let sim = wallet
        .send_tx_with_pre_check(
            accounts.clone(),
            0,
            bytes.clone(),
            &prog_catalog,
            None,
            clone_async_delivery(&async_delivery),
            Some(fee_payer),
            |_| Ok(()),
        )
        .await;
    wallet.set_dry_run(false);
    match sim {
        Err(ExecutionFailureKind::DryRun(report)) => {
            let text = report.to_string();
            println!("{text}");
            if text.contains("action REVERTS:") {
                if let Some(plain) = ops::parse_closed_claim_reason(&text) {
                    bail!("{plain}");
                }
                bail!("dry-run reverted");
            }
        }
        Err(e) => bail!("simulation failed: {e}"),
        Ok(_) => bail!("dry run unexpectedly sent tx"),
    }
    if dry_run {
        return Ok(());
    }

    let treasury_before = read_balance(wallet, state.treasury).await?;
    let pay_before = read_balance(wallet, buyer_pay).await?;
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
            Some(fee_payer),
            |_| Ok(()),
        )
        .await
        .map_err(|e| anyhow!("{e}"))?;
    let block = finish(wallet, fallback_rpc, hash).await?;

    wallet.sync_to_latest_block().await?;
    let treasury_after = read_balance(wallet, state.treasury).await?;
    let pay_after = read_balance(wallet, buyer_pay).await?;
    let pending_after = wallet.owned_pending_messages().await?;
    let new_pending: Vec<_> = pending_after
        .iter()
        .filter(|m| !pending_before.contains(&m.position))
        .collect();
    let refund_credit: u128 = new_pending
        .iter()
        .filter(|m| m.recipient.account_id() == fee_payer)
        .filter_map(|m| m.native_credit())
        .sum();
    let new_nft_pending = new_pending
        .iter()
        .filter(|m| m.body.to.program_account_id == nft_program)
        .count();
    let hold_state = wallet
        .get_account_private(buyer_hold)
        .map(|a| a.data.actor_state(nft_program).to_vec())
        .unwrap_or_default();
    let net_debit = pay_before.saturating_sub(pay_after);
    println!(
        "claim_private_ok tx {hash} block {block} price {} treasury_delta {} pay_net_debit {net_debit} refund_pending {refund_credit} new_nft_pending {new_nft_pending}",
        state.price,
        treasury_after.saturating_sub(treasury_before)
    );
    println!(
        "  holding_nft_private: {:?}",
        (!hold_state.is_empty()).then(|| borsh::from_slice::<NftState>(&hold_state).ok())
    );
    Ok(())
}

async fn handle_room(
    wallet: &mut Wallet,
    fallback_rpc: &jsonrpsee::http_client::HttpClient,
    profile: &NetworkProfile,
    cmd: RoomCommand,
) -> Result<()> {
    match cmd {
        RoomCommand::Pdas {
            room_program,
            slot,
            actor,
            number,
            username,
        } => {
            let rp = resolve(wallet, &room_program)?;
            let slot_bytes = slot.as_deref().map(unhex32).transpose()?;
            let actor_id = actor.as_deref().map(|a| resolve(wallet, a)).transpose()?;
            print_room_pdas(
                &rp,
                slot_bytes.as_ref(),
                actor_id.as_ref(),
                number,
                username.as_deref(),
            );
            Ok(())
        }
        RoomCommand::Init {
            room_program,
            caller,
            payer,
            dry_run,
        } => {
            let room_program = resolve(wallet, &room_program)?;
            let caller = resolve(wallet, &caller)?;
            let payer = payer
                .as_deref()
                .map(|p| resolve(wallet, p))
                .transpose()?
                .unwrap_or(caller);
            let state_pda = room_state_pda(&room_program);
            let accounts = vec![
                AccountIdentity::PublicNoSign(caller)
                    .select_program_actor_state(room_program)
                    .without_authorization(),
                AccountIdentity::PublicPda {
                    program: room_program,
                    seed: room_state_seed(),
                }
                .select_program_actor_state(room_program)
                .without_authorization(),
            ];
            let bytes = borsh::to_vec(&RoomMessage::Init)?;
            print_public_dry_run(wallet, accounts.clone(), 0, bytes.clone(), Some(payer)).await?;
            if dry_run {
                return Ok(());
            }
            let payer_before = read_balance(wallet, payer).await?;
            let hash = wallet
                .send_pub_tx_paid_by(accounts, 0, bytes, Some(payer))
                .await
                .map_err(|e| anyhow!("{e}"))?;
            let block = finish(wallet, fallback_rpc, hash).await?;
            let payer_after = read_balance(wallet, payer).await?;
            let raw = public_actor_state(wallet, state_pda, room_program).await?;
            println!(
                "room_init_ok tx {hash} block {block} actual_fee {} room_state_pda {state_pda}",
                payer_before.saturating_sub(payer_after)
            );
            println!("  room_state: {:?}", RoomState::decode(&raw));
            Ok(())
        }
        RoomCommand::Enter {
            room_program,
            gate,
            actor,
            slot,
            message,
            username,
            payer,
            skip_local_check,
            dry_run,
        } => {
            let room_program = resolve(wallet, &room_program)?;
            let gate = resolve_program(wallet, gate.as_deref(), &profile.programs.gate, "gate")?;
            let actor = resolve(wallet, &actor)?;
            let payer = payer
                .as_deref()
                .map(|p| resolve(wallet, p))
                .transpose()?
                .unwrap_or(actor);
            let slot_bytes = unhex32(&slot)?;
            if !skip_local_check {
                validate_message(&message).map_err(|e| anyhow!("invalid message: {e}"))?;
                validate_username(&username).map_err(|e| anyhow!("room: bad username ({e})"))?;
            }

            let state_pda = room_state_pda(&room_program);
            let state_raw = public_actor_state(wallet, state_pda, room_program).await?;
            let current_total = RoomState::decode(&state_raw).map_or(0, |s| s.total);
            let next_number = current_total
                .checked_add(1)
                .ok_or_else(|| anyhow!("room total overflow"))?;

            let mut accounts = vec![
                identity(wallet, actor).select_program_actor_state(room_program),
                AccountIdentity::PublicNoSign(CLOCK_PROGRAM_ACCOUNT_ID)
                    .select_program_actor_state(clock_program_id())
                    .without_authorization(),
                AccountIdentity::PublicPda {
                    program: gate,
                    seed: PdaSeed::new(slot_bytes),
                }
                .select_program_actor_state(gate)
                .without_authorization(),
                AccountIdentity::PublicPda {
                    program: room_program,
                    seed: slot_marker_seed(&slot_bytes),
                }
                .select_program_actor_state(room_program)
                .without_authorization(),
                AccountIdentity::PublicPda {
                    program: room_program,
                    seed: actor_marker_seed(&actor),
                }
                .select_program_actor_state(room_program)
                .without_authorization(),
                AccountIdentity::PublicPda {
                    program: room_program,
                    seed: room_state_seed(),
                }
                .select_program_actor_state(room_program)
                .without_authorization(),
                AccountIdentity::PublicPda {
                    program: room_program,
                    seed: entry_seed(next_number),
                }
                .select_program_actor_state(room_program)
                .without_authorization(),
            ];
            if !username.is_empty() {
                accounts.push(
                    AccountIdentity::PublicPda {
                        program: room_program,
                        seed: username_marker_seed(&username),
                    }
                    .select_program_actor_state(room_program)
                    .without_authorization(),
                );
            }
            let bytes = borsh::to_vec(&RoomMessage::Act {
                slot: slot_bytes,
                message,
                username,
            })?;

            print_public_dry_run(wallet, accounts.clone(), 0, bytes.clone(), Some(payer)).await?;
            if dry_run {
                return Ok(());
            }

            let payer_before = read_balance(wallet, payer).await?;
            let hash = wallet
                .send_pub_tx_paid_by(accounts, 0, bytes, Some(payer))
                .await
                .map_err(|e| anyhow!("{e}"))?;
            let block = finish(wallet, fallback_rpc, hash).await?;
            let payer_after = read_balance(wallet, payer).await?;
            let fee_paid = payer_before.saturating_sub(payer_after);

            let entry_raw =
                public_actor_state(wallet, entry_pda(&room_program, next_number), room_program)
                    .await?;
            let entry = EntryRecord::decode(&entry_raw);
            println!(
                "room_enter_ok tx {hash} block {block} actual_fee {fee_paid} number {next_number}"
            );
            println!("  entry: {entry:?}");
            Ok(())
        }
        RoomCommand::State { room_program } => {
            let room_program = resolve(wallet, &room_program)?;
            let state_pda = room_state_pda(&room_program);
            let raw = public_actor_state(wallet, state_pda, room_program).await?;
            let block_id = wallet.get_last_block_id().await?;
            let block = wallet
                .get_block(block_id)
                .await?
                .ok_or_else(|| anyhow!("block {block_id} missing"))?;
            println!("block {block_id} timestamp_ms {}", block.header.timestamp);
            match RoomState::decode(&raw) {
                None => println!("room_state_pda {state_pda} empty (uninitialized)"),
                Some(s) => {
                    println!("room_state_pda {state_pda}");
                    println!("  version:       {}", s.version);
                    println!("  total:         {}", s.total);
                    println!("  cap:           {}", s.cap);
                    println!("  first_line:    {}", s.first_line);
                    println!("  gate:          {}", s.gate);
                    println!("  gate_image_id: {}", hex32(&s.gate_image_id));
                    println!("  nft_program:   {}", s.nft_program);
                    println!("  collection:    {}", s.collection);
                    println!("  submission_id: {}", hex32(&s.submission_id));
                    println!("  zone_id:       {}", hex32(&s.zone_id));
                }
            }
            Ok(())
        }
        RoomCommand::Entry {
            room_program,
            number,
        } => {
            let room_program = resolve(wallet, &room_program)?;
            let ep = entry_pda(&room_program, number);
            let raw = public_actor_state(wallet, ep, room_program).await?;
            match EntryRecord::decode(&raw) {
                None => println!("entry #{number} ({ep}) empty"),
                Some(e) => {
                    println!(
                        "#{} actor={} username={:?} slot={} block_id={} block_time_ms={} pda={} message={:?}",
                        e.number,
                        e.actor,
                        e.username,
                        hex32(&e.slot),
                        e.block_id,
                        e.block_time_ms,
                        ep,
                        e.message
                    );
                }
            }
            Ok(())
        }
        RoomCommand::List { room_program } => {
            let room_program = resolve(wallet, &room_program)?;
            let state_pda = room_state_pda(&room_program);
            let raw = public_actor_state(wallet, state_pda, room_program).await?;
            let state = RoomState::decode(&raw);
            let total = state.as_ref().map_or(0, |s| s.total);
            let cap = state
                .as_ref()
                .map_or(room_core::DEFAULT_ROOM_CAP, |s| s.cap);
            let first_line = state
                .as_ref()
                .map_or(room_core::DEFAULT_FIRST_LINE, |s| s.first_line);
            println!("room {room_program} total {total}/{cap} first_line {first_line}");
            for n in 1..=total {
                let ep = entry_pda(&room_program, n);
                let eraw = public_actor_state(wallet, ep, room_program).await?;
                match EntryRecord::decode(&eraw) {
                    None => println!("  #{n} ({ep}) <missing>"),
                    Some(e) => println!(
                        "  #{} [block={} ts={}] actor={} username={:?} slot={} message={:?}",
                        e.number,
                        e.block_id,
                        e.block_time_ms,
                        e.actor,
                        e.username,
                        hex32(&e.slot),
                        e.message
                    ),
                }
            }
            Ok(())
        }
        RoomCommand::Username { room_program, name } => {
            let room_program = resolve(wallet, &room_program)?;
            let normalized = name.trim().to_ascii_lowercase();
            if let Err(err) = validate_label(&normalized) {
                println!("username {name:?} invalid ({err})");
                return Ok(());
            }
            let pda = username_marker_pda(&room_program, &normalized);
            let raw = public_actor_state(wallet, pda, room_program).await?;
            match UsernameMarker::decode(&raw) {
                None => println!("username {normalized} free (pda={pda})"),
                Some(m) => println!(
                    "username {normalized} taken by #{} actor={} (pda={pda})",
                    m.number, m.actor
                ),
            }
            Ok(())
        }
    }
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

async fn print_public_dry_run(
    wallet: &mut Wallet,
    accounts: Vec<AccountMention>,
    root: usize,
    bytes: Vec<u8>,
    payer: Option<AccountId>,
) -> Result<()> {
    wallet.set_dry_run(true);
    let sim = wallet
        .send_pub_tx_paid_by(accounts, root, bytes, payer)
        .await;
    wallet.set_dry_run(false);
    match sim {
        Err(ExecutionFailureKind::DryRun(report)) => {
            let text = report.to_string();
            println!("{text}");
            if text.contains("action REVERTS:") {
                if let Some(plain) = ops::parse_closed_claim_reason(&text) {
                    bail!("{plain}");
                }
                bail!("dry-run reverted");
            }
            Ok(())
        }
        Err(e) => bail!("simulation failed: {e}"),
        Ok(_) => bail!("dry run unexpectedly sent tx"),
    }
}

async fn build_catalog(wallet: &Wallet, programs: &[AccountId]) -> Result<ProgramCatalog> {
    use wallet::program_facades::program_loader::ProgramLoader;
    let mut catalog = ProgramCatalog::default();
    for program in programs {
        if catalog.programs.contains_key(program) {
            continue;
        }
        let deployed = ProgramLoader(wallet)
            .program(*program)
            .await?
            .ok_or_else(|| anyhow!("{program} is not a deployed program"))?;
        catalog.programs.insert(
            *program,
            Dependency {
                program: deployed,
                kind: ProgramKind::Disclosed,
            },
        );
    }
    Ok(catalog)
}

async fn finish(
    wallet: &mut Wallet,
    fallback_rpc: &jsonrpsee::http_client::HttpClient,
    hash: HashType,
) -> Result<u64> {
    println!("submitted {hash}");
    let wait_budget = wait::wait_budget_from_env()?;
    let (tx, block_id) = wait::wait_for_inclusion(
        hash,
        wallet.poll_transaction(hash),
        |h| async move { fallback_rpc.get_transaction(h).await },
        wait_budget,
        Duration::from_millis(wait::DEFAULT_POLL_INTERVAL_MS),
    )
    .await?;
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
    if let LeeTransaction::PrivacyPreserving(ptx) = &tx {
        let key_chain = wallet.storage_mut().key_chain_mut();
        let mut index = key_chain.build_latest_nullifier_index();
        key_chain.follow_transaction(&ptx.message, reverted, false, &mut index);
        wallet.store_persistent_data()?;
    }
    if reverted {
        bail!("{hash} included in block {block_id} but REVERTED");
    }
    println!("applied in block {block_id} at {}", block.header.timestamp);
    Ok(block_id)
}

async fn read_balance(wallet: &mut Wallet, account: AccountId) -> Result<u128> {
    if wallet.resolve_private_account(account).is_some() {
        wallet.sync_to_latest_block().await?;
        Ok(wallet
            .get_account_private(account)
            .and_then(|a| a.data.native_balance().ok())
            .unwrap_or(0))
    } else {
        let view = wallet
            .get_account_view(Actor::native_balance(account))
            .await?;
        Ok(view.and_then(|a| a.data.native_balance().ok()).unwrap_or(0))
    }
}

async fn public_actor_state(
    wallet: &Wallet,
    account: AccountId,
    program: AccountId,
) -> Result<Vec<u8>> {
    let view = wallet
        .get_account_view(Actor::new(account, program))
        .await?;
    Ok(view.map_or_else(Vec::new, |a| a.data.actor_state(program).to_vec()))
}

fn has_public_key(wallet: &Wallet, account: AccountId) -> bool {
    wallet
        .storage()
        .key_chain()
        .public_account_ids()
        .any(|(id, _)| id == account)
}

fn identity(wallet: &Wallet, account: AccountId) -> AccountIdentity {
    if let Some(private) = wallet.resolve_private_account(account) {
        return private;
    }
    if has_public_key(wallet, account) {
        AccountIdentity::Public(account)
    } else {
        AccountIdentity::PublicNoSign(account)
    }
}

fn resolve_program(
    wallet: &Wallet,
    arg: Option<&str>,
    profile_default: &str,
    label: &str,
) -> Result<AccountId> {
    if let Some(s) = arg {
        return resolve(wallet, s);
    }
    if !profile_default.trim().is_empty() {
        return resolve(wallet, profile_default);
    }
    bail!("--{label}-program is required (not set in active network profile)")
}

fn resolve(wallet: &Wallet, text: &str) -> Result<AccountId> {
    let raw = text.trim();
    if let Some(AccountIdWithPrivacy::Public(id) | AccountIdWithPrivacy::Private(id)) =
        wallet.storage().resolve_label(&Label::new(raw))
    {
        return Ok(id);
    }
    let stripped = raw
        .strip_prefix("Public/")
        .or_else(|| raw.strip_prefix("Private/"))
        .unwrap_or(raw);
    if let Ok(id) = stripped.parse::<AccountId>() {
        return Ok(id);
    }
    if stripped.len() == 64 || stripped.starts_with("0x") {
        if let Ok(bytes) = unhex32(stripped) {
            return Ok(AccountId::new(bytes));
        }
    }
    bail!("'{raw}' is not a wallet label or an account id")
}

fn unhex32(s: &str) -> Result<[u8; 32]> {
    let s = s.trim().strip_prefix("0x").unwrap_or(s.trim());
    if s.len() != 64 {
        bail!("expected 64 hex chars, got {}", s.len());
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)
            .with_context(|| format!("invalid hex at byte {i}"))?;
    }
    Ok(out)
}

/// An off-chain proof's caller identity, purpose and nonce, each exactly as given (0.4.0): no
/// trimming, no case change, so the fact binds what the app will check.
fn offchain_use(
    caller_identity: Option<String>,
    purpose: Option<String>,
    purpose_hex: Option<String>,
    app_nonce: Option<String>,
) -> Result<(String, String, [u8; 32])> {
    let caller = caller_identity.unwrap_or_default();
    if caller.is_empty() {
        bail!("give --caller-identity: the asking app's module name");
    }
    let purpose = match (purpose, purpose_hex) {
        (Some(p), None) => p,
        (None, Some(h)) => String::from_utf8(ops::unhex_exact(&h)?)
            .map_err(|_| anyhow!("--purpose-hex is not UTF-8 text"))?,
        (None, None) => String::new(),
        (Some(_), Some(_)) => bail!("give --purpose or --purpose-hex, not both"),
    };
    let nonce_text = app_nonce.unwrap_or_default();
    let nonce = ops::unhex_exact(&nonce_text)?;
    let app_nonce: [u8; 32] = nonce
        .try_into()
        .map_err(|_| anyhow!("--app-nonce is 32 bytes as 64 hex characters"))?;
    Ok((caller, purpose, app_nonce))
}

fn hex32(bytes: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn random32() -> Result<[u8; 32]> {
    let mut buf = [0u8; 32];
    let mut f = std::fs::File::open("/dev/urandom").context("opening /dev/urandom")?;
    use std::io::Read as _;
    f.read_exact(&mut buf).context("reading 32 random bytes")?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_and_names_may_start_with_a_hyphen() {
        let program = "11111111111111111111111111111111";
        let slot = "51".repeat(32);
        let enter = [
            "pioneers-cli",
            "app",
            "enter",
            "--wallet-dir",
            "/w",
            "--room-program",
            program,
            "--gate",
            program,
            "--slot",
            &slot,
        ];
        for text in ["- gm from Lisbon", "-1 day", "-hello", "--help", ""] {
            let joined = format!("--message={text}");
            for tail in [vec!["--message", text], vec![joined.as_str()]] {
                let cli = Cli::try_parse_from(enter.iter().copied().chain(tail)).unwrap();
                let Command::App {
                    cmd: AppCommand::Enter { message, .. },
                    ..
                } = cli.command
                else {
                    panic!("not app enter");
                };
                assert_eq!(message, text);
            }
        }
        let init = [
            "pioneers-cli",
            "app",
            "collection-init",
            "--wallet-dir",
            "/w",
            "--mint-program",
            program,
            "--nft-program",
            program,
            "--copies",
            "3",
            "--uri",
            "cid://x",
        ];
        for tail in [vec!["--name", "-Zero-"], vec!["--name=-Zero-"]] {
            let cli = Cli::try_parse_from(init.iter().copied().chain(tail)).unwrap();
            let Command::App {
                cmd: AppCommand::CollectionInit { name, .. },
                ..
            } = cli.command
            else {
                panic!("not app collection-init");
            };
            assert_eq!(name, "-Zero-");
        }
    }

    /// 0.4.0: `app prove --offchain` binds the app's module name, purpose and nonce exactly as
    /// given (a purpose may start with '-', carry edge spaces or be empty), and the room's
    /// on-chain flags still parse and can't be mixed with it.
    #[test]
    fn offchain_prove_takes_the_app_values_exactly() {
        let program = "11111111111111111111111111111111";
        let image = "00".repeat(32);
        let zone = "52".repeat(32);
        let nonce = "ab".repeat(32);
        let base = [
            "pioneers-cli",
            "app",
            "prove",
            "--wallet-dir",
            "/w",
            "--gate",
            program,
            "--gate-image-id",
            &image,
            "--nft-program",
            program,
            "--collection",
            program,
            "--zone-id",
            &zone,
        ];
        let parse =
            |tail: Vec<String>| Cli::try_parse_from(base.iter().map(|s| s.to_string()).chain(tail));
        let fields = |cli: Cli| {
            let Command::App {
                cmd:
                    AppCommand::Prove {
                        offchain,
                        caller_identity,
                        purpose,
                        purpose_hex,
                        app_nonce,
                        room_program,
                        submission_id,
                        ..
                    },
                ..
            } = cli.command
            else {
                panic!("not app prove");
            };
            assert!(room_program.is_none() && submission_id.is_none());
            assert!(offchain);
            offchain_use(caller_identity, purpose, purpose_hex, app_nonce).unwrap()
        };
        for text in [
            "  -Open the lounge ",
            "--help",
            "",
            "Open the members' lounge",
        ] {
            let cli = parse(vec![
                "--offchain".into(),
                "--caller-identity=my_club_ui".into(),
                format!("--purpose={text}"),
                format!("--app-nonce={nonce}"),
            ])
            .unwrap();
            let (caller, purpose, n) = fields(cli);
            assert_eq!((caller.as_str(), purpose.as_str()), ("my_club_ui", text));
            assert_eq!(n, [0xab; 32]);
            // The same purpose as the hex of its UTF-8 bytes (what the wallet sends).
            let hexed: String = text.bytes().map(|b| format!("{b:02x}")).collect();
            let cli = parse(vec![
                "--offchain".into(),
                "--caller-identity=my_club_ui".into(),
                format!("--purpose-hex={hexed}"),
                format!("--app-nonce={nonce}"),
            ])
            .unwrap();
            assert_eq!(fields(cli).1, text);
        }
        // No purpose at all is the empty purpose.
        let cli = parse(vec![
            "--offchain".into(),
            "--caller-identity=my_club_ui".into(),
            format!("--app-nonce={nonce}"),
        ])
        .unwrap();
        assert_eq!(fields(cli).1, "");
        // Nonces are taken exactly: no spaces, 64 hex characters.
        for bad in [format!(" {nonce}"), "ab".repeat(31), String::new()] {
            let cli = parse(vec![
                "--offchain".into(),
                "--caller-identity=my_club_ui".into(),
                format!("--app-nonce={bad}"),
            ])
            .unwrap();
            let Command::App {
                cmd:
                    AppCommand::Prove {
                        caller_identity,
                        purpose,
                        purpose_hex,
                        app_nonce,
                        ..
                    },
                ..
            } = cli.command
            else {
                panic!("not app prove");
            };
            assert!(offchain_use(caller_identity, purpose, purpose_hex, app_nonce).is_err());
        }
        // Room flags can't go with --offchain; app values can't go without it.
        let room = vec![
            "--room-program".to_owned(),
            program.to_owned(),
            "--submission-id".to_owned(),
            "a3".repeat(32),
        ];
        let mut mixed = room.clone();
        mixed.extend(["--offchain".to_owned(), "--caller-identity=x".to_owned()]);
        assert!(parse(mixed).is_err());
        assert!(parse(vec!["--caller-identity=x".into()]).is_err());
        assert!(parse(vec![
            "--offchain".into(),
            "--purpose=a".into(),
            "--purpose-hex=61".into()
        ])
        .is_err());
        // The room's on-chain prove parses as before.
        let cli = parse(room).unwrap();
        let Command::App {
            cmd:
                AppCommand::Prove {
                    offchain,
                    room_program,
                    submission_id,
                    ..
                },
            ..
        } = cli.command
        else {
            panic!("not app prove");
        };
        assert!(!offchain && room_program.is_some() && submission_id.is_some());
    }

    #[test]
    fn pioneers_cli_parses_all_mint_and_room_subcommands() {
        let c1 = Cli::try_parse_from([
            "pioneers-cli",
            "--network",
            "local",
            "mint",
            "pdas",
            "--mint-program",
            "11111111111111111111111111111111",
            "--salt",
            &"77".repeat(32),
            "--staging",
            "11111111111111111111111111111111",
        ]);
        assert!(c1.is_ok());

        let c2 = Cli::try_parse_from([
            "pioneers-cli",
            "room",
            "enter",
            "--room-program",
            "11111111111111111111111111111111",
            "--actor",
            "a1",
            "--slot",
            &"51".repeat(32),
        ]);
        assert!(c2.is_ok());

        let c2_init = Cli::try_parse_from([
            "pioneers-cli",
            "mint",
            "init",
            "--mint-program",
            "11111111111111111111111111111111",
            "--staging",
            "11111111111111111111111111111111",
            "--treasury",
            "11111111111111111111111111111111",
            "--salt",
            &"77".repeat(32),
        ]);
        assert!(c2_init.is_ok());

        let c3 = Cli::try_parse_from([
            "pioneers-cli",
            "room",
            "entry",
            "--room-program",
            "11111111111111111111111111111111",
            "1",
        ]);
        assert!(c3.is_ok());

        let c4 = Cli::try_parse_from([
            "pioneers-cli",
            "room",
            "list",
            "--room-program",
            "11111111111111111111111111111111",
        ]);
        assert!(c4.is_ok());

        let c5 = Cli::try_parse_from([
            "pioneers-cli",
            "room",
            "enter",
            "--room-program",
            "11111111111111111111111111111111",
            "--actor",
            "a1",
            "--slot",
            &"51".repeat(32),
            "--username",
            "alice",
        ]);
        assert!(c5.is_ok());

        let c6 = Cli::try_parse_from([
            "pioneers-cli",
            "room",
            "username",
            "--room-program",
            "11111111111111111111111111111111",
            "alice",
        ]);
        assert!(c6.is_ok());

        let c7 = Cli::try_parse_from([
            "pioneers-cli",
            "room",
            "pdas",
            "--room-program",
            "11111111111111111111111111111111",
            "--username",
            "alice",
        ]);
        assert!(c7.is_ok());

        // 0.3.1: a run record upload and opening a holding (Finisher NFTs).
        let c8 = Cli::try_parse_from([
            "pioneers-cli",
            "app",
            "chunk-upload",
            "--wallet-dir",
            "/tmp/w",
            "--file",
            "/tmp/replay.json",
            "--replay",
            "--progress-file",
            "/tmp/p.json",
        ]);
        assert!(c8.is_ok());
        let c9 = Cli::try_parse_from([
            "pioneers-cli",
            "app",
            "chunk-upload",
            "--wallet-dir",
            "/tmp/w",
            "--file",
            "/tmp/replay.json",
            "--replay",
            "--art-list",
        ]);
        assert!(c9.is_err(), "--replay and --art-list are exclusive");
        let c10 = Cli::try_parse_from([
            "pioneers-cli",
            "app",
            "holding-open",
            "--wallet-dir",
            "/tmp/w",
            "--nft-program",
            "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w",
            "--definition",
            "8txFF6wdRoe529AWqUGbH6Z2cF3xeTJ2pNZ8SuUALeGz",
            "--holding",
            "HpqdWyzk1111111111111111111111111111111111",
        ]);
        assert!(c10.is_ok());

        // 0.3.3: a game claim's sends with pinned fees, not simulated.
        let upload = |extra: &[&str]| {
            let mut args = vec![
                "pioneers-cli",
                "app",
                "chunk-upload",
                "--wallet-dir",
                "/tmp/w",
                "--file",
                "/tmp/replay.json",
            ];
            args.extend_from_slice(extra);
            Cli::try_parse_from(args)
        };
        let pinned = |cli: Cli| match cli.command {
            Command::App {
                cmd:
                    AppCommand::ChunkUpload {
                        no_simulate,
                        then_open_holding,
                        ..
                    },
            } => (no_simulate, then_open_holding),
            _ => panic!("not a chunk-upload"),
        };
        assert_eq!(pinned(upload(&["--replay"]).unwrap()), (false, false));
        assert_eq!(
            pinned(upload(&["--replay", "--no-simulate"]).unwrap()),
            (true, false)
        );
        assert_eq!(
            pinned(upload(&["--replay", "--no-simulate", "--then-open-holding"]).unwrap()),
            (true, true)
        );
        assert!(
            upload(&["--no-simulate"]).is_err(),
            "only a run record is sent with pinned fees"
        );
        assert!(
            upload(&["--art-list", "--no-simulate"]).is_err(),
            "a picture list is simulated"
        );
        assert!(
            upload(&["--replay", "--then-open-holding"]).is_err(),
            "the holding's check is part of the pinned mode"
        );
        let c11 = Cli::try_parse_from([
            "pioneers-cli",
            "app",
            "holding-open",
            "--wallet-dir",
            "/tmp/w",
            "--nft-program",
            "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w",
            "--definition",
            "8txFF6wdRoe529AWqUGbH6Z2cF3xeTJ2pNZ8SuUALeGz",
            "--no-simulate",
        ])
        .unwrap();
        assert!(matches!(
            c11.command,
            Command::App {
                cmd: AppCommand::HoldingOpen {
                    no_simulate: true,
                    ..
                }
            }
        ));
    }

    #[test]
    fn parses_the_random_collection_commands() {
        let p = "11111111111111111111111111111111";
        let init = [
            "pioneers-cli",
            "app",
            "collection-init",
            "--wallet-dir",
            "/w",
            "--mint-program",
            p,
            "--nft-program",
            p,
            "--name",
            "Skulls",
            "--copies",
            "7",
            "--uri",
            "cid://x",
            "--random",
        ];
        let cli = Cli::try_parse_from(init).unwrap();
        let Command::App {
            cmd: AppCommand::CollectionInit { random, .. },
            ..
        } = cli.command
        else {
            panic!("not app collection-init");
        };
        assert!(random);
        // A random collection has no minter.
        assert!(Cli::try_parse_from(init.into_iter().chain(["--minter", p])).is_err());
        let claim = [
            "pioneers-cli",
            "app",
            "draw-claim",
            "--wallet-dir",
            "/w",
            "--mint-program",
            p,
            "--nft-program",
            p,
            "--mint-config",
            p,
        ];
        assert!(Cli::try_parse_from(claim).is_ok());
    }

    #[test]
    fn parses_nft_send() {
        let args = |extra: &[&str]| {
            let mut a = vec!["pioneers-cli", "app", "nft-send", "--wallet-dir", "/tmp/w"];
            a.extend(["--nft-program", "n", "--definition", "d", "--from", "f"]);
            a.extend(extra);
            Cli::try_parse_from(a)
        };
        assert!(args(&[]).is_err(), "a send names its receiver");
        assert!(matches!(
            args(&["--to", "Public/t"]).unwrap().command,
            Command::App {
                cmd: AppCommand::NftSend { to, measure: false, .. }
            } if to == "Public/t"
        ));
    }

    #[test]
    fn prints_version_flag() {
        let err = Cli::try_parse_from(["pioneers-cli", "--version"])
            .err()
            .expect("--version should exit with DisplayVersion");
        assert_eq!(err.kind(), clap::error::ErrorKind::DisplayVersion);
        assert_eq!(err.to_string(), "pioneers-cli 0.7.0\n");
    }
}
