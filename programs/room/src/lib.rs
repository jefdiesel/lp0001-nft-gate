// SPDX-License-Identifier: MIT OR Apache-2.0
//! Logos Pioneers room program (LP-0001 consumer v3, rules v3).
//!
//! Keeps every check of the LP-0001 reference consumer (gate fact binding to pinned NFT program,
//! collection, zone, gate, submission id, actor, and per-actor nonce; `not_before`/`expires_at`
//! against the LEZ block clock and transaction timestamp window; actor signature) and adds:
//! - Optional UTF-8 message validation (0..=140 bytes, empty allowed, no control characters),
//! - Optional unique username validation (empty = none; otherwise LNS label rules: 1..=32 bytes of
//!   `a-z`, `0-9`, `-`, no leading/trailing `-`, no `--`; `"room: bad username"` on failure),
//! - one entry per gate slot, one per acting public account, and one per non-empty username
//!   (`"room: username taken"`) via marker PDAs,
//! - a singleton room state PDA tracking `total`, `cap` (`PIONEERS_ROOM_CAP`, default 1,111),
//!   `first_line` (`FIRST_LINE`, default 111), and the compile-time constants the program was built with,
//! - hard cap enforcement (`Act` refuses with `"room: full"` when `total == cap`),
//! - per-number entry record PDAs readable from LEZ with `getAccountView` alone (recording
//!   `number`, `actor`, `slot`, `block_time_ms`, `block_id`, `message`, and `username`),
//! - `RoomGated` events carrying `{ submission_id, slot, actor, nonce, expires_at, number, message, username }`,
//! - `ReadState` replies (`{ total, cap, first_line }`) for cross-program readers.

use borsh::BorshDeserialize as _;
use gate_core::{Bytes32, Outcome};
use gate_interface::GateMessage;
use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, ProgramEvent, ReceiveInput, Response, StateReply, SyncMessage},
};
use room_core::{
    actor_marker_pda, actor_marker_seed,
    clock_wire::{clock_actor, ClockMessage, ClockReply},
    deploy_constant_bytes32, deploy_constant_u64, entry_pda, entry_seed, room_gated_selector,
    room_state_pda, room_state_seed, sha256_parts, slot_marker_pda, slot_marker_seed,
    username_marker_pda, username_marker_seed, validate_message, validate_username, ActorMarker,
    EntryRecord, PendingAct, RoomActorState, RoomGated, RoomInternal, RoomMessage, RoomReadReply,
    RoomState, SlotMarker, UsernameMarker, DEFAULT_CLOCK_GRANULARITY_MS, DEFAULT_FIRST_LINE,
    DEFAULT_ROOM_CAP, DEFAULT_SUBMISSION_ID_HEX, ENTRY_RECORD_VERSION, MARKER_VERSION,
    ROOM_STATE_VERSION,
};

/// Pinned gate program account id (`LP0001_GATE`, 64 hex).
pub const GATE: AccountId = AccountId::new(deploy_constant_bytes32(
    option_env!("LP0001_GATE"),
    [0x6A; 32],
));

/// Pinned immutable gate image id (`LP0001_GATE_IMAGE_ID`, 64 hex).
pub const GATE_IMAGE_ID: Bytes32 =
    deploy_constant_bytes32(option_env!("LP0001_GATE_IMAGE_ID"), [0x6B; 32]);

/// Pinned Logos reference NFT program account id (`LP0001_NFT_PROGRAM`, 64 hex).
pub const NFT_PROGRAM: AccountId = AccountId::new(deploy_constant_bytes32(
    option_env!("LP0001_NFT_PROGRAM"),
    [0xAA; 32],
));

/// Pinned Logos Pioneers collection (NFT definition PDA) account id (`LP0001_COLLECTION`, 64 hex).
pub const COLLECTION: Bytes32 =
    deploy_constant_bytes32(option_env!("LP0001_COLLECTION"), [0xC0; 32]);

/// Pinned LP-0001 submission id (`LP0001_SUBMISSION_ID`, 64 hex; defaults to `sha256("lp-0001:names-wallet")`).
pub const SUBMISSION_ID: Bytes32 = deploy_constant_bytes32(
    option_env!("LP0001_SUBMISSION_ID"),
    deploy_constant_bytes32(Some(DEFAULT_SUBMISSION_ID_HEX), [0; 32]),
);

/// Pinned LEZ zone id (`LP0001_ZONE_ID`, 64 hex, RPC `getZoneId`).
pub const ZONE_ID: Bytes32 = deploy_constant_bytes32(option_env!("LP0001_ZONE_ID"), [0x2E; 32]);

