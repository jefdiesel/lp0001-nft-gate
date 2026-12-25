// SPDX-License-Identifier: MIT OR Apache-2.0
//! Logos Pioneers mint program v4: mint v3 plus a **note** on each copy.
//!
//! A separate program build (guest bin `lp0001-mint-v4`); `mint.rs` and `mint_v3.rs` are
//! unchanged. `Init`, the config layout, the minter gate (see `mint_v3.rs` for how the program
//! knows the minter signed) and the claim order are v3's. `Claim` also carries `note`, which goes
//! verbatim into the copy's record (`CopyRecordV2`) in the same transaction that prints it.
//!
//! - The program gives the note no meaning and never changes it afterwards.
//! - Only a minter's word is kept: with `minter = None` a note must be empty, since anyone could
//!   write anything there.

use borsh::BorshDeserialize as _;
use lee_core::{
    account::{AccountId, Actor},
    native_token,
    program::{ReceiveInput, Response, SyncMessage},
};
use mint_core::{
    config_pda, config_seed, copy_pda, copy_seed, definition_pda, definition_seed, master_pda,
    master_seed,
    nft_wire::{NftMessage, NftMetadata},
    CopyRecordV2, MintInternalV4, MintMessageV4, MintStateV3, COPY_RECORD_V2_VERSION,
    MAX_DESCRIPTION_LEN, MAX_NOTE_LEN, MINT_STATE_V3_VERSION,
};

use crate::mint::NFT_PROGRAM;

/// Guest entry point for the mint v4 program.
pub fn handle_message(input: &ReceiveInput) -> Response {
    if input.from.is_none() {
        return root(input);
    }
    if input.from_own_program() {
        return internal(input);
    }
    panic!("mint: unexpected external message");
}

fn root(input: &ReceiveInput) -> Response {
    let message =
        MintMessageV4::try_from_slice(&input.message).expect("mint: root message must decode");
    match message {
        MintMessageV4::Init {
            salt,
            name,
            printable_supply,
            metadata,
            price,
            treasury,
            minter,
            description,
        } => init_root(
            input,
            InitArgs {
                salt,
                name,
                printable_supply,
                metadata,
                price,
                treasury,
                minter,
                description,
            },
        ),
        MintMessageV4::Claim { payer, to, note } => claim_root(input, payer, to, note),
    }
}

struct InitArgs {
    salt: [u8; 32],
    name: String,
    printable_supply: u128,
    metadata: NftMetadata,
    price: u128,
    treasury: AccountId,
    minter: Option<AccountId>,
    description: String,
}

fn init_root(input: &ReceiveInput, args: InitArgs) -> Response {
    assert!(input.is_authorized(), "mint: Init root must be authorized");
    assert!(
        args.description.len() <= MAX_DESCRIPTION_LEN,
        "mint: description is too long"
    );
    let staging = input.receiver.account_id;
    let mint_program = input.receiver.program_account_id;
    let cfg_seed = config_seed(&args.salt, &staging);
    let cfg_pda = config_pda(&mint_program, &args.salt, &staging);
    let staging_nft = Actor::new(staging, NFT_PROGRAM);
    let lent = input.grants.get(&staging_nft).copied();

    Response::keep_state().send(
        SyncMessage::new(
            Actor::new(cfg_pda, mint_program),
            &MintInternalV4::InitConfig {
                staging,
                salt: args.salt,
                name: args.name,
                printable_supply: args.printable_supply,
                metadata: args.metadata,
                price: args.price,
                treasury: args.treasury,
                minter: args.minter,
                description: args.description,
            },
        )
        .with_pda_seeds([cfg_seed])
        .with_grants(lent),
    )
}

fn internal(input: &ReceiveInput) -> Response {
    let message =
        MintInternalV4::try_from_slice(&input.message).expect("mint: internal message must decode");
    match message {
        MintInternalV4::InitConfig {
            staging,
            salt,
            name,
            printable_supply,
            metadata,
            price,
            treasury,
            minter,
            description,
        } => init_config(
            input,
            staging,
            InitArgs {
                salt,
                name,
                printable_supply,
                metadata,
                price,
                treasury,
                minter,
                description,
            },
        ),
        MintInternalV4::RecordCopy {
            holding,
            number,
            note,
        } => record_copy(input, holding, number, note),
    }
}

