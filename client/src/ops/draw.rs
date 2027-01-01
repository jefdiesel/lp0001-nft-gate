// SPDX-License-Identifier: MIT OR Apache-2.0
//! Claiming a copy of a random collection (helper 0.7.0): a mint v6 collection, whose program
//! records the block of each claim. Which piece a copy is, readers work out later from that block
//! and a drand round (`programs/mint/V6.md`); the helper only claims.
//!
//! A public send with a pinned gas limit and fee cap, like a prompt claim. What the program would
//! refuse is read from the chain first. Collections with a price, an allowlist or a limit for
//! each wallet are refused here, in plain words, before anything is sent.

use anyhow::{anyhow, bail, Result};
use lee_core::account::AccountId;
use mint_core::{
    config_pda, config_seed, copy_pda, copy_seed, master_seed,
    nft_wire::NftMetadata,
    v6::{draws_pda, draws_seed, DrawsPage, InitV6, MintMessageV6, MintStateV6, DRAWS_PER_PAGE},
    CopyRecordV2,
};
use serde::{Deserialize, Serialize};
use wallet::{AccountIdentity, ExecutionFailureKind, FeeParams};

use super::{
    ensure_fresh_public_account, holding_state, holds_public_key, measured, nothing_sent_words,
    pinned::PinnedSend, public_actor_state, read_balance, wait_landed, GuardedClient,
    GuardedWallet, HoldingState, MeasuredSend, PinnedPlan,
};

pub const HAS_PRICE: &str =
    "This collection has a price. This version claims free collections only.";
pub const HAS_LIST: &str =
    "This collection has an allowlist. This version can't claim from it yet.";
pub const HAS_LIMIT: &str =
    "This collection has a limit for each wallet. This version can't claim from it yet.";

#[derive(Debug, Clone)]
pub struct DrawClaimParams {
    pub mint_program: AccountId,
    pub nft_program: AccountId,
    pub mint_config: AccountId,
    /// A public account of this wallet, saved by the app before the send; `None` makes one.
    pub holding: Option<AccountId>,
    pub payer: AccountId,
    /// Test only: simulate the claim, report what it measured and send nothing.
    pub measure: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DrawClaimResult {
    pub holding: String,
    pub config: String,
    pub definition: String,
    pub copy_number: u64,
    /// "" when an earlier send of this claim had landed already (nothing sent now).
    pub tx: String,
    /// The block the claim's transaction is in.
    pub block: u64,
    /// The block its draws page keeps, which the draw uses: the same one. 0: not read.
    pub drawn_block: u64,
    pub fee_paid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<serde_json::Value>,
}

/// The `Init` of a free collection that is open to all.
pub(super) fn free_init(
    salt: [u8; 32],
    name: &str,
    supply: u128,
    metadata: NftMetadata,
    treasury: AccountId,
    description: &str,
) -> MintMessageV6 {
    MintMessageV6::Init(InitV6 {
        salt,
        name: name.to_owned(),
        printable_supply: supply,
        metadata,
        price: 0,
        treasury,
        description: description.to_owned(),
        allowlist: None,
        wallet_limit: 0,
    })
}

/// Why this version can't claim from a collection.
pub fn refused(state: &MintStateV6) -> Option<&'static str> {
    if state.price > 0 {
        Some(HAS_PRICE)
    } else if state.allowlist.is_some() {
        Some(HAS_LIST)
    } else if state.wallet_limit > 0 {
        Some(HAS_LIMIT)
    } else if u128::from(state.minted) >= state.copies() {
        Some("All copies are taken.")
    } else {
        None
    }
}

/// The two draws pages a claim names: the next claim's, and the one after it for when others come
/// first.
pub fn pages(minted: u64) -> Result<[u32; 2]> {
    let page = u32::try_from(minted / DRAWS_PER_PAGE)?;
    Ok([
        page,
        page.checked_add(1)
            .ok_or_else(|| anyhow!("page overflow"))?,
    ])
}

/// The number a copy record gives this holding.
fn number_in(raw: &[u8], config: &AccountId, holding: &AccountId) -> Option<u64> {
    CopyRecordV2::decode(raw)
        .filter(|r| r.config == *config && r.holding == *holding)
        .map(|r| r.number)
}