/// Maximum number of room entries (`PIONEERS_ROOM_CAP`, default 1,111). Entry `cap + 1` is refused.
pub const ROOM_CAP: u64 = deploy_constant_u64(option_env!("PIONEERS_ROOM_CAP"), DEFAULT_ROOM_CAP);

/// Number of entries in "the first line" (`PIONEERS_FIRST_LINE`, default 111).
pub const FIRST_LINE: u64 =
    deploy_constant_u64(option_env!("PIONEERS_FIRST_LINE"), DEFAULT_FIRST_LINE);

/// Clock rounding granularity in ms (`PIONEERS_CLOCK_GRANULARITY_MS`, default 1 ms).
pub const CLOCK_GRANULARITY_MS: u64 = deploy_constant_u64(
    option_env!("PIONEERS_CLOCK_GRANULARITY_MS"),
    DEFAULT_CLOCK_GRANULARITY_MS,
);

const _: () = assert!(ROOM_CAP > 0, "room: PIONEERS_ROOM_CAP must be positive");

#[cfg(target_os = "zkvm")]
const _: () = assert!(
    option_env!("LP0001_GATE").is_some()
        && option_env!("LP0001_GATE_IMAGE_ID").is_some()
        && option_env!("LP0001_NFT_PROGRAM").is_some()
        && option_env!("LP0001_COLLECTION").is_some()
        && option_env!("LP0001_SUBMISSION_ID").is_some()
        && option_env!("LP0001_ZONE_ID").is_some(),
    "set LP0001_GATE, LP0001_GATE_IMAGE_ID, LP0001_NFT_PROGRAM, LP0001_COLLECTION, LP0001_SUBMISSION_ID, LP0001_ZONE_ID"
);

/// SHA-256 through `risc0_zkvm::sha`.
pub struct RiscZeroSha;

impl gate_core::Sha256 for RiscZeroSha {
    fn hash(parts: &[&[u8]]) -> Bytes32 {
        sha256_parts(parts)
    }
}

/// The initial [`RoomState`] constructed from this program's pinned compile-time constants.
#[must_use]
pub fn initial_room_state() -> RoomState {
    RoomState {
        version: ROOM_STATE_VERSION,
        total: 0,
        cap: ROOM_CAP,
        first_line: FIRST_LINE,
        gate: GATE,
        gate_image_id: GATE_IMAGE_ID,
        nft_program: NFT_PROGRAM,
        collection: AccountId::new(COLLECTION),
        submission_id: SUBMISSION_ID,
        zone_id: ZONE_ID,
    }
}

/// The binding a gate fact must carry for `actor` at `nonce` in `room_program`.
#[must_use]
pub fn expected_binding(room_program: &AccountId, actor: &AccountId, nonce: u64) -> Bytes32 {
    let context = gate_core::context_onchain::<RiscZeroSha>(
        &ZONE_ID,
        GATE.value(),
        room_program.value(),
        &SUBMISSION_ID,
        actor.value(),
        nonce,
    );
    gate_core::binding::<RiscZeroSha>(NFT_PROGRAM.value(), &COLLECTION, &context)
}

/// The gate actor of `slot`.
#[must_use]
pub fn slot_actor(slot: &Bytes32) -> Actor {
    Actor::new(AccountId::for_public_pda(&GATE, &PdaSeed::new(*slot)), GATE)
}

/// Guest entry point for the Logos Pioneers room program.
pub fn handle_message(input: &ReceiveInput) -> Response {
    if input.from.is_none() {
        return root(input);
    }
    if input.from_own_program() {
        return internal(input);
    }
    if input.receiver.account_id == room_state_pda(&input.receiver.program_account_id) {
        return external_read_state(input);
    }
    if input.from == Some(clock_actor()) {
        return clock_reply(input);
    }
    gate_reply(input)
}

fn root(input: &ReceiveInput) -> Response {
    let message = RoomMessage::try_from_slice(&input.message)
        .unwrap_or_else(|e| panic!("room: message must decode ({e})"));
    match message {
        RoomMessage::Act {
            slot,
            message,
            username,
        } => act_root(input, slot, message, username),
        RoomMessage::Init => init_root(input),
        RoomMessage::ReadState => panic!("room: ReadState is refused as a transaction root"),
    }
}

