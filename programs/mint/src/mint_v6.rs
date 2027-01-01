// SPDX-License-Identifier: MIT OR Apache-2.0
//! Logos Pioneers mint program v6: random copies, and three options fixed at `Init`, each off by
//! default: an allowlist, a limit per wallet and a price. The format is in `programs/mint/V6.md`.
//!
//! A separate program build (guest bin `lp0001-mint-v6`); the earlier ones are unchanged.
//!
//! - Copies are numbered in claim order. Which piece a number gets is drawn by readers, from the
//!   block that holds the claim and a drand round that comes out after it. The program only keeps
//!   that block's id.
//! - A claim must be the transaction's own root call, so no other program can wrap it.
//! - Any refusal undoes the whole transaction: nothing is paid, counted or printed.

use borsh::BorshDeserialize as _;
use lee_core::{
    account::{AccountId, Actor},
    native_token,
    program::{ReceiveInput, Response, SyncMessage},
};
use mint_core::{
    config_pda, config_seed, copy_pda, copy_seed, definition_pda, definition_seed, master_pda,
    master_seed,
    nft_wire::NftMessage,
    v6::{
        allow_root, clock_actor, draws_page_of, draws_pda, draws_seed, wallet_pda, wallet_seed,
        ClockMessage, ClockReply, DrawsPage, InitV6, MintInternalV6, MintMessageV6, MintStateV6,
        WalletRecord, DRAWS_PAGE_VERSION, DRAWS_PER_PAGE, MAX_COPIES, MAX_PROOF_LEN,
        MINT_STATE_V6_VERSION, WALLET_RECORD_VERSION,
    },
    CopyRecordV2, COPY_RECORD_V2_VERSION, MAX_DESCRIPTION_LEN,
};

use crate::mint::NFT_PROGRAM;

/// Guest entry point for the mint v6 program.
pub fn handle_message(input: &ReceiveInput) -> Response {
    let Some(from) = input.from else {
        return match MintMessageV6::try_from_slice(&input.message)
            .expect("mint: root message must decode")
        {
            MintMessageV6::Init(init) => init_root(input, init),
            MintMessageV6::Claim {
                payer,
                to,
                allowance,
                proof,
            } => claim_root(input, payer, to, allowance, &proof),
        };
    };
    if from == clock_actor() {
        return take_block(input);
    }
    assert!(
        input.from_own_program(),
        "mint: unexpected external message"
    );
    match MintInternalV6::try_from_slice(&input.message)
        .expect("mint: internal message must decode")
    {
        MintInternalV6::InitConfig { staging, init } => init_config(input, from, staging, init),
        MintInternalV6::RecordCopy { holding, number } => {
            record_copy(input, from.account_id, holding, number)
        }
        MintInternalV6::RecordDraw { number } => record_draw(input, from.account_id, number),
        MintInternalV6::CountClaim { wallet, allowed } => {
            count_claim(input, from.account_id, wallet, allowed)
        }
    }
}

fn init_root(input: &ReceiveInput, init: InitV6) -> Response {
    assert!(input.is_authorized(), "mint: Init root must be authorized");
    let staging = input.receiver.account_id;
    let mint_program = input.receiver.program_account_id;
    let lent = input.grants.get(&Actor::new(staging, NFT_PROGRAM)).copied();
    Response::keep_state().send(
        SyncMessage::new(
            Actor::new(
                config_pda(&mint_program, &init.salt, &staging),
                mint_program,
            ),
            &MintInternalV6::InitConfig {
                staging,
                init: init.clone(),
            },
        )
        .with_pda_seeds([config_seed(&init.salt, &staging)])
        .with_grants(lent),
    )
}

