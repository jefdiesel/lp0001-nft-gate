// SPDX-License-Identifier: MIT OR Apache-2.0
//! `mint-cli`: local-chain driver for the LP-0001 S1 mint spike (Q1-Q5).
//! Uses stock LEZ v0.4.1 `wallet::WalletCore` against loopback RPC only.

use std::collections::BTreeSet;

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
    clock_wire::{clock_program_id, CLOCK_PROGRAM_ACCOUNT_ID},
    config_pda, config_seed, definition_pda, definition_seed, master_pda, master_seed,
    nft_wire::{MetadataStandard, NftMetadata},
    MintMessage, MintState, RoomMessage, RoomState,
};
use nft_core::NftState;
use wallet::{
    account::{AccountIdWithPrivacy, Label},
    config::{SequencerConnectionData, WalletConfigOverrides},
    utils::{fetch_config_path, fetch_persistent_storage_path, read_password},
    AccountIdentity, AccountMention, AsyncDelivery, ExecutionFailureKind, WalletCore,
};

type Wallet = WalletCore<jsonrpsee::http_client::HttpClient>;

#[derive(Parser)]
#[command(name = "mint-cli", about = "LP-0001 S1 mint spike local-chain driver")]
struct Cli {
    /// Loopback sequencer RPC URL (must be 127.0.0.1 or localhost).
    #[arg(long, env = "GATE_CLI_SEQUENCER", default_value = "http://127.0.0.1:3320")]
    sequencer: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print latest block id and timestamp (ms) from the sequencer.
    ClockNow,
    /// Print native LEZ balance of a public or private account.
    Balance {
        #[arg(long)]
        account: String,
    },
    /// Bump the stand-in room counter (`RoomMessage::Bump`).
    RoomBump {
        #[arg(long)]
        room_program: String,
        #[arg(long)]
        room: String,
        #[arg(long)]
        count: u64,
        #[arg(long)]
        cutoff_ms: u64,
        #[arg(long)]
        payer: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Read the stand-in room counter (`RoomState`).
    RoomRead {
        #[arg(long)]
        room_program: String,
        #[arg(long)]
        room: String,
    },
    /// Initialize a mint collection (`MintMessage::Init`).
    Init {
        #[arg(long)]
        mint_program: String,
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        room_program: String,
        #[arg(long)]
        room: String,
        #[arg(long)]
        staging: String,
        #[arg(long)]
        treasury: String,
        /// 64 hex salt identifying this mint instance's PDAs.
        #[arg(long)]
        salt: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        supply: u128,
        #[arg(long)]
        price: u128,
        #[arg(long, default_value_t = 0)]
        opening_time_ms: u64,
        /// Q1 negative experiment: attempt direct NewDefinition { master: master_pda }.
        #[arg(long)]
        direct_master_pda: bool,
        #[arg(long)]
        payer: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Read mint config, definition, and master PDA states.
    ReadMint {
        #[arg(long)]
        mint_program: String,
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        salt: String,
    },
    /// Claim one copy as a public buyer (`MintMessage::Claim`).
    ClaimPublic {
        #[arg(long)]
        mint_program: String,
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        salt: String,
        #[arg(long)]
        buyer: String,
        /// Optional separate public holding account (default: same as `--buyer`).
        #[arg(long)]
        holding: Option<String>,
        #[arg(long)]
        payer: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Claim one copy as a private buyer (`MintMessage::Claim`, hybrid private+public tx).
    ClaimPrivate {
        #[arg(long)]
        mint_program: String,
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        salt: String,
        #[arg(long)]
        buyer_pay: String,
        /// Optional separate private holding account (default: same as `--buyer-pay`).
        #[arg(long)]
        buyer_hold: Option<String>,
        /// Optional separate private fee payer (default: same as `--buyer-pay`).
        #[arg(long)]
        fee_payer: Option<String>,
        /// Mode 3B: do NOT witness the holding; publish ReceivePrint as a durable async credit
        /// using `async_destination` (requires a follow-up `receive-pending` tx).
        #[arg(long)]
        unpromoted: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Receive pending async messages for this wallet's private accounts (e.g. Mode 3B NFT print
    /// or native fee refunds), printing dry-run cost and actual tx hash.
    ReceivePending {
        #[arg(long)]
        nft_program: String,
        #[arg(long)]
        fee_payer: Option<String>,
        /// Only receive messages addressed to this program (`nft` or `native` or `all`).
        #[arg(long, default_value = "nft")]
        kind: String,
    },
    /// List pending async messages owned by this wallet.
    ListPending,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let url = url::Url::parse(&cli.sequencer)?;
    let host = url.host_str().unwrap_or("");
    if host != "127.0.0.1" && host != "localhost" && host != "::1" {
        bail!("mint-cli is local-chain only; refusing non-loopback RPC '{url}'");
    }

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
    let mut wallet =
        WalletCore::new_update_chain(config_path, storage_path, Some(overrides), &password)?;

    match cli.command {
        Command::ClockNow => {
            let block_id = wallet.get_last_block_id().await?;
            let block = wallet
                .get_block(block_id)
                .await?
                .ok_or_else(|| anyhow!("block {block_id} missing"))?;
            println!("block_id {block_id} timestamp_ms {}", block.header.timestamp);
            Ok(())
        }
        Command::Balance { account } => {
            let id = resolve(&wallet, &account)?;
            let bal = read_balance(&mut wallet, id).await?;
            println!("balance {id} {bal}");
            Ok(())
        }
        Command::RoomRead { room_program, room } => {
            let room_program = resolve(&wallet, &room_program)?;
            let room = resolve(&wallet, &room)?;
            let raw = public_actor_state(&wallet, room, room_program).await?;
            let state = RoomState::decode(&raw);
            println!(
                "room {room} total {} after_cutoff {} pending {:?}",
                state.total, state.after_cutoff, state.pending_bump
            );
            Ok(())
        }
        Command::RoomBump {
            room_program,
            room,
            count,
            cutoff_ms,
            payer,
            dry_run,
        } => {
            let room_program = resolve(&wallet, &room_program)?;
            let room = resolve(&wallet, &room)?;
            let payer = payer
                .as_deref()
                .map(|p| resolve(&wallet, p))
                .transpose()?
                .unwrap_or(room);
            let accounts = vec![
                identity(&wallet, room).select_program_actor_state(room_program),
                AccountIdentity::PublicNoSign(CLOCK_PROGRAM_ACCOUNT_ID)
                    .select_program_actor_state(clock_program_id())
                    .without_authorization(),
            ];
            let bytes = borsh::to_vec(&RoomMessage::Bump { count, cutoff_ms })?;
            print_public_dry_run(&mut wallet, accounts.clone(), 0, bytes.clone(), Some(payer)).await?;
            if dry_run {
                return Ok(());
            }
            let hash = wallet
                .send_pub_tx_paid_by(accounts, 0, bytes, Some(payer))
                .await
                .map_err(|e| anyhow!("{e}"))?;
            let block = finish(&mut wallet, hash).await?;
            let raw = public_actor_state(&wallet, room, room_program).await?;
            let state = RoomState::decode(&raw);
            println!(
                "room_bumped tx {hash} block {block} total {} after_cutoff {}",
                state.total, state.after_cutoff
            );
            Ok(())
        }
        Command::Init {
            mint_program,
            nft_program,
            room_program,
            room,
            staging,
            treasury,
            salt,
            name,
            supply,
            price,
            opening_time_ms,
            direct_master_pda,
            payer,
            dry_run,
        } => {
            let mint_program = resolve(&wallet, &mint_program)?;
            let nft_program = resolve(&wallet, &nft_program)?;
            let room_program = resolve(&wallet, &room_program)?;
            let room = resolve(&wallet, &room)?;
            let staging = resolve(&wallet, &staging)?;
            let treasury = resolve(&wallet, &treasury)?;
            let payer = payer
                .as_deref()
                .map(|p| resolve(&wallet, p))
                .transpose()?
                .unwrap_or(staging);
            let salt = unhex32(&salt)?;

            let cfg = config_pda(&mint_program, &salt);
            let def = definition_pda(&mint_program, &salt);
            let mstr = master_pda(&mint_program, &salt);
            println!("derived config_pda {cfg} definition_pda {def} master_pda {mstr}");

            let msg = MintMessage::Init {
                salt,
                name,
                printable_supply: supply,
                metadata: NftMetadata {
                    standard: MetadataStandard::Simple,
                    uri: "https://example.invalid/lp0001-s1.json".to_owned(),
                    creators: "lp0001-mint-s1".to_owned(),
                },
                price,
                treasury,
                room_actor: Actor::new(room, room_program),
                opening_time_ms,
                direct_master_pda,
            };
            let bytes = borsh::to_vec(&msg)?;

            let accounts = vec![
                identity(&wallet, staging).select_program_actor_state(mint_program),
                identity(&wallet, staging).select_program_actor_state(nft_program),
                AccountIdentity::PublicPda {
                    program: mint_program,
                    seed: config_seed(&salt),
                }
                .select_program_actor_state(mint_program)
                .without_authorization(),
                AccountIdentity::PublicPda {
                    program: mint_program,
                    seed: definition_seed(&salt),
                }
                .select_program_actor_state(nft_program)
                .without_authorization(),
                AccountIdentity::PublicPda {
                    program: mint_program,
                    seed: master_seed(&salt),
                }
                .select_program_actor_state(nft_program)
                .without_authorization(),
            ];

            print_public_dry_run(&mut wallet, accounts.clone(), 0, bytes.clone(), Some(payer)).await?;
            if dry_run {
                return Ok(());
            }
            let payer_before = read_balance(&mut wallet, payer).await?;
            let hash = wallet
                .send_pub_tx_paid_by(accounts, 0, bytes, Some(payer))
                .await
                .map_err(|e| anyhow!("{e}"))?;
            let block = finish(&mut wallet, hash).await?;
            let payer_after = read_balance(&mut wallet, payer).await?;
            let fee_paid = payer_before.saturating_sub(payer_after);

            let cfg_raw = public_actor_state(&wallet, cfg, mint_program).await?;
            let mstr_raw = public_actor_state(&wallet, mstr, nft_program).await?;
            let stg_raw = public_actor_state(&wallet, staging, nft_program).await?;
            println!("init_ok tx {hash} block {block} actual_fee {fee_paid}");
            println!("  config_state: {:?}", MintState::decode(&cfg_raw));
            println!(
                "  master_nft:   {:?}",
                (!mstr_raw.is_empty()).then(|| borsh::from_slice::<NftState>(&mstr_raw).ok())
            );
            println!(
                "  staging_nft:  {:?}",
                (!stg_raw.is_empty()).then(|| borsh::from_slice::<NftState>(&stg_raw).ok())
            );
            Ok(())
        }
        Command::ReadMint {
            mint_program,
            nft_program,
            salt,
        } => {
            let mint_program = resolve(&wallet, &mint_program)?;
            let nft_program = resolve(&wallet, &nft_program)?;
            let salt = unhex32(&salt)?;
            let cfg = config_pda(&mint_program, &salt);
            let def = definition_pda(&mint_program, &salt);
            let mstr = master_pda(&mint_program, &salt);
            let cfg_raw = public_actor_state(&wallet, cfg, mint_program).await?;
            let def_raw = public_actor_state(&wallet, def, nft_program).await?;
            let mstr_raw = public_actor_state(&wallet, mstr, nft_program).await?;
            let block_id = wallet.get_last_block_id().await?;
            let block = wallet.get_block(block_id).await?.unwrap();
            println!(
                "block {block_id} timestamp_ms {}",
                block.header.timestamp
            );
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
        Command::ClaimPublic {
            mint_program,
            nft_program,
            salt,
            buyer,
            holding,
            payer,
            dry_run,
        } => {
            let mint_program = resolve(&wallet, &mint_program)?;
            let nft_program = resolve(&wallet, &nft_program)?;
            let salt = unhex32(&salt)?;
            let buyer = resolve(&wallet, &buyer)?;
            let holding = holding
                .as_deref()
                .map(|h| resolve(&wallet, h))
                .transpose()?
                .unwrap_or(buyer);
            let payer = payer
                .as_deref()
                .map(|p| resolve(&wallet, p))
                .transpose()?
                .unwrap_or(buyer);

            let cfg = config_pda(&mint_program, &salt);
            let cfg_raw = public_actor_state(&wallet, cfg, mint_program).await?;
            let state =
                MintState::decode(&cfg_raw).ok_or_else(|| anyhow!("mint config {cfg} is empty"))?;

            let accounts = vec![
                AccountIdentity::PublicPda {
                    program: mint_program,
                    seed: config_seed(&salt),
                }
                .select_program_actor_state(mint_program)
                .without_authorization(),
                AccountIdentity::PublicNoSign(CLOCK_PROGRAM_ACCOUNT_ID)
                    .select_program_actor_state(clock_program_id())
                    .without_authorization(),
                AccountIdentity::PublicNoSign(state.room_actor.account_id)
                    .select_program_actor_state(state.room_actor.program_account_id)
                    .without_authorization(),
                identity(&wallet, buyer).balance(),
                AccountIdentity::PublicNoSign(state.treasury)
                    .balance()
                    .without_authorization(),
                AccountIdentity::PublicPda {
                    program: mint_program,
                    seed: master_seed(&salt),
                }
                .select_program_actor_state(nft_program)
                .without_authorization(),
                AccountIdentity::PublicNoSign(holding)
                    .select_program_actor_state(nft_program)
                    .without_authorization(),
            ];
            let bytes = borsh::to_vec(&MintMessage::Claim {
                payer: buyer,
                to: holding,
            })?;

            print_public_dry_run(&mut wallet, accounts.clone(), 0, bytes.clone(), Some(payer)).await?;
            if dry_run {
                return Ok(());
            }

            let buyer_before = read_balance(&mut wallet, buyer).await?;
            let payer_before = read_balance(&mut wallet, payer).await?;
            let treasury_before = read_balance(&mut wallet, state.treasury).await?;

            let hash = wallet
                .send_pub_tx_paid_by(accounts, 0, bytes, Some(payer))
                .await
                .map_err(|e| anyhow!("{e}"))?;
            let block = finish(&mut wallet, hash).await?;

            let buyer_after = read_balance(&mut wallet, buyer).await?;
            let payer_after = read_balance(&mut wallet, payer).await?;
            let treasury_after = read_balance(&mut wallet, state.treasury).await?;
            let fee_paid = if payer == buyer {
                buyer_before
                    .saturating_sub(buyer_after)
                    .saturating_sub(state.price)
            } else {
                payer_before.saturating_sub(payer_after)
            };
            let hold_raw = public_actor_state(&wallet, holding, nft_program).await?;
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
        Command::ClaimPrivate {
            mint_program,
            nft_program,
            salt,
            buyer_pay,
            buyer_hold,
            fee_payer,
            unpromoted,
            dry_run,
        } => {
            let mint_program = resolve(&wallet, &mint_program)?;
            let nft_program = resolve(&wallet, &nft_program)?;
            let salt = unhex32(&salt)?;
            let buyer_pay = resolve(&wallet, &buyer_pay)?;
            let buyer_hold = buyer_hold
                .as_deref()
                .map(|h| resolve(&wallet, h))
                .transpose()?
                .unwrap_or(buyer_pay);
            let fee_payer = fee_payer
                .as_deref()
                .map(|p| resolve(&wallet, p))
                .transpose()?
                .unwrap_or(buyer_pay);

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

            let cfg = config_pda(&mint_program, &salt);
            let cfg_raw = public_actor_state(&wallet, cfg, mint_program).await?;
            let state =
                MintState::decode(&cfg_raw).ok_or_else(|| anyhow!("mint config {cfg} is empty"))?;

            let opening_pay = random32()?;
            let opening_hold = random32()?;
            let payer_alias = buyer_pay.blinded(&opening_pay);
            let hold_alias = buyer_hold.blinded(&opening_hold);
            println!(
                "private claim mode={} payer_alias={payer_alias} hold_alias={hold_alias}",
                if unpromoted { "unpromoted_async" } else { "promoted_same_tx" }
            );

            let mut pay_mention = pay_identity.balance();
            pay_mention.address_openings.insert(opening_pay);

            let mut hold_mention = hold_identity
                .select_program_actor_state(nft_program)
                .without_authorization();
            hold_mention.address_openings.insert(opening_hold);

            let mut accounts = vec![
                AccountIdentity::PublicPda {
                    program: mint_program,
                    seed: config_seed(&salt),
                }
                .select_program_actor_state(mint_program)
                .without_authorization(),
                AccountIdentity::PublicNoSign(CLOCK_PROGRAM_ACCOUNT_ID)
                    .select_program_actor_state(clock_program_id())
                    .without_authorization(),
                AccountIdentity::PublicNoSign(state.room_actor.account_id)
                    .select_program_actor_state(state.room_actor.program_account_id)
                    .without_authorization(),
                AccountIdentity::PublicNoSign(state.treasury)
                    .balance()
                    .without_authorization(),
                AccountIdentity::PublicPda {
                    program: mint_program,
                    seed: master_seed(&salt),
                }
                .select_program_actor_state(nft_program)
                .without_authorization(),
                pay_mention,
            ];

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
            let prog_catalog = build_catalog(
                &wallet,
                &[
                    mint_program,
                    nft_program,
                    state.room_actor.program_account_id,
                    clock_program_id(),
                ],
            )
            .await?;

            // Dry run first to capture exact cycles, wire bytes, fee_at_head, reserve.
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
                Err(ExecutionFailureKind::DryRun(report)) => println!("{report}"),
                Err(e) => bail!("simulation failed: {e}"),
                Ok(_) => bail!("dry run unexpectedly sent tx"),
            }
            if dry_run {
                return Ok(());
            }

            let treasury_before = read_balance(&mut wallet, state.treasury).await?;
            let pay_before = read_balance(&mut wallet, buyer_pay).await?;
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
            let block = finish(&mut wallet, hash).await?;

            wallet.sync_to_latest_block().await?;
            let treasury_after = read_balance(&mut wallet, state.treasury).await?;
            let pay_after = read_balance(&mut wallet, buyer_pay).await?;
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
        Command::ReceivePending {
            nft_program,
            fee_payer,
            kind,
        } => {
            let nft_program = resolve(&wallet, &nft_program)?;
            if let Some(p) = fee_payer.as_deref() {
                let id = resolve(&wallet, p)?;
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
            let prog_catalog = build_catalog(&wallet, &[nft_program]).await?;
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
            println!("receiving {} pending message(s) (kind={kind})", pending.len());
            // First dry-run each pending message on a fresh list, then send.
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
                let block = finish(&mut wallet, hash).await?;
                println!("  received pos {pos} tx {hash} block {block}");
            }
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
    let sim = wallet.send_pub_tx_paid_by(accounts, root, bytes, payer).await;
    wallet.set_dry_run(false);
    match sim {
        Err(ExecutionFailureKind::DryRun(report)) => {
            println!("{report}");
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

async fn finish(wallet: &mut Wallet, hash: HashType) -> Result<u64> {
    println!("submitted {hash}");
    let (tx, block_id) = wallet
        .poll_transaction(hash)
        .await
        .context("transaction not included")?;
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
        Ok(view
            .and_then(|a| a.data.native_balance().ok())
            .unwrap_or(0))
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

fn identity(wallet: &Wallet, account: AccountId) -> AccountIdentity {
    if let Some(private) = wallet.resolve_private_account(account) {
        return private;
    }
    if wallet
        .storage()
        .key_chain()
        .public_account_ids()
        .any(|(id, _)| id == account)
    {
        AccountIdentity::Public(account)
    } else {
        AccountIdentity::PublicNoSign(account)
    }
}

fn resolve(wallet: &Wallet, raw: &str) -> Result<AccountId> {
    let raw = raw.trim();
    if let Some(AccountIdWithPrivacy::Public(id) | AccountIdWithPrivacy::Private(id)) =
        wallet.storage().resolve_label(&Label::new(raw))
    {
        return Ok(id);
    }
    let t = raw
        .strip_prefix("Public/")
        .or_else(|| raw.strip_prefix("Private/"))
        .unwrap_or(raw);
    if let Some(h) = t.strip_prefix("0x") {
        return Ok(AccountId::new(unhex32(h)?));
    }
    if t.len() == 64 {
        if let Ok(b) = unhex32(t) {
            return Ok(AccountId::new(b));
        }
    }
    t.parse::<AccountId>()
        .map_err(|e| anyhow!("'{raw}' is not a wallet label or account id: {e}"))
}

fn unhex32(s: &str) -> Result<[u8; 32]> {
    let s = s.trim().strip_prefix("0x").unwrap_or(s.trim());
    if s.len() != 64 {
        bail!("expected 64 hex chars, got {}", s.len());
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)?;
    }
    Ok(out)
}

fn random32() -> Result<[u8; 32]> {
    use std::io::Read as _;
    let mut out = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut out)?;
    Ok(out)
}

#[allow(dead_code)]
fn _pda_seed_used(_: PdaSeed) {}
