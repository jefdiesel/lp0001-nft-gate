// SPDX-License-Identifier: MIT OR Apache-2.0
//! The LP-0001 S1 mint program: owns an NFT collection's master via a program-derived account,
//! sells copies for native LEZ atomically, and enforces a close switch driven by LEZ's clock
//! program and another program's actor state (the stand-in room program).

use borsh::BorshDeserialize as _;
use lee_core::{
    account::{AccountId, Actor},
    native_token,
    program::{ReceiveInput, Response, StateReply, SyncMessage},
};
use mint_core::{
    clock_wire::{clock_actor, ClockMessage, ClockReply},
    config_pda, config_seed, definition_pda, definition_seed, deploy_constant_bytes32,
    deploy_constant_u64, master_pda, master_seed,
    nft_wire::{NftMessage, NftMetadata},
    ClosePolicy, CloseReason, MintInternal, MintMessage, MintState, PendingCheck, RoomMessage,
    RoomState, DEFAULT_CLOCK_GRANULARITY_MS, DEFAULT_MIN_AFTER_CUTOFF, DEFAULT_MIN_TOTAL,
    DEFAULT_OPEN_PERIOD_MS,
};

/// Pinned Logos reference NFT program account id (64 hex in `LP0001_NFT_PROGRAM`).
pub const NFT_PROGRAM: AccountId = AccountId::new(deploy_constant_bytes32(
    option_env!("LP0001_NFT_PROGRAM"),
    [0xAA; 32],
));

/// Opening time constant (ms since epoch). When `MINT_OPENING_TIME_MS` is set to a non-zero
/// value at guest build time, it pins the opening time immutably; when 0 (native tests),
/// `Init.opening_time_ms` is used.
pub const OPENING_TIME_MS: u64 = deploy_constant_u64(option_env!("MINT_OPENING_TIME_MS"), 0);

/// Unconditional open window after `opening_time_ms` (default: 31 days; override with
/// `MINT_OPEN_PERIOD_MS` for short-period testing).
pub const OPEN_PERIOD_MS: u64 =
    deploy_constant_u64(option_env!("MINT_OPEN_PERIOD_MS"), DEFAULT_OPEN_PERIOD_MS);

/// Minimum entries landed after day 31 (with `MIN_TOTAL`) required to close claims.
pub const MIN_AFTER_CUTOFF: u64 =
    deploy_constant_u64(option_env!("MINT_MIN_AFTER_CUTOFF"), DEFAULT_MIN_AFTER_CUTOFF);

/// Minimum total entries (with `MIN_AFTER_CUTOFF`) required to close claims.
pub const MIN_TOTAL: u64 = deploy_constant_u64(option_env!("MINT_MIN_TOTAL"), DEFAULT_MIN_TOTAL);

/// Clock timestamp rounding granularity in milliseconds.
pub const CLOCK_GRANULARITY_MS: u64 = deploy_constant_u64(
    option_env!("MINT_CLOCK_GRANULARITY_MS"),
    DEFAULT_CLOCK_GRANULARITY_MS,
);

#[cfg(target_os = "zkvm")]
const _: () = assert!(
    option_env!("LP0001_NFT_PROGRAM").is_some(),
    "set LP0001_NFT_PROGRAM (64 hex) to the reference NFT program's account id"
);

#[must_use]
pub const fn close_policy(opening_time_ms: u64) -> ClosePolicy {
    ClosePolicy {
        opening_time_ms,
        open_period_ms: OPEN_PERIOD_MS,
        min_after_cutoff: MIN_AFTER_CUTOFF,
        min_total: MIN_TOTAL,
        clock_granularity_ms: CLOCK_GRANULARITY_MS,
    }
}