fn init_root(input: &ReceiveInput) -> Response {
    let room_program = input.receiver.program_account_id;
    let state_pda = room_state_pda(&room_program);
    Response::keep_state().send(
        SyncMessage::new(
            Actor::new(state_pda, room_program),
            &RoomInternal::InitState,
        )
        .with_pda_seeds([room_state_seed()]),
    )
}

fn act_root(input: &ReceiveInput, slot: [u8; 32], message: String, username: String) -> Response {
    if !input.is_authorized() {
        panic!("room: {}", Outcome::NotAuthorized.name());
    }
    let room_program = input.receiver.program_account_id;
    assert_ne!(
        input.receiver.account_id,
        room_state_pda(&room_program),
        "room: actor cannot be room state PDA"
    );
    if let Err(err) = validate_message(&message) {
        panic!("room: {err}");
    }
    if validate_username(&username).is_err() {
        panic!("room: bad username");
    }

    let state = RoomActorState::decode(&input.pre_state);
    assert!(state.pending.is_none(), "room: an Act is already pending");

    let next = RoomActorState {
        nonce: state.nonce,
        pending: Some(PendingAct {
            slot,
            message,
            username,
            clock_ms: None,
            block_id: None,
            fact: None,
        }),
    };

    // Depth-first order:
    // 1. Read block timestamp from LEZ clock (zero grants lent).
    // 2. Read block id from LEZ clock (zero grants lent).
    // 3. Read gate fact from slot PDA (zero grants lent).
    // 4. FinalizeAct on self (lends this actor's own grant).
    Response::set_state(next.encode())
        .send(SyncMessage::new(
            clock_actor(),
            &ClockMessage::ReadTimestamp {
                granularity: CLOCK_GRANULARITY_MS,
            },
        ))
        .send(SyncMessage::new(
            clock_actor(),
            &ClockMessage::ReadBlockId { granularity: 1 },
        ))
        .send(SyncMessage::new(slot_actor(&slot), &GateMessage::ReadState))
        .send(SyncMessage::new(input.receiver, &RoomInternal::FinalizeAct).with_lent_grant(input))
}

fn clock_reply(input: &ReceiveInput) -> Response {
    let mut state = RoomActorState::decode(&input.pre_state);
    let pending = state
        .pending
        .as_mut()
        .expect("room: unexpected clock reply");
    let reply = ClockReply::try_from_slice(&input.message).expect("room: clock reply must decode");
    match reply {
        ClockReply::Timestamp(now_ms) => {
            assert!(
                pending.clock_ms.is_none(),
                "room: duplicate clock timestamp reply"
            );
            pending.clock_ms = Some(now_ms);
        }
        ClockReply::BlockId(block_id) => {
            assert!(
                pending.block_id.is_none(),
                "room: duplicate clock block_id reply"
            );
            pending.block_id = Some(block_id);
        }
    }
    Response::set_state(state.encode())
}

fn gate_reply(input: &ReceiveInput) -> Response {
    let mut state = RoomActorState::decode(&input.pre_state);
    let pending = state.pending.as_mut().expect("room: unexpected message");
    assert!(
        input.from == Some(slot_actor(&pending.slot)),
        "room: the reply is not from the slot's gate actor"
    );
    assert!(pending.fact.is_none(), "room: duplicate gate reply");
    let reply = StateReply::try_from_slice(&input.message).expect("room: gate reply must decode");
    pending.fact = Some(reply.state.to_vec());
    Response::set_state(state.encode())
}

fn internal(input: &ReceiveInput) -> Response {
    let message =
        RoomInternal::try_from_slice(&input.message).expect("room: internal message must decode");
    match message {
        RoomInternal::InitState => init_state(input),
        RoomInternal::FinalizeAct => finalize_act(input),
        RoomInternal::MarkSlot {
            slot,
            actor,
            block_time_ms,
        } => mark_slot(input, slot, actor, block_time_ms),
        RoomInternal::MarkActor {
            actor,
            slot,
            block_time_ms,
        } => mark_actor(input, actor, slot, block_time_ms),
        RoomInternal::RecordEntry {
            actor,
            slot,
            nonce,
            expires_at,
            message,
            username,
            block_time_ms,
            block_id,
        } => record_entry(
            input,
            actor,
            slot,
            nonce,
            expires_at,
            message,
            username,
            block_time_ms,
            block_id,
        ),
        RoomInternal::WriteEntry(entry) => write_entry(input, entry),
        RoomInternal::MarkUsername {
            username,
            number,
            actor,
        } => mark_username(input, username, number, actor),
    }
}