async fn drawn_block(
    wallet: &GuardedWallet,
    mint: AccountId,
    config: AccountId,
    number: u64,
) -> Option<u64> {
    let at = number.checked_sub(1)?;
    let page = u32::try_from(at / DRAWS_PER_PAGE).ok()?;
    let raw = public_actor_state(wallet, draws_pda(&mint, &config, page), mint)
        .await
        .ok()?;
    DrawsPage::decode(&raw)?
        .blocks
        .get(usize::try_from(at % DRAWS_PER_PAGE).ok()?)
        .copied()
}

pub async fn claim_drawn_copy(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: DrawClaimParams,
) -> Result<DrawClaimResult> {
    let (cfg, mint, nft) = (params.mint_config, params.mint_program, params.nft_program);
    let unread = |e: anyhow::Error| anyhow!("{}", nothing_sent_words(&e.to_string()));

    let state = MintStateV6::decode(
        &public_actor_state(wallet, cfg, mint)
            .await
            .map_err(unread)?,
    )
    .ok_or_else(|| anyhow!("Collection config {cfg} was not found on chain."))?;
    if config_pda(&mint, &state.salt, &state.staging) != cfg {
        bail!("Account {cfg} is not a valid config PDA of this mint program.");
    }
    let mut done = DrawClaimResult {
        config: cfg.to_string(),
        definition: state.definition.to_string(),
        fee_paid: "0".to_owned(),
        ..Default::default()
    };
    if let Some(holding) = params.holding {
        let record = public_actor_state(wallet, copy_pda(&mint, &cfg, &holding), mint)
            .await
            .map_err(unread)?;
        if !record.is_empty() {
            let number = number_in(&record, &cfg, &holding)
                .ok_or_else(|| anyhow!("The record of account {holding} doesn't read."))?;
            done.holding = holding.to_string();
            done.copy_number = number;
            done.drawn_block = drawn_block(wallet, mint, cfg, number).await.unwrap_or(0);
            return Ok(done);
        }
    }
    if let Some(why) = refused(&state) {
        bail!("{why}");
    }

    let holding = match params.holding {
        Some(id) if holds_public_key(wallet, id) => id,
        Some(id) => bail!("This wallet has no key for account {id}, so it can't open it."),
        None => ensure_fresh_public_account(wallet, Some(nft), Some(mint))
            .await?
            .account
            .parse::<AccountId>()?,
    };
    done.holding = holding.to_string();
    let held = public_actor_state(wallet, holding, nft)
        .await
        .map_err(unread)?;
    if !matches!(
        holding_state(&held, &state.definition),
        HoldingState::Empty | HoldingState::Open
    ) {
        bail!("Account {holding} already holds an NFT, so it can't hold this one.");
    }

    let own = |seed| {
        AccountIdentity::PublicPda {
            program: mint,
            seed,
        }
        .select_program_actor_state(mint)
        .without_authorization()
    };
    let [page, next] = pages(state.minted)?;
    let accounts = vec![
        own(config_seed(&state.salt, &state.staging)),
        AccountIdentity::PublicNoSign(state.definition)
            .select_program_actor_state(nft)
            .without_authorization(),
        AccountIdentity::PublicPda {
            program: mint,
            seed: master_seed(&state.salt, &state.staging),
        }
        .select_program_actor_state(nft)
        .without_authorization(),
        AccountIdentity::Public(holding).select_program_actor_state(nft),
        own(copy_seed(&cfg, &holding)),
        own(draws_seed(&cfg, page)),
        own(draws_seed(&cfg, next)),
        AccountIdentity::PublicNoSign(clock_core::CLOCK_PROGRAM_ACCOUNT_ID)
            .select_program_actor_state(clock_core::clock_account_id())
            .without_authorization(),
    ];
    let bytes = borsh::to_vec(&MintMessageV6::Claim {
        payer: params.payer,
        to: holding,
        allowance: 0,
        proof: Vec::new(),
    })?;

    if params.measure {
        wallet.set_dry_run(true);
        let length = bytes.len();
        let sim = wallet
            .send_pub_tx_paid_by(accounts, 0, bytes, Some(params.payer))
            .await;
        wallet.set_dry_run(false);
        let m: MeasuredSend = measured("draw claim", length, 0, sim);
        done.measured = Some(serde_json::to_value(m)?);
        return Ok(done);
    }

    let plan = PinnedPlan::read(wallet, client).await?;
    let send = PinnedSend::draw_claim(bytes.len());
    let before = plan.check_balance(wallet, params.payer, &[send]).await?;
    let tried = client.sends_tried();
    wallet.set_fee_params(plan.fee_params(client, &send).await);
    let sent = wallet
        .send_pub_tx_paid_by(accounts, 0, bytes, Some(params.payer))
        .await;
    wallet.set_fee_params(FeeParams::default());
    let hash = sent.map_err(|e: ExecutionFailureKind| {
        if client.sends_tried() == tried {
            anyhow!("The claim could not be made, and nothing went out: {e}")
        } else {
            anyhow!("Claim send failed: {e}")
        }
    })?;
    done.block = match wait_landed(wallet, client, hash).await? {
        (block, true) => bail!("{hash} included in block {block} but REVERTED"),
        (block, false) => block,
    };
    done.tx = hash.to_string();
    done.fee_paid = match read_balance(wallet, params.payer).await {
        Ok(left) => before.saturating_sub(left).to_string(),
        Err(_) => String::new(),
    };
    let record = public_actor_state(wallet, copy_pda(&mint, &cfg, &holding), mint).await;
    done.copy_number = record
        .ok()
        .and_then(|raw| number_in(&raw, &cfg, &holding))
        .unwrap_or(0);
    done.drawn_block = drawn_block(wallet, mint, cfg, done.copy_number)
        .await
        .unwrap_or(0);
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> AccountId {
        AccountId::new([n; 32])
    }

    fn state() -> MintStateV6 {
        MintStateV6 {
            version: 6,
            salt: [1; 32],
            staging: id(2),
            definition: id(3),
            master: id(4),
            price: 0,
            treasury: id(5),
            name: "Skulls".into(),
            uri: "cid://x".into(),
            supply: 1112,
            minted: 0,
            description: String::new(),
            allowlist: None,
            wallet_limit: 0,
        }
    }

    #[test]
    fn only_free_and_open_collections_are_claimed() {
        assert_eq!(refused(&state()), None);
        let with = |f: fn(&mut MintStateV6)| {
            let mut s = state();
            f(&mut s);
            refused(&s)
        };
        assert_eq!(with(|s| s.price = 1), Some(HAS_PRICE));
        assert_eq!(with(|s| s.allowlist = Some([0; 32])), Some(HAS_LIST));
        assert_eq!(with(|s| s.wallet_limit = 2), Some(HAS_LIMIT));
        assert_eq!(with(|s| s.minted = 1110), None);
        assert_eq!(with(|s| s.minted = 1111), Some("All copies are taken."));
    }

    #[test]
    fn a_claim_names_its_page_and_the_next() {
        assert_eq!(pages(0).unwrap(), [0, 1]);
        assert_eq!(pages(127).unwrap(), [0, 1]);
        assert_eq!(pages(128).unwrap(), [1, 2]);
        assert!(pages(u64::MAX).is_err());
    }

    #[test]
    fn the_messages_have_the_bytes_of_the_format() {
        let claim = borsh::to_vec(&MintMessageV6::Claim {
            payer: id(7),
            to: id(8),
            allowance: 0,
            proof: Vec::new(),
        })
        .unwrap();
        let wanted = [&[1_u8][..], &[7; 32], &[8; 32], &[0; 4], &[0; 4]].concat();
        assert_eq!(claim, wanted);
        let metadata = NftMetadata {
            standard: mint_core::nft_wire::MetadataStandard::Simple,
            uri: "u".into(),
            creators: "c".into(),
        };
        let init = borsh::to_vec(&free_init([1; 32], "N", 1112, metadata, id(5), "d")).unwrap();
        let wanted = [
            &[0_u8][..],
            &[1; 32],
            b"\x01\0\0\0N",
            &1112_u128.to_le_bytes(),
            b"\0\x01\0\0\0u\x01\0\0\0c",
            &[0; 16],
            &[5; 32],
            b"\x01\0\0\0d",
            &[0],
            &[0; 4],
        ]
        .concat();
        assert_eq!(init, wanted);
    }

    #[test]
    fn only_this_holdings_record_counts() {
        let raw = CopyRecordV2 {
            version: 2,
            config: id(1),
            holding: id(2),
            number: 7,
            note: Vec::new(),
        }
        .encode();
        assert_eq!(number_in(&raw, &id(1), &id(2)), Some(7));
        assert_eq!(number_in(&raw, &id(1), &id(3)), None);
        assert_eq!(number_in(&[], &id(1), &id(2)), None);
    }
}