fn init_config(input: &ReceiveInput, from: Actor, staging: AccountId, init: InitV6) -> Response {
    assert!(
        input.pre_state.is_empty(),
        "mint: config already initialized"
    );
    let mint_program = input.receiver.program_account_id;
    assert!(
        from == Actor::new(staging, mint_program),
        "mint: InitConfig must come from staging actor"
    );
    assert!(
        input.receiver.account_id == config_pda(&mint_program, &init.salt, &staging),
        "mint: InitConfig must target config PDA"
    );
    assert!(
        init.description.len() <= MAX_DESCRIPTION_LEN,
        "mint: description is too long"
    );
    assert!(
        (2..=MAX_COPIES + 1).contains(&init.printable_supply),
        "mint: a collection has 1 to 1000000 copies"
    );

    let definition = definition_pda(&mint_program, &init.salt, &staging);
    let master = master_pda(&mint_program, &init.salt, &staging);
    let state = MintStateV6 {
        version: MINT_STATE_V6_VERSION,
        salt: init.salt,
        staging,
        definition,
        master,
        price: init.price,
        treasury: init.treasury,
        name: init.name.clone(),
        uri: init.metadata.uri.clone(),
        supply: init.printable_supply,
        minted: 0,
        description: init.description,
        allowlist: init.allowlist,
        wallet_limit: init.wallet_limit,
    };

    // As v2 to v5: NewDefinition (master: staging) -> InitializeHolding(master PDA) ->
    // Transfer(staging -> master PDA).
    let staging_nft = Actor::new(staging, NFT_PROGRAM);
    Response::set_state(state.encode())
        .send(
            SyncMessage::new(
                Actor::new(definition, NFT_PROGRAM),
                &NftMessage::NewDefinition {
                    name: init.name,
                    printable_supply: init.printable_supply,
                    metadata: init.metadata,
                    master: staging,
                },
            )
            .with_pda_seeds([definition_seed(&init.salt, &staging)])
            .with_grants(input.grants.get(&staging_nft).copied()),
        )
        .send(
            SyncMessage::new(
                Actor::new(master, NFT_PROGRAM),
                &NftMessage::InitializeHolding { definition },
            )
            .with_pda_seeds([master_seed(&init.salt, &staging)]),
        )
        .send(
            SyncMessage::new(staging_nft, &NftMessage::Transfer { to: master })
                .with_lent_grant(input),
        )
}

fn claim_root(
    input: &ReceiveInput,
    payer: AccountId,
    to: AccountId,
    allowance: u32,
    proof: &[[u8; 32]],
) -> Response {
    let mut state = MintStateV6::decode(&input.pre_state).expect("mint: config not initialized");
    let config = input.receiver.account_id;
    let mint_program = input.receiver.program_account_id;

    assert!(u128::from(state.minted) < state.copies(), "mint: sold out");

    // A root call's grants come only from the transaction's own signatures (see `mint_v3.rs`).
    assert!(
        !state.payer_signs() || input.grants.contains(&Actor::native_balance(payer)),
        "mint: the payer must sign the claim"
    );

    // How many copies this wallet may claim in all.
    let mut allowed = u32::MAX;
    if let Some(root) = state.allowlist {
        assert!(allowance > 0, "mint: the allowance must be at least 1");
        assert!(
            proof.len() <= MAX_PROOF_LEN,
            "mint: the allowlist proof is too long"
        );
        assert!(
            allow_root(&payer, allowance, proof) == root,
            "mint: the payer is not on the allowlist with this allowance"
        );
        allowed = allowance;
    } else {
        assert!(
            allowance == 0 && proof.is_empty(),
            "mint: this collection has no allowlist"
        );
    }
    if state.wallet_limit > 0 {
        allowed = allowed.min(state.wallet_limit);
    }

    state.minted += 1;
    let number = state.minted;
    let mut response = Response::set_state(state.encode());

    if state.counts_wallets() {
        response = response.send(
            SyncMessage::new(
                Actor::new(wallet_pda(&mint_program, &config, &payer), mint_program),
                &MintInternalV6::CountClaim {
                    wallet: payer,
                    allowed,
                },
            )
            .with_pda_seeds([wallet_seed(&config, &payer)]),
        );
    }

    if state.price > 0 {
        response = response.send(
            SyncMessage::new(
                Actor::native_balance(payer),
                &native_token::Message::Transfer {
                    to: state.treasury,
                    amount: state.price,
                },
            )
            .with_lent_grant(input),
        );
    }

    let holding = Actor::new(to, NFT_PROGRAM);
    if input.grants.contains(&holding) {
        response = response.send(
            SyncMessage::new(
                holding,
                &NftMessage::InitializeHolding {
                    definition: state.definition,
                },
            )
            .with_lent_grant(input),
        );
    }

    let page = draws_page_of(number);
    response
        .send(
            SyncMessage::new(
                Actor::new(state.master, NFT_PROGRAM),
                &NftMessage::PrintNft { to },
            )
            .with_pda_seeds([master_seed(&state.salt, &state.staging)]),
        )
        .send(
            SyncMessage::new(
                Actor::new(copy_pda(&mint_program, &config, &to), mint_program),
                &MintInternalV6::RecordCopy {
                    holding: to,
                    number,
                },
            )
            .with_pda_seeds([copy_seed(&config, &to)]),
        )
        .send(
            SyncMessage::new(
                Actor::new(draws_pda(&mint_program, &config, page), mint_program),
                &MintInternalV6::RecordDraw { number },
            )
            .with_pda_seeds([draws_seed(&config, page)]),
        )
}