fn init_state(input: &ReceiveInput) -> Response {
    let room_program = input.receiver.program_account_id;
    assert_eq!(
        input.receiver.account_id,
        room_state_pda(&room_program),
        "room: InitState must target room state PDA"
    );
    assert!(
        input.pre_state.is_empty(),
        "room: state already initialized"
    );
    Response::set_state(initial_room_state().encode())
}

fn finalize_act(input: &ReceiveInput) -> Response {
    assert_eq!(
        input.from,
        Some(input.receiver),
        "room: FinalizeAct must be sent by self"
    );
    if !input.is_authorized() {
        panic!("room: {}", Outcome::NotAuthorized.name());
    }
    let mut state = RoomActorState::decode(&input.pre_state);
    let pending = state
        .pending
        .take()
        .expect("room: FinalizeAct without pending Act");
    let now_ms = pending
        .clock_ms
        .expect("room: missing clock timestamp reply");
    let block_id = pending
        .block_id
        .expect("room: missing clock block_id reply");
    let fact_bytes = pending.fact.expect("room: missing gate reply");

    let room_program = input.receiver.program_account_id;
    let actor = input.receiver.account_id;
    let used_nonce = state.nonce;
    let expected = expected_binding(&room_program, &actor, used_nonce);

    match gate_core::check_detailed(&fact_bytes, &expected, Some(now_ms)) {
        (Outcome::Ok, Some(fact)) => {
            let next = RoomActorState {
                nonce: used_nonce.checked_add(1).expect("room: nonce overflows"),
                pending: None,
            };
            let slot_marker = slot_marker_pda(&room_program, &pending.slot);
            let actor_marker = actor_marker_pda(&room_program, &actor);
            let state_pda = room_state_pda(&room_program);

            Response::set_state(next.encode())
                .send(
                    SyncMessage::new(
                        Actor::new(slot_marker, room_program),
                        &RoomInternal::MarkSlot {
                            slot: pending.slot,
                            actor,
                            block_time_ms: now_ms,
                        },
                    )
                    .with_pda_seeds([slot_marker_seed(&pending.slot)]),
                )
                .send(
                    SyncMessage::new(
                        Actor::new(actor_marker, room_program),
                        &RoomInternal::MarkActor {
                            actor,
                            slot: pending.slot,
                            block_time_ms: now_ms,
                        },
                    )
                    .with_pda_seeds([actor_marker_seed(&actor)]),
                )
                .send(
                    SyncMessage::new(
                        Actor::new(state_pda, room_program),
                        &RoomInternal::RecordEntry {
                            actor,
                            slot: pending.slot,
                            nonce: used_nonce,
                            expires_at: fact.expires_at,
                            message: pending.message,
                            username: pending.username,
                            block_time_ms: now_ms,
                            block_id,
                        },
                    )
                    .with_pda_seeds([room_state_seed()]),
                )
                .try_timestamp_window(fact.not_before..fact.expires_at)
                .expect("room: fact window is empty")
        }
        (code, _) => panic!("room: {}", code.name()),
    }
}

fn mark_slot(
    input: &ReceiveInput,
    slot: [u8; 32],
    actor: AccountId,
    block_time_ms: u64,
) -> Response {
    let room_program = input.receiver.program_account_id;
    assert_eq!(
        input.from,
        Some(Actor::new(actor, room_program)),
        "room: MarkSlot must come from acting account"
    );
    assert_eq!(
        input.receiver.account_id,
        slot_marker_pda(&room_program, &slot),
        "room: MarkSlot must target slot marker PDA"
    );
    assert!(input.pre_state.is_empty(), "room: slot already entered");
    Response::set_state(
        SlotMarker {
            version: MARKER_VERSION,
            actor,
            block_time_ms,
        }
        .encode(),
    )
}

fn mark_actor(
    input: &ReceiveInput,
    actor: AccountId,
    slot: [u8; 32],
    block_time_ms: u64,
) -> Response {
    let room_program = input.receiver.program_account_id;
    assert_eq!(
        input.from,
        Some(Actor::new(actor, room_program)),
        "room: MarkActor must come from acting account"
    );
    assert_eq!(
        input.receiver.account_id,
        actor_marker_pda(&room_program, &actor),
        "room: MarkActor must target actor marker PDA"
    );
    assert!(input.pre_state.is_empty(), "room: actor already entered");
    Response::set_state(
        ActorMarker {
            version: MARKER_VERSION,
            slot,
            block_time_ms,
        }
        .encode(),
    )
}