fn record_copy(input: &ReceiveInput, holding: AccountId, number: u64, note: Vec<u8>) -> Response {
    assert!(input.pre_state.is_empty(), "mint: copy already recorded");
    let mint_program = input.receiver.program_account_id;
    let from = input.from.expect("mint: RecordCopy needs a sender");
    assert_eq!(
        from.program_account_id, mint_program,
        "mint: RecordCopy must come from the mint program"
    );
    let config = from.account_id;
    assert_eq!(
        input.receiver.account_id,
        copy_pda(&mint_program, &config, &holding),
        "mint: RecordCopy must target the copy PDA"
    );
    assert!(number > 0, "mint: copy numbers start at 1");
    Response::set_state(
        CopyRecordV2 {
            version: COPY_RECORD_V2_VERSION,
            config,
            holding,
            number,
            note,
        }
        .encode(),
    )
}

fn init_config(input: &ReceiveInput, staging: AccountId, args: InitArgs) -> Response {
    assert!(
        input.pre_state.is_empty(),
        "mint: config already initialized"
    );
    let mint_program = input.receiver.program_account_id;
    assert_eq!(
        input.from,
        Some(Actor::new(staging, mint_program)),
        "mint: InitConfig must come from staging actor"
    );
    assert_eq!(
        input.receiver.account_id,
        config_pda(&mint_program, &args.salt, &staging),
        "mint: InitConfig must target config PDA"
    );
    assert!(
        args.description.len() <= MAX_DESCRIPTION_LEN,
        "mint: description is too long"
    );

    let salt = args.salt;
    let def_seed = definition_seed(&salt, &staging);
    let def_pda = definition_pda(&mint_program, &salt, &staging);
    let mstr_seed = master_seed(&salt, &staging);
    let mstr_pda = master_pda(&mint_program, &salt, &staging);

    let state = MintStateV3 {
        version: MINT_STATE_V3_VERSION,
        salt,
        staging,
        definition: def_pda,
        master: mstr_pda,
        price: args.price,
        treasury: args.treasury,
        name: args.name.clone(),
        uri: args.metadata.uri.clone(),
        supply: args.printable_supply,
        minted: 0,
        minter: args.minter,
        description: args.description,
    };

    // Same 1-transaction staging custody transfer as v2: NewDefinition (master: staging) ->
    // InitializeHolding(master PDA) -> Transfer(staging -> master PDA).
    let staging_nft = Actor::new(staging, NFT_PROGRAM);
    let staging_grant = input.grants.get(&staging_nft).copied();

    Response::set_state(state.encode())
        .send(
            SyncMessage::new(
                Actor::new(def_pda, NFT_PROGRAM),
                &NftMessage::NewDefinition {
                    name: args.name,
                    printable_supply: args.printable_supply,
                    metadata: args.metadata,
                    master: staging,
                },
            )
            .with_pda_seeds([def_seed])
            .with_grants(staging_grant),
        )
        .send(
            SyncMessage::new(
                Actor::new(mstr_pda, NFT_PROGRAM),
                &NftMessage::InitializeHolding {
                    definition: def_pda,
                },
            )
            .with_pda_seeds([mstr_seed]),
        )
        .send(
            SyncMessage::new(staging_nft, &NftMessage::Transfer { to: mstr_pda })
                .with_lent_grant(input),
        )
}

fn claim_root(input: &ReceiveInput, payer: AccountId, to: AccountId, note: Vec<u8>) -> Response {
    assert!(note.len() <= MAX_NOTE_LEN, "mint: note is too long");
    let mut state = MintStateV3::decode(&input.pre_state).expect("mint: config not initialized");

    // The minter gate, before anything is sent. Only a root call reaches here (see
    // `handle_message`), and a root's grants come only from the transaction's own signatures.
    if let Some(minter) = state.minter {
        assert!(
            payer == minter,
            "mint: only this collection's minter may claim"
        );
        assert!(
            input.grants.contains(&Actor::native_balance(minter)),
            "mint: the minter must sign the claim"
        );
    } else {
        assert!(note.is_empty(), "mint: a note needs a minter");
    }

    state.minted = state
        .minted
        .checked_add(1)
        .expect("mint: minted count overflows");

    let holding_actor = Actor::new(to, NFT_PROGRAM);

    // As v3: native Transfer (price > 0) -> optional folded InitializeHolding (when `to`'s NFT
    // grant is supplied) -> PrintNft -> RecordCopy. Any refusal reverts the whole transaction,
    // including `minted`.
    let mut response = Response::set_state(state.encode());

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

    if input.grants.contains(&holding_actor) {
        response = response.send(
            SyncMessage::new(
                holding_actor,
                &NftMessage::InitializeHolding {
                    definition: state.definition,
                },
            )
            .with_lent_grant(input),
        );
    }

    let config = input.receiver.account_id;
    let mint_program = input.receiver.program_account_id;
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
                &MintInternalV4::RecordCopy {
                    holding: to,
                    number: state.minted,
                    note,
                },
            )
            .with_pda_seeds([copy_seed(&config, &to)]),
        )
}
