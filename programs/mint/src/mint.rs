// SPDX-License-Identifier: MIT OR Apache-2.0
//! Logos Pioneers mint program handler.
//!
//! - `Init`: 1-transaction staging custody transfer (`NewDefinition { master: staging }` ->
//!   `InitializeHolding(master_pda)` -> `Transfer(staging -> master_pda)`). All three PDAs
//!   (`config`, `definition`, `master`) bind `(salt, staging)` so nobody can front-run `Init`
//!   for our salt. Stores price, treasury, collection name, art URI, and supply once; nothing
//!   in the config can change afterwards.
//! - `Claim`: depth-first sibling order (native LEZ `Transfer` only if `price > 0` -> optional
//!   folded `InitializeHolding` -> `PrintNft`). No clock read and no room dependency; claims stay
//!   open until the reference NFT program's supply runs out (`insufficient print balance`).
//!   v2: the same transaction also records which copy number `to` received, at
//!   `copy_pda(config, to)` (`RecordCopy`), so a collection can show a different picture per copy.

use borsh::BorshDeserialize as _;
use lee_core::{
    account::{AccountId, Actor},
    native_token,
    program::{ReceiveInput, Response, SyncMessage},
};
use mint_core::{
    config_pda, config_seed, copy_pda, copy_seed, definition_pda, definition_seed,
    deploy_constant_bytes32, master_pda, master_seed,
    nft_wire::{NftMessage, NftMetadata},
    CopyRecord, MintInternal, MintMessage, MintState, COPY_RECORD_VERSION, MINT_STATE_VERSION,
};

/// Pinned Logos reference NFT program account id (64 hex in `LP0001_NFT_PROGRAM`).
pub const NFT_PROGRAM: AccountId = AccountId::new(deploy_constant_bytes32(
    option_env!("LP0001_NFT_PROGRAM"),
    [0xAA; 32],
));

#[cfg(target_os = "zkvm")]
const _: () = assert!(
    option_env!("LP0001_NFT_PROGRAM").is_some(),
    "set LP0001_NFT_PROGRAM (64 hex) to the reference NFT program's account id"
);

/// Guest entry point for the Logos Pioneers mint program.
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
        MintMessage::try_from_slice(&input.message).expect("mint: root message must decode");
    match message {
        MintMessage::Init {
            salt,
            name,
            printable_supply,
            metadata,
            price,
            treasury,
        } => init_root(
            input,
            salt,
            name,
            printable_supply,
            metadata,
            price,
            treasury,
        ),
        MintMessage::Claim { payer, to } => claim_root(input, payer, to),
    }
}

#[allow(clippy::too_many_arguments)]
fn init_root(
    input: &ReceiveInput,
    salt: [u8; 32],
    name: String,
    printable_supply: u128,
    metadata: NftMetadata,
    price: u128,
    treasury: AccountId,
) -> Response {
    assert!(input.is_authorized(), "mint: Init root must be authorized");
    let staging = input.receiver.account_id;
    let mint_program = input.receiver.program_account_id;
    let cfg_seed = config_seed(&salt, &staging);
    let cfg_pda = config_pda(&mint_program, &salt, &staging);
    let staging_nft = Actor::new(staging, NFT_PROGRAM);
    let lent = input.grants.get(&staging_nft).copied();

    // Forward to the initializer-bound config PDA with its admission seed and the staging
    // account's NFT grant so InitConfig can run NewDefinition + InitializeHolding + Transfer
    // in one atomic transaction.
    Response::keep_state().send(
        SyncMessage::new(
            Actor::new(cfg_pda, mint_program),
            &MintInternal::InitConfig {
                staging,
                salt,
                name,
                printable_supply,
                metadata,
                price,
                treasury,
            },
        )
        .with_pda_seeds([cfg_seed])
        .with_grants(lent),
    )
}