#[allow(clippy::too_many_arguments)]
fn record_entry(
    input: &ReceiveInput,
    actor: AccountId,
    slot: [u8; 32],
    nonce: u64,
    expires_at: u64,
    message: String,
    username: String,
    block_time_ms: u64,
    block_id: u64,
) -> Response {
    let room_program = input.receiver.program_account_id;
    assert_eq!(
        input.from,
        Some(Actor::new(actor, room_program)),
        "room: RecordEntry must come from acting account"
    );
    assert_eq!(
        input.receiver.account_id,
        room_state_pda(&room_program),
        "room: RecordEntry must target room state PDA"
    );
    let mut state = RoomState::decode(&input.pre_state).unwrap_or_else(initial_room_state);
    assert!(state.total < state.cap, "room: full");
    let number = state.total.checked_add(1).expect("room: total overflows");
    state.total = number;

    let event = RoomGated {
        submission_id: SUBMISSION_ID,
        slot,
        actor,
        nonce,
        expires_at,
        number,
        message: message.clone(),
        username: username.clone(),
    };
    let entry = EntryRecord {
        version: ENTRY_RECORD_VERSION,
        number,
        actor,
        slot,
        block_time_ms,
        block_id,
        message,
        username: username.clone(),
    };

    let mut resp = Response::set_state(state.encode())
        .event(ProgramEvent {
            selector: room_gated_selector(),
            data: borsh::to_vec(&event).expect("borsh serialization is infallible"),
        })
        .send(
            SyncMessage::new(
                Actor::new(entry_pda(&room_program, number), room_program),
                &RoomInternal::WriteEntry(entry),
            )
            .with_pda_seeds([entry_seed(number)]),
        );
    if !username.is_empty() {
        let seed = username_marker_seed(&username);
        let marker_pda = username_marker_pda(&room_program, &username);
        resp = resp.send(
            SyncMessage::new(
                Actor::new(marker_pda, room_program),
                &RoomInternal::MarkUsername {
                    username,
                    number,
                    actor,
                },
            )
            .with_pda_seeds([seed]),
        );
    }
    resp
}

fn write_entry(input: &ReceiveInput, entry: EntryRecord) -> Response {
    let room_program = input.receiver.program_account_id;
    assert_eq!(
        input.from,
        Some(Actor::new(room_state_pda(&room_program), room_program)),
        "room: WriteEntry must come from room state PDA"
    );
    assert_eq!(
        input.receiver.account_id,
        entry_pda(&room_program, entry.number),
        "room: WriteEntry must target entry PDA"
    );
    assert!(input.pre_state.is_empty(), "room: entry already written");
    Response::set_state(entry.encode())
}

fn mark_username(
    input: &ReceiveInput,
    username: String,
    number: u64,
    actor: AccountId,
) -> Response {
    let room_program = input.receiver.program_account_id;
    assert_eq!(
        input.from,
        Some(Actor::new(room_state_pda(&room_program), room_program)),
        "room: MarkUsername must come from room state PDA"
    );
    if username.is_empty() || validate_username(&username).is_err() {
        panic!("room: bad username");
    }
    assert_eq!(
        input.receiver.account_id,
        username_marker_pda(&room_program, &username),
        "room: MarkUsername must target username marker PDA"
    );
    assert!(input.pre_state.is_empty(), "room: username taken");
    Response::set_state(
        UsernameMarker {
            version: MARKER_VERSION,
            number,
            actor,
        }
        .encode(),
    )
}

fn external_read_state(input: &ReceiveInput) -> Response {
    let room_program = input.receiver.program_account_id;
    assert_eq!(
        input.receiver.account_id,
        room_state_pda(&room_program),
        "room: ReadState must target room state PDA"
    );
    let message = RoomMessage::try_from_slice(&input.message)
        .unwrap_or_else(|e| panic!("room: message must decode ({e})"));
    match message {
        RoomMessage::ReadState => {
            let reader = input.from.expect("room: ReadState needs a sender");
            let (total, cap, first_line) = RoomState::decode(&input.pre_state)
                .map_or((0, ROOM_CAP, FIRST_LINE), |s| {
                    (s.total, s.cap, s.first_line)
                });
            let reply = RoomReadReply {
                total,
                cap,
                first_line,
            };
            Response::keep_state().send(SyncMessage::new(reader, &reply).with_lent_grant(input))
        }
        RoomMessage::Act { .. } | RoomMessage::Init => {
            panic!("room: only ReadState is accepted from another program")
        }
    }
}

#[cfg(test)]
mod tests;