/// Guest entry point for the mint program.
pub fn handle_message(input: &ReceiveInput) -> Response {
    if input.from.is_none() {
        return root(input);
    }
    if input.from_own_program() {
        return internal(input);
    }
    external_reply(input)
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
            room_actor,
            opening_time_ms,
            direct_master_pda,
        } => init_root(
            input,
            salt,
            name,
            printable_supply,
            metadata,
            price,
            treasury,
            room_actor,
            opening_time_ms,
            direct_master_pda,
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
    room_actor: Actor,
    opening_time_ms: u64,
    direct_master_pda: bool,
) -> Response {
    assert!(input.is_authorized(), "mint: Init root must be authorized");
    let staging = input.receiver.account_id;
    let mint_program = input.receiver.program_account_id;
    let cfg_seed = config_seed(&salt);
    let cfg_pda = config_pda(&mint_program, &salt);
    let staging_nft = Actor::new(staging, NFT_PROGRAM);
    let lent = input.grants.get(&staging_nft).copied();

    // Forward to the config PDA with its admission seed and (for the staging path) the staging
    // account's NFT grant so InitConfig can run NewDefinition + Transfer in the same transaction.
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
                room_actor,
                opening_time_ms,
                direct_master_pda,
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
            room_actor,
            opening_time_ms,
            direct_master_pda,
        } => init_config(
            input,
            staging,
            salt,
            name,
            printable_supply,
            metadata,
            price,
            treasury,
            room_actor,
            opening_time_ms,
            direct_master_pda,
        ),
        MintInternal::VerifyOpen => verify_open(input),
    }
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
    room_actor: Actor,
    opening_time_ms: u64,
    direct_master_pda: bool,
) -> Response {
    assert!(input.pre_state.is_empty(), "mint: config already initialized");
    let mint_program = input.receiver.program_account_id;
    assert_eq!(
        input.receiver.account_id,
        config_pda(&mint_program, &salt),
        "mint: InitConfig must target config PDA"
    );
    assert_ne!(
        room_actor,
        clock_actor(),
        "mint: room actor must not be the clock actor"
    );
    assert_ne!(
        room_actor.program_account_id, mint_program,
        "mint: room actor must be another program"
    );
    assert_ne!(
        room_actor.program_account_id, NFT_PROGRAM,
        "mint: room actor must not be the NFT program"
    );

    let effective_opening_time = if OPENING_TIME_MS != 0 {
        OPENING_TIME_MS
    } else {
        opening_time_ms
    };

    let def_seed = definition_seed(&salt);
    let def_pda = definition_pda(&mint_program, &salt);
    let mstr_seed = master_seed(&salt);
    let mstr_pda = master_pda(&mint_program, &salt);

    let state = MintState {
        salt,
        definition: def_pda,
        master: mstr_pda,
        price,
        treasury,
        room_actor,
        opening_time_ms: effective_opening_time,
        minted: 0,
        pending_check: None,
    };

    let response = Response::set_state(state.encode());
    if direct_master_pda {
        // Q1 direct experiment: attempt NewDefinition { master: master_pda } directly by
        // attaching both PDA seeds. On LEZ v0.4.1, pda_seeds only authorizes delivery.envelope.to
        // (definition_pda), so NewDefinition cannot lend a grant over master_pda and init_master
        // panics with "master account must authorize its creation".
        return response.send(
            SyncMessage::new(
                Actor::new(def_pda, NFT_PROGRAM),
                &NftMessage::NewDefinition {
                    name,
                    printable_supply,
                    metadata,
                    master: mstr_pda,
                },
            )
            .with_pda_seeds([def_seed, mstr_seed]),
        );
    }

    // Working 1-tx pattern (same custody pattern as lez-programs AMM):
    // 1. Create the definition at `def_pda` (authorized by `def_seed`) with `master: staging`
    //    (authorized via the staging account's lent NFT grant).
    // 2. Initialize the empty NFT holding at `mstr_pda` (authorized directly by `mstr_seed`).
    // 3. Transfer the master from `staging` (lent NFT grant) to `mstr_pda` (auto-promoted async
    //    credit in the same transaction because `nft(mstr_pda)` is a declared public actor).
    let staging_nft = Actor::new(staging, NFT_PROGRAM);
    let staging_grant = input.grants.get(&staging_nft).copied();

    response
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
    assert!(state.pending_check.is_none(), "mint: claim already pending");

    state.pending_check = Some(PendingCheck {
        clock_ms: None,
        room: None,
    });

    // Depth-first LIFO execution order:
    // 1. ReadTimestamp from LEZ clock (no grants lent) -> clock_reply writes pending.clock_ms.
    // 2. ReadState from room_actor (no grants lent) -> room_reply writes pending.room.
    // 3. VerifyOpen on self -> asserts both replies arrived and close policy is open, clears
    //    pending_check, bumps minted. If closed, panics here BEFORE payment or print!
    // 4. Native LEZ Transfer from `payer` to `treasury` (lends payer's native balance grant).
    // 5. NFT PrintNft from `master` PDA to `to` (authorized by `master_seed`).
    let mut response = Response::set_state(state.encode())
        .send(SyncMessage::new(
            clock_actor(),
            &ClockMessage::ReadTimestamp {
                granularity: CLOCK_GRANULARITY_MS,
            },
        ))
        .send(SyncMessage::new(state.room_actor, &RoomMessage::ReadState))
        .send(SyncMessage::new(input.receiver, &MintInternal::VerifyOpen));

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

    response.send(
        SyncMessage::new(
            Actor::new(state.master, NFT_PROGRAM),
            &NftMessage::PrintNft { to },
        )
        .with_pda_seeds([master_seed(&state.salt)]),
    )
}