fn internal(input: &ReceiveInput) -> Response {
    let message =
        MintInternal::try_from_slice(&input.message).expect("mint: internal message must decode");
    match message {
        MintInternal::InitConfig {
            staging,
            salt,
            name,
            printable_supply,
            metadata,
            price,
            treasury,
        } => init_config(
            input,
            staging,
            salt,
            name,
            printable_supply,
            metadata,
            price,
            treasury,
        ),
        MintInternal::RecordCopy { holding, number } => record_copy(input, holding, number),
    }
}

fn record_copy(input: &ReceiveInput, holding: AccountId, number: u64) -> Response {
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
        CopyRecord {
            version: COPY_RECORD_VERSION,
            config,
            holding,
            number,
        }
        .encode(),
    )
}

#[allow(clippy::too_many_arguments)]
fn init_config(
    input: &ReceiveInput,
    staging: AccountId,
    salt: [u8; 32],
    name: String,
    printable_supply: u128,
    metadata: NftMetadata,
    price: u128,
    treasury: AccountId,
) -> Response {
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
        config_pda(&mint_program, &salt, &staging),
        "mint: InitConfig must target config PDA"
    );

    let def_seed = definition_seed(&salt, &staging);
    let def_pda = definition_pda(&mint_program, &salt, &staging);
    let mstr_seed = master_seed(&salt, &staging);
    let mstr_pda = master_pda(&mint_program, &salt, &staging);

    let state = MintState {
        version: MINT_STATE_VERSION,
        salt,
        staging,
        definition: def_pda,
        master: mstr_pda,
        price,
        treasury,
        name: name.clone(),
        uri: metadata.uri.clone(),
        supply: printable_supply,
        minted: 0,
    };

    // 1-transaction staging custody transfer:
    // 1. Create the definition at `def_pda` (authorized by `def_seed`) with `master: staging`
    //    (authorized via the staging account's lent NFT grant).
    // 2. Initialize the empty NFT holding at `mstr_pda` (authorized directly by `mstr_seed`).
    // 3. Transfer master custody from `staging` (lent NFT grant) to `mstr_pda` (auto-promoted
    //    async credit in the same transaction because `nft(mstr_pda)` is a declared public actor).
    let staging_nft = Actor::new(staging, NFT_PROGRAM);
    let staging_grant = input.grants.get(&staging_nft).copied();

    Response::set_state(state.encode())
        .send(
            SyncMessage::new(
                Actor::new(def_pda, NFT_PROGRAM),
                &NftMessage::NewDefinition {
                    name,
                    printable_supply,
                    metadata,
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

fn claim_root(input: &ReceiveInput, payer: AccountId, to: AccountId) -> Response {
    let mut state = MintState::decode(&input.pre_state).expect("mint: config not initialized");
    state.minted = state
        .minted
        .checked_add(1)
        .expect("mint: minted count overflows");

    let holding_actor = Actor::new(to, NFT_PROGRAM);

    // Depth-first execution order:
    // 1. Native LEZ Transfer from `payer` to `treasury` (only when `price > 0`, lending payer's
    //    native balance grant).
    // 2. Optional InitializeHolding { definition } on `to` when buyer supplies the grant over
    //    `Actor(to, NFT_PROGRAM)` (idempotent; enables 1-tx claims for fresh private/public buyers).
    // 3. NFT PrintNft from `master` PDA to `to` (authorized by initializer-bound `master_seed`).
    //    If PrintNft refuses (e.g. sold out or recipient already holds an NFT), the entire atomic
    //    transaction reverts, including `state.minted` and any transfer.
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

    // 4. Record the copy number for `to` at its copy PDA (v2). A second claim into the same
    //    holding is refused by PrintNft above, and RecordCopy refuses to overwrite a record.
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
                &MintInternal::RecordCopy {
                    holding: to,
                    number: state.minted,
                },
            )
            .with_pda_seeds([copy_seed(&config, &to)]),
        )
}