fn record_copy(
    input: &ReceiveInput,
    config: AccountId,
    holding: AccountId,
    number: u64,
) -> Response {
    assert!(input.pre_state.is_empty(), "mint: copy already recorded");
    assert!(
        input.receiver.account_id
            == copy_pda(&input.receiver.program_account_id, &config, &holding),
        "mint: RecordCopy must target the copy PDA"
    );
    Response::set_state(
        CopyRecordV2 {
            version: COPY_RECORD_V2_VERSION,
            config,
            holding,
            number,
            note: Vec::new(),
        }
        .encode(),
    )
}

fn count_claim(
    input: &ReceiveInput,
    config: AccountId,
    wallet: AccountId,
    allowed: u32,
) -> Response {
    assert!(
        input.receiver.account_id
            == wallet_pda(&input.receiver.program_account_id, &config, &wallet),
        "mint: CountClaim must target the wallet PDA"
    );
    let claimed = if input.pre_state.is_empty() {
        0
    } else {
        WalletRecord::decode(&input.pre_state)
            .expect("mint: wallet record must decode")
            .claimed
    };
    assert!(
        claimed < allowed,
        "mint: this wallet has claimed all it can"
    );
    Response::set_state(
        WalletRecord {
            version: WALLET_RECORD_VERSION,
            config,
            wallet,
            claimed: claimed + 1,
        }
        .encode(),
    )
}

/// Checks that claim `number` is the page's next one, then asks the clock; [`take_block`] gets the
/// answer in the same transaction and writes the entry.
fn record_draw(input: &ReceiveInput, config: AccountId, number: u64) -> Response {
    let page = draws_page_of(number);
    assert!(
        input.receiver.account_id == draws_pda(&input.receiver.program_account_id, &config, page),
        "mint: RecordDraw must target the draws page PDA"
    );
    let state = if input.pre_state.is_empty() {
        DrawsPage {
            version: DRAWS_PAGE_VERSION,
            config,
            page,
            blocks: Vec::new(),
        }
    } else {
        DrawsPage::decode(&input.pre_state).expect("mint: draws page must decode")
    };
    assert!(
        state.blocks.len() as u64 == (number - 1) % DRAWS_PER_PAGE,
        "mint: this claim is not the page's next one"
    );
    Response::set_state(state.encode()).send(SyncMessage::new(
        clock_actor(),
        &ClockMessage::ReadBlockId { granularity: 1 },
    ))
}

/// The clock's answer. Only a draws page asks it, and the clock answers only who asked.
fn take_block(input: &ReceiveInput) -> Response {
    let ClockReply::BlockId(before) =
        ClockReply::try_from_slice(&input.message).expect("mint: a clock reply must be a block id");
    let mut state =
        DrawsPage::decode(&input.pre_state).expect("mint: only a draws page reads the clock");
    assert!(
        (state.blocks.len() as u64) < DRAWS_PER_PAGE,
        "mint: the draws page is full"
    );
    // The clock moves at the end of a block, so it still shows the block before this one.
    state
        .blocks
        .push(before.checked_add(1).expect("mint: block id overflows"));
    Response::set_state(state.encode())
}