fn external_reply(input: &ReceiveInput) -> Response {
    let sender = input.from.expect("external reply has a sender");
    let mut state = MintState::decode(&input.pre_state).expect("mint: config not initialized");
    let pending = state
        .pending_check
        .as_mut()
        .expect("mint: unexpected external message");

    if sender == clock_actor() {
        assert!(pending.clock_ms.is_none(), "mint: duplicate clock reply");
        let reply =
            ClockReply::try_from_slice(&input.message).expect("mint: clock reply must decode");
        let ClockReply::Timestamp(now_ms) = reply else {
            panic!("mint: expected clock Timestamp reply");
        };
        pending.clock_ms = Some(now_ms);
        return Response::set_state(state.encode());
    }

    if sender == state.room_actor {
        assert!(pending.room.is_none(), "mint: duplicate room reply");
        let reply =
            StateReply::try_from_slice(&input.message).expect("mint: room reply must decode");
        let room = RoomState::decode(&reply.state);
        assert!(
            room.pending_bump.is_none(),
            "mint: room actor has an unfinished bump"
        );
        pending.room = Some((room.total, room.after_cutoff));
        return Response::set_state(state.encode());
    }

    panic!("mint: unexpected sender");
}

fn verify_open(input: &ReceiveInput) -> Response {
    assert_eq!(
        input.from,
        Some(input.receiver),
        "mint: VerifyOpen must be sent by self"
    );
    let mut state = MintState::decode(&input.pre_state).expect("mint: config not initialized");
    let pending = state
        .pending_check
        .take()
        .expect("mint: VerifyOpen without pending check");
    let now_ms = pending.clock_ms.expect("mint: missing clock reply");
    let (total, after_cutoff) = pending.room.expect("mint: missing room reply");
    let policy = close_policy(state.opening_time_ms);

    match policy.check_claim_open(now_ms, total, after_cutoff) {
        Ok(()) => {
            state.minted = state
                .minted
                .checked_add(1)
                .expect("mint: minted count overflows");
            Response::set_state(state.encode())
        }
        Err(CloseReason::NotYetOpen) => {
            panic!(
                "mint: not yet open (now {} < opening {})",
                now_ms, policy.opening_time_ms
            );
        }
        Err(CloseReason::ClosedAfterPeriod) => {
            panic!(
                "mint: closed (now {} >= cutoff {}, total {} >= {}, after_cutoff {} >= {})",
                now_ms,
                policy.cutoff_ms(),
                total,
                policy.min_total,
                after_cutoff,
                policy.min_after_cutoff
            );
        }
    }
}
