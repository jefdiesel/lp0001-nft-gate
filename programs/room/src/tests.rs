// SPDX-License-Identifier: MIT OR Apache-2.0
use std::collections::{BTreeMap, BTreeSet};

use borsh::BorshDeserialize as _;
use gate_core::Fact;
use gate_interface::ConsumerState;
use lee_core::{
    account::{AccountData, AccountId, Actor, ActorState},
    execution_state::{
        Authority, ExecutionEnvironment, ExecutionError, PublicExecutionContext, TransactionEntry,
        TransitionView, WholeExecution,
    },
    program::{PdaSeed, ProgramEvent, ReceiveInput, Response, SyncMessage, Transition},
    RootCall,
};
use room_core::{
    actor_marker_pda,
    clock_wire::{self, ClockMessage, ClockReply},
    entry_pda, room_gated_selector, room_state_pda, slot_marker_pda, username_marker_pda,
    validate_label, validate_message_bytes, validate_username, EntryRecord, MessageError,
    RoomActorState, RoomGated, RoomMessage, RoomReadReply, RoomState, UsernameError,
    UsernameMarker, DEFAULT_FIRST_LINE, DEFAULT_ROOM_CAP, ENTRY_RECORD_VERSION, MARKER_VERSION,
    MAX_MESSAGE_BYTES, MAX_USERNAME_BYTES, ROOM_STATE_VERSION,
};

use crate::{
    expected_binding, handle_message, initial_room_state, slot_actor, RiscZeroSha, COLLECTION,
    FIRST_LINE, GATE, GATE_IMAGE_ID, NFT_PROGRAM, ROOM_CAP, SUBMISSION_ID, ZONE_ID,
};

const ROOM_PROGRAM: AccountId = AccountId::new([0x22; 32]);
const READER_PROGRAM: AccountId = AccountId::new([0x99; 32]);
const CALLER: AccountId = AccountId::new([0x33; 32]);
const ACTOR1: AccountId = AccountId::new([0xA1; 32]);
const ACTOR2: AccountId = AccountId::new([0xA2; 32]);
const ACTOR3: AccountId = AccountId::new([0xA3; 32]);
const SLOT1: [u8; 32] = [0x51; 32];
const SLOT2: [u8; 32] = [0x52; 32];
const SLOT3: [u8; 32] = [0x53; 32];
const NB: u64 = 1_763_500_200_000;
const TTL: u64 = 3_600_000;

struct RoomTestChain {
    accounts: BTreeMap<AccountId, AccountData>,
    admitted: BTreeSet<AccountId>,
    now_ms: u64,
    block_id: u64,
    last_events: Vec<ProgramEvent>,
    last_reply: Option<RoomReadReply>,
}

impl RoomTestChain {
    fn new(now_ms: u64) -> Self {
        let mut accounts: BTreeMap<AccountId, AccountData> = BTreeMap::new();
        let mut admitted = BTreeSet::new();

        let clock = clock_wire::clock_actor();
        let clock_state = clock_core::ClockAccountData {
            block_id: 20_412,
            timestamp: now_ms,
        }
        .to_bytes();
        accounts
            .entry(clock.account_id)
            .or_default()
            .set_actor_state(clock.program_account_id, clock_state.into());
        admitted.insert(clock.account_id);

        for acct in [CALLER, ACTOR1, ACTOR2, ACTOR3] {
            admitted.insert(acct);
        }

        Self {
            accounts,
            admitted,
            now_ms,
            block_id: 20_412,
            last_events: Vec::new(),
            last_reply: None,
        }
    }

    fn set_time(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        self.block_id += 1;
        let clock = clock_wire::clock_actor();
        let clock_state = clock_core::ClockAccountData {
            block_id: self.block_id,
            timestamp: now_ms,
        }
        .to_bytes();
        self.accounts
            .entry(clock.account_id)
            .or_default()
            .set_actor_state(clock.program_account_id, clock_state.into());
    }

    fn set_room_state(&mut self, state: &RoomState) {
        let pda = room_state_pda(&ROOM_PROGRAM);
        self.accounts
            .entry(pda)
            .or_default()
            .set_actor_state(ROOM_PROGRAM, state.encode().into());
        self.admitted.insert(pda);
    }

    fn set_gate_slot_bytes(&mut self, slot: &[u8; 32], bytes: Vec<u8>) {
        let pda = AccountId::for_public_pda(&GATE, &PdaSeed::new(*slot));
        self.accounts
            .entry(pda)
            .or_default()
            .set_actor_state(GATE, bytes.into());
        self.admitted.insert(pda);
    }

    fn plant_fact(&mut self, slot: &[u8; 32], binding: [u8; 32], not_before: u64, ttl: u64) {
        let fact = Fact {
            binding,
            not_before,
            expires_at: not_before + ttl,
        };
        self.set_gate_slot_bytes(slot, fact.encode().to_vec());
    }

    fn plant_valid_fact(&mut self, slot: &[u8; 32], actor: AccountId, nonce: u64, not_before: u64) {
        let binding = expected_binding(&ROOM_PROGRAM, &actor, nonce);
        self.plant_fact(slot, binding, not_before, TTL);
    }

    fn actor_state(&self, account: AccountId, program: AccountId) -> Vec<u8> {
        self.accounts
            .get(&account)
            .map(|d| d.actor_state(program).to_vec())
            .unwrap_or_default()
    }

    fn run_raw_tx(
        &mut self,
        root_to: Actor,
        raw_message: Vec<u8>,
        actors: Vec<(Actor, Authority)>,
        signers: Vec<AccountId>,
    ) -> Result<(), String> {
        let ctx = PublicExecutionContext::new(actors, signers);
        let entry = TransactionEntry::Sync(RootCall {
            to: root_to,
            message: raw_message,
        });
        let exec =
            WholeExecution::new(ctx, entry, Vec::new(), None, &[]).map_err(|e| format!("{e:?}"))?;

        struct Env<'a> {
            chain: &'a RoomTestChain,
            captured_reply: Option<RoomReadReply>,
        }
        #[derive(Debug)]
        enum EnvErr {
            Exec(ExecutionError),
            Program(String),
        }
        impl From<ExecutionError> for EnvErr {
            fn from(e: ExecutionError) -> Self {
                Self::Exec(e)
            }
        }
        impl ExecutionEnvironment for Env<'_> {
            type Error = EnvErr;

            fn handle_message(
                &mut self,
                input: &ReceiveInput,
                _view: &TransitionView<'_>,
            ) -> Result<Transition, Self::Error> {
                let p = input.receiver.program_account_id;
                if p == clock_wire::clock_program_id() {
                    let msg: clock_core::Message = borsh::from_slice(&input.message)
                        .map_err(|e| EnvErr::Program(e.to_string()))?;
                    let data = clock_core::ClockAccountData::from_bytes(&input.pre_state);
                    let sender = input.from.expect("clock read needs sender");
                    let resp = match msg {
                        clock_core::Message::ReadTimestamp { granularity } => {
                            let rounded = data.timestamp - data.timestamp % granularity;
                            Response::keep_state().send(
                                SyncMessage::new(sender, &clock_core::Reply::Timestamp(rounded))
                                    .with_lent_grant(input),
                            )
                        }
                        clock_core::Message::ReadBlockId { granularity } => {
                            let rounded = data.block_id - data.block_id % granularity;
                            Response::keep_state().send(
                                SyncMessage::new(sender, &clock_core::Reply::BlockId(rounded))
                                    .with_lent_grant(input),
                            )
                        }
                        other => {
                            return Err(EnvErr::Program(format!("unsupported clock {other:?}")))
                        }
                    };
                    return Ok(resp.into_transition(input.clone()));
                }
                if p == READER_PROGRAM {
                    if input.from.is_none() {
                        return Ok(Response::keep_state()
                            .send_sync(
                                Actor::new(room_state_pda(&ROOM_PROGRAM), ROOM_PROGRAM),
                                &RoomMessage::ReadState,
                            )
                            .into_transition(input.clone()));
                    }
                    let reply = RoomReadReply::try_from_slice(&input.message)
                        .map_err(|e| EnvErr::Program(e.to_string()))?;
                    self.captured_reply = Some(reply);
                    return Ok(Response::keep_state().into_transition(input.clone()));
                }

                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if p == ROOM_PROGRAM {
                        handle_message(input)
                    } else if p == GATE {
                        gate_program::handle_message(input)
                    } else {
                        panic!("unknown test program {p}");
                    }
                }));
                match res {
                    Ok(response) => Ok(response.into_transition(input.clone())),
                    Err(payload) => {
                        let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                            (*s).to_owned()
                        } else if let Some(s) = payload.downcast_ref::<String>() {
                            s.clone()
                        } else {
                            "program panicked".to_owned()
                        };
                        Err(EnvErr::Program(msg))
                    }
                }
            }

            fn public_actor_state(&mut self, actor: Actor) -> Result<ActorState, Self::Error> {
                Ok(self
                    .chain
                    .accounts
                    .get(&actor.account_id)
                    .map(|d| d.actor_state(actor.program_account_id).clone())
                    .unwrap_or_else(ActorState::empty))
            }

            fn admits(&mut self, account_id: AccountId) -> Result<bool, Self::Error> {
                Ok(self.chain.admitted.contains(&account_id))
            }
        }

        let mut env = Env {
            chain: self,
            captured_reply: None,
        };
        let outcome = exec.execute(&mut env).map_err(|e| match e {
            EnvErr::Exec(err) => format!("{err}"),
            EnvErr::Program(msg) => msg,
        })?;
        let captured_reply = env.captured_reply;
        for (acct, data) in &outcome.public.accounts {
            self.accounts.entry(*acct).or_default().update(data);
            self.admitted.insert(*acct);
        }
        self.last_events = outcome
            .public
            .events
            .iter()
            .map(|(_, e)| e.clone())
            .collect();
        self.last_reply = captured_reply;
        Ok(())
    }

    fn init_room(&mut self) -> Result<(), String> {
        let state_pda = room_state_pda(&ROOM_PROGRAM);
        self.run_raw_tx(
            Actor::new(CALLER, ROOM_PROGRAM),
            borsh::to_vec(&RoomMessage::Init).unwrap(),
            vec![
                (Actor::new(CALLER, ROOM_PROGRAM), Authority::None),
                (Actor::new(state_pda, ROOM_PROGRAM), Authority::None),
            ],
            Vec::new(),
        )
    }

    fn read_state_via_program(&mut self) -> Result<RoomReadReply, String> {
        let state_pda = room_state_pda(&ROOM_PROGRAM);
        self.run_raw_tx(
            Actor::new(CALLER, READER_PROGRAM),
            Vec::new(),
            vec![
                (Actor::new(CALLER, READER_PROGRAM), Authority::None),
                (Actor::new(state_pda, ROOM_PROGRAM), Authority::None),
            ],
            Vec::new(),
        )?;
        Ok(self.last_reply.expect("reader must have captured reply"))
    }

    fn enter(
        &mut self,
        actor: AccountId,
        slot: [u8; 32],
        message: &str,
        expected_number: u64,
        signed: bool,
    ) -> Result<(), String> {
        self.enter_with_username(actor, slot, message, "", expected_number, signed)
    }

    fn enter_with_username(
        &mut self,
        actor: AccountId,
        slot: [u8; 32],
        message: &str,
        username: &str,
        expected_number: u64,
        signed: bool,
    ) -> Result<(), String> {
        let raw = borsh::to_vec(&RoomMessage::Act {
            slot,
            message: message.to_owned(),
            username: username.to_owned(),
        })
        .unwrap();
        let extra_user = (!username.is_empty()).then_some(username);
        self.enter_raw(actor, slot, raw, expected_number, signed, extra_user)
    }

    fn enter_raw(
        &mut self,
        actor: AccountId,
        slot: [u8; 32],
        raw_message: Vec<u8>,
        expected_number: u64,
        signed: bool,
        username_marker: Option<&str>,
    ) -> Result<(), String> {
        let numbers = expected_number..=expected_number;
        self.enter_declaring(actor, slot, raw_message, numbers, signed, username_marker)
    }

    /// Enters with the entry records of `numbers` declared.
    fn enter_declaring(
        &mut self,
        actor: AccountId,
        slot: [u8; 32],
        raw_message: Vec<u8>,
        numbers: std::ops::RangeInclusive<u64>,
        signed: bool,
        username_marker: Option<&str>,
    ) -> Result<(), String> {
        let state_pda = room_state_pda(&ROOM_PROGRAM);
        let slot_m = slot_marker_pda(&ROOM_PROGRAM, &slot);
        let actor_m = actor_marker_pda(&ROOM_PROGRAM, &actor);
        let gate_slot = slot_actor(&slot);
        let auth = if signed {
            Authority::Signer
        } else {
            Authority::None
        };
        let signers = if signed { vec![actor] } else { Vec::new() };
        let mut actors = vec![
            (Actor::new(actor, ROOM_PROGRAM), auth),
            (clock_wire::clock_actor(), Authority::None),
            (gate_slot, Authority::None),
            (Actor::new(slot_m, ROOM_PROGRAM), Authority::None),
            (Actor::new(actor_m, ROOM_PROGRAM), Authority::None),
            (Actor::new(state_pda, ROOM_PROGRAM), Authority::None),
        ];
        actors.extend(numbers.map(|number| {
            let entry = entry_pda(&ROOM_PROGRAM, number);
            (Actor::new(entry, ROOM_PROGRAM), Authority::None)
        }));
        if let Some(u) = username_marker {
            let user_m = username_marker_pda(&ROOM_PROGRAM, u);
            actors.push((Actor::new(user_m, ROOM_PROGRAM), Authority::None));
        }
        self.run_raw_tx(
            Actor::new(actor, ROOM_PROGRAM),
            raw_message,
            actors,
            signers,
        )
    }
}

#[test]
fn room_init_populates_constants_and_refuses_reinit() {
    let mut chain = RoomTestChain::new(NB);
    chain.init_room().expect("room init must succeed");

    let state =
        RoomState::decode(&chain.actor_state(room_state_pda(&ROOM_PROGRAM), ROOM_PROGRAM)).unwrap();
    assert_eq!(state.version, ROOM_STATE_VERSION);
    assert_eq!(state.total, 0);
    assert_eq!(state.cap, ROOM_CAP);
    assert_eq!(state.first_line, FIRST_LINE);
    assert_eq!(state.cap, DEFAULT_ROOM_CAP);
    assert_eq!(state.first_line, DEFAULT_FIRST_LINE);
    assert_eq!(state.gate, GATE);
    assert_eq!(state.gate_image_id, GATE_IMAGE_ID);
    assert_eq!(state.nft_program, NFT_PROGRAM);
    assert_eq!(state.collection, AccountId::new(COLLECTION));
    assert_eq!(state.submission_id, SUBMISSION_ID);
    assert_eq!(state.zone_id, ZONE_ID);
    assert_eq!(state.encode().len(), 217);

    let err = chain.init_room().expect_err("second init must refuse");
    assert!(
        err.contains("room: state already initialized"),
        "unexpected error: {err}"
    );
}

#[test]
fn room_enter_records_entries_including_empty_note_140_byte_note_and_block_id() {
    let mut chain = RoomTestChain::new(NB + 500);
    chain.init_room().unwrap();

    // Entry #1: empty note (allowed under v2 rules: 0..=140 bytes).
    chain.plant_valid_fact(&SLOT1, ACTOR1, 0, NB);
    chain
        .enter(ACTOR1, SLOT1, "", 1, true)
        .expect("empty-note entry must succeed");

    // Verify per-actor state is 9 bytes and decodes byte-for-byte as gate_interface::ConsumerState.
    let raw_actor1 = chain.actor_state(ACTOR1, ROOM_PROGRAM);
    assert_eq!(raw_actor1.len(), 9);
    let as_consumer: ConsumerState = borsh::from_slice(&raw_actor1).unwrap();
    assert_eq!(as_consumer.nonce, 1);
    assert_eq!(as_consumer.pending, None);
    let as_room = RoomActorState::decode(&raw_actor1);
    assert_eq!(as_room.nonce, 1);
    assert!(as_room.pending.is_none());

    // Verify EntryRecord #1 readable via getAccountView alone, with block_id recorded.
    let entry1 =
        EntryRecord::decode(&chain.actor_state(entry_pda(&ROOM_PROGRAM, 1), ROOM_PROGRAM)).unwrap();
    assert_eq!(
        entry1,
        EntryRecord {
            version: ENTRY_RECORD_VERSION,
            number: 1,
            actor: ACTOR1,
            slot: SLOT1,
            block_time_ms: NB + 500,
            block_id: 20_412,
            message: String::new(),
            username: String::new(),
        }
    );

    // Verify RoomGated event.
    assert_eq!(chain.last_events.len(), 1);
    assert_eq!(chain.last_events[0].selector, room_gated_selector());
    let gated: RoomGated = borsh::from_slice(&chain.last_events[0].data).unwrap();
    assert_eq!(
        gated,
        RoomGated {
            submission_id: SUBMISSION_ID,
            slot: SLOT1,
            actor: ACTOR1,
            nonce: 0,
            expires_at: NB + TTL,
            number: 1,
            message: String::new(),
            username: String::new(),
        }
    );

    // Entry #2: exact 140-byte multi-byte UTF-8 message at the next block.
    chain.set_time(NB + 60_500);
    chain.plant_valid_fact(&SLOT2, ACTOR2, 0, NB);

    // "🚀" (4B) * 10 = 40B, "é" (2B) * 20 = 40B, "星" (3B) * 20 = 60B => 140 bytes.
    let utf8_140 = format!("{}{}{}", "🚀".repeat(10), "é".repeat(20), "星".repeat(20));
    assert_eq!(utf8_140.len(), MAX_MESSAGE_BYTES);

    chain
        .enter(ACTOR2, SLOT2, &utf8_140, 2, true)
        .expect("140-byte UTF-8 entry must succeed");

    let entry2 =
        EntryRecord::decode(&chain.actor_state(entry_pda(&ROOM_PROGRAM, 2), ROOM_PROGRAM)).unwrap();
    assert_eq!(entry2.number, 2);
    assert_eq!(entry2.actor, ACTOR2);
    assert_eq!(entry2.slot, SLOT2);
    assert_eq!(entry2.block_time_ms, NB + 60_500);
    assert_eq!(entry2.block_id, 20_413);
    assert_eq!(entry2.message, utf8_140);

    let rs =
        RoomState::decode(&chain.actor_state(room_state_pda(&ROOM_PROGRAM), ROOM_PROGRAM)).unwrap();
    assert_eq!(rs.total, 2);
    assert_eq!(rs.cap, ROOM_CAP);
    assert_eq!(rs.first_line, FIRST_LINE);

    let reply = chain.read_state_via_program().unwrap();
    assert_eq!(
        reply,
        RoomReadReply {
            total: 2,
            cap: ROOM_CAP,
            first_line: FIRST_LINE,
        }
    );
}

#[test]
fn room_read_state_returns_zero_total_cap_and_first_line_before_entries() {
    let mut chain = RoomTestChain::new(NB);
    chain.init_room().unwrap();
    let reply = chain.read_state_via_program().unwrap();
    assert_eq!(
        reply,
        RoomReadReply {
            total: 0,
            cap: ROOM_CAP,
            first_line: FIRST_LINE,
        }
    );
    assert_eq!(borsh::to_vec(&reply).unwrap().len(), 24);
}

#[test]
fn room_enforces_cap_and_refuses_entry_after_cap_with_room_full() {
    let mut chain = RoomTestChain::new(NB + 500);
    // Start at total = cap - 1 so the next entry fills the room and the one after is refused.
    let mut state = initial_room_state();
    state.total = state.cap - 1;
    chain.set_room_state(&state);

    let last_number = state.cap;
    chain.plant_valid_fact(&SLOT1, ACTOR1, 0, NB);
    chain
        .enter(ACTOR1, SLOT1, "Final spot", last_number, true)
        .expect("entry at cap must succeed");

    let rs =
        RoomState::decode(&chain.actor_state(room_state_pda(&ROOM_PROGRAM), ROOM_PROGRAM)).unwrap();
    assert_eq!(rs.total, rs.cap);

    // Entry cap + 1 is refused with "room: full", and neither slot nor actor marker is committed.
    chain.plant_valid_fact(&SLOT2, ACTOR2, 0, NB);
    let err = chain
        .enter(ACTOR2, SLOT2, "Over cap", last_number + 1, true)
        .expect_err("entry beyond cap must fail");
    assert!(err.contains("room: full"), "unexpected error: {err}");

    let rs_after =
        RoomState::decode(&chain.actor_state(room_state_pda(&ROOM_PROGRAM), ROOM_PROGRAM)).unwrap();
    assert_eq!(rs_after.total, rs_after.cap);
    assert!(chain
        .actor_state(slot_marker_pda(&ROOM_PROGRAM, &SLOT2), ROOM_PROGRAM)
        .is_empty());
    assert!(chain
        .actor_state(actor_marker_pda(&ROOM_PROGRAM, &ACTOR2), ROOM_PROGRAM)
        .is_empty());
}

#[test]
fn room_refuses_too_long_control_chars_and_invalid_utf8_messages() {
    let mut chain = RoomTestChain::new(NB + 10);
    chain.init_room().unwrap();
    chain.plant_valid_fact(&SLOT1, ACTOR1, 0, NB);

    // 141 ASCII bytes.
    let too_long_ascii = "a".repeat(141);
    let err = chain
        .enter(ACTOR1, SLOT1, &too_long_ascii, 1, true)
        .expect_err("141-byte ASCII message must fail");
    assert!(
        err.contains("message is 141 bytes (max 140 bytes)"),
        "unexpected error: {err}"
    );

    // 141 multi-byte UTF-8 bytes (35 * 4-byte emoji + 1 ASCII byte = 141 bytes, only 36 chars!).
    let too_long_utf8 = format!("{}x", "🚀".repeat(35));
    assert_eq!(too_long_utf8.len(), 141);
    let err = chain
        .enter(ACTOR1, SLOT1, &too_long_utf8, 1, true)
        .expect_err("141-byte multi-byte message must fail");
    assert!(err.contains("141 bytes"), "unexpected error: {err}");

    // Control characters: NUL, newline, CR, tab, 0x1f, DEL (0x7f), C1 NEL (U+0085).
    for bad in [
        "hi\0there",
        "line1\nline2",
        "line1\rline2",
        "col1\tcol2",
        "bad\x1fchar",
        "bad\x7fdel",
        "bad\u{0085}c1",
    ] {
        let err = chain
            .enter(ACTOR1, SLOT1, bad, 1, true)
            .expect_err("control char must fail");
        assert!(
            err.contains("control characters"),
            "expected control char error for {bad:?}, got: {err}"
        );
    }

    // Invalid UTF-8 bytes directly on the wire (tag 0 + slot + u32 len 3 + [0xff, 0xfe, 0xfd]).
    assert_eq!(
        validate_message_bytes(&[0xff, 0xfe, 0xfd]),
        Err(MessageError::InvalidUtf8)
    );
    let mut bad_wire = Vec::new();
    bad_wire.push(0u8); // RoomMessage::Act
    bad_wire.extend_from_slice(&SLOT1);
    bad_wire.extend_from_slice(&3u32.to_le_bytes());
    bad_wire.extend_from_slice(&[0xff, 0xfe, 0xfd]);
    bad_wire.extend_from_slice(&0u32.to_le_bytes()); // empty username
    let err = chain
        .enter_raw(ACTOR1, SLOT1, bad_wire, 1, true, None)
        .expect_err("invalid UTF-8 wire payload must fail");
    assert!(
        err.contains("message must decode"),
        "unexpected error: {err}"
    );
}

#[test]
fn room_refuses_second_entry_same_slot_and_same_actor() {
    let mut chain = RoomTestChain::new(NB + 100);
    chain.init_room().unwrap();
    chain.plant_valid_fact(&SLOT1, ACTOR1, 0, NB);
    chain.enter(ACTOR1, SLOT1, "Entry one", 1, true).unwrap();

    // Case 1: Same slot, DIFFERENT actor (re-proves the same NFT for ACTOR2 at nonce 0).
    chain.plant_valid_fact(&SLOT1, ACTOR2, 0, NB);
    let err = chain
        .enter(ACTOR2, SLOT1, "Reuse slot", 2, true)
        .expect_err("second entry with same slot must fail");
    assert!(
        err.contains("room: slot already entered"),
        "unexpected error: {err}"
    );

    // Case 2: Same actor (ACTOR1), DIFFERENT slot (SLOT2), valid fresh proof for nonce 1!
    chain.plant_valid_fact(&SLOT2, ACTOR1, 1, NB);
    let err = chain
        .enter(ACTOR1, SLOT2, "Second entry same actor", 2, true)
        .expect_err("second entry by same actor must fail");
    assert!(
        err.contains("room: actor already entered"),
        "unexpected error: {err}"
    );

    // Case 3: Replaying the old fact (nonce 0) for ACTOR1 (now at nonce 1) fails BINDING_MISMATCH.
    chain.plant_valid_fact(&SLOT2, ACTOR1, 0, NB);
    let err = chain
        .enter(ACTOR1, SLOT2, "Replay nonce 0", 2, true)
        .expect_err("replayed nonce must fail");
    assert!(
        err.contains("room: BINDING_MISMATCH"),
        "unexpected error: {err}"
    );

    // Total must still be 1.
    let rs =
        RoomState::decode(&chain.actor_state(room_state_pda(&ROOM_PROGRAM), ROOM_PROGRAM)).unwrap();
    assert_eq!(rs.total, 1);
}

#[test]
fn room_refuses_wrong_collection_wrong_submission_id_expired_not_yet_valid_and_unauthorized() {
    let mut chain = RoomTestChain::new(NB + 500);
    chain.init_room().unwrap();

    // 1. Unsigned actor -> NOT_AUTHORIZED.
    chain.plant_valid_fact(&SLOT1, ACTOR1, 0, NB);
    let err = chain
        .enter(ACTOR1, SLOT1, "Unsigned", 1, false)
        .expect_err("unsigned Act must fail");
    assert!(
        err.contains("room: NOT_AUTHORIZED"),
        "unexpected error: {err}"
    );

    // 2. Wrong collection -> BINDING_MISMATCH.
    let other_collection = [0xC9; 32];
    let ctx = gate_core::context_onchain::<RiscZeroSha>(
        &ZONE_ID,
        GATE.value(),
        ROOM_PROGRAM.value(),
        &SUBMISSION_ID,
        ACTOR1.value(),
        0,
    );
    let bad_col_binding =
        gate_core::binding::<RiscZeroSha>(NFT_PROGRAM.value(), &other_collection, &ctx);
    chain.plant_fact(&SLOT1, bad_col_binding, NB, TTL);
    let err = chain
        .enter(ACTOR1, SLOT1, "Wrong collection", 1, true)
        .expect_err("wrong collection must fail");
    assert!(
        err.contains("room: BINDING_MISMATCH"),
        "unexpected error: {err}"
    );

    // 3. Wrong submission id -> BINDING_MISMATCH.
    let other_sub = [0x5E; 32];
    let bad_sub_ctx = gate_core::context_onchain::<RiscZeroSha>(
        &ZONE_ID,
        GATE.value(),
        ROOM_PROGRAM.value(),
        &other_sub,
        ACTOR1.value(),
        0,
    );
    let bad_sub_binding =
        gate_core::binding::<RiscZeroSha>(NFT_PROGRAM.value(), &COLLECTION, &bad_sub_ctx);
    chain.plant_fact(&SLOT1, bad_sub_binding, NB, TTL);
    let err = chain
        .enter(ACTOR1, SLOT1, "Wrong submission id", 1, true)
        .expect_err("wrong submission id must fail");
    assert!(
        err.contains("room: BINDING_MISMATCH"),
        "unexpected error: {err}"
    );

    // 4. Empty slot -> NO_FACT.
    chain.set_gate_slot_bytes(&SLOT1, Vec::new());
    let err = chain
        .enter(ACTOR1, SLOT1, "No fact", 1, true)
        .expect_err("empty slot must fail");
    assert!(err.contains("room: NO_FACT"), "unexpected error: {err}");

    // 5. Corrupted slot bytes -> refused by real gate program before returning to room.
    chain.set_gate_slot_bytes(&SLOT1, vec![1, 1, 9, 9]);
    let err = chain
        .enter(ACTOR1, SLOT1, "Malformed", 1, true)
        .expect_err("corrupted slot must fail");
    assert!(
        err.contains("actor state must decode") || err.contains("room: MALFORMED"),
        "unexpected error: {err}"
    );

    // 5b. Direct room handler check: malformed fact bytes in finalize_act -> room: MALFORMED.
    let mut grants = BTreeSet::new();
    grants.insert(Actor::new(ACTOR1, ROOM_PROGRAM));
    let pending_malformed = RoomActorState {
        nonce: 0,
        pending: Some(room_core::PendingAct {
            slot: SLOT1,
            message: "Malformed".to_owned(),
            username: String::new(),
            clock_ms: Some(NB + 500),
            block_id: Some(20_412),
            fact: Some(vec![1, 1, 9, 9]),
        }),
    };
    let direct_err = std::panic::catch_unwind(|| {
        handle_message(&ReceiveInput {
            receiver: Actor::new(ACTOR1, ROOM_PROGRAM),
            from: Some(Actor::new(ACTOR1, ROOM_PROGRAM)),
            grants,
            pre_state: ActorState::from(pending_malformed.encode()),
            message: borsh::to_vec(&room_core::RoomInternal::FinalizeAct).unwrap(),
        })
    })
    .expect_err("malformed fact must panic in room finalize_act");
    let direct_text = direct_err
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| direct_err.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default();
    assert!(
        direct_text.contains("room: MALFORMED"),
        "unexpected direct error: {direct_text}"
    );

    // 6. Not yet valid fact (now < not_before) -> NOT_YET_VALID.
    chain.plant_valid_fact(&SLOT1, ACTOR1, 0, NB + 600_000);
    let err = chain
        .enter(ACTOR1, SLOT1, "Future fact", 1, true)
        .expect_err("not-yet-valid fact must fail");
    assert!(
        err.contains("room: NOT_YET_VALID"),
        "unexpected error: {err}"
    );

    // 7. Expired fact (now >= expires_at) -> EXPIRED.
    chain.plant_valid_fact(&SLOT1, ACTOR1, 0, NB);
    chain.set_time(NB + TTL);
    let err = chain
        .enter(ACTOR1, SLOT1, "Expired fact", 1, true)
        .expect_err("expired fact must fail");
    assert!(err.contains("room: EXPIRED"), "unexpected error: {err}");
}

#[test]
fn room_refuses_root_read_state_and_clock_wire_matches_upstream() {
    let mut chain = RoomTestChain::new(NB);
    chain.init_room().unwrap();
    let state_pda = room_state_pda(&ROOM_PROGRAM);

    let err = chain
        .run_raw_tx(
            Actor::new(state_pda, ROOM_PROGRAM),
            borsh::to_vec(&RoomMessage::ReadState).unwrap(),
            vec![(Actor::new(state_pda, ROOM_PROGRAM), Authority::None)],
            Vec::new(),
        )
        .expect_err("root ReadState must fail");
    assert!(
        err.contains("ReadState is refused as a transaction root"),
        "unexpected error: {err}"
    );

    // Verify clock_wire matches upstream clock_core for both Timestamp and BlockId.
    assert_eq!(clock_wire::clock_actor(), clock_core::clock_actor());
    assert_eq!(
        borsh::to_vec(&ClockMessage::ReadTimestamp { granularity: 1 }).unwrap(),
        borsh::to_vec(&clock_core::Message::ReadTimestamp { granularity: 1 }).unwrap()
    );
    assert_eq!(
        borsh::to_vec(&ClockMessage::ReadBlockId { granularity: 1 }).unwrap(),
        borsh::to_vec(&clock_core::Message::ReadBlockId { granularity: 1 }).unwrap()
    );
    assert_eq!(
        borsh::to_vec(&ClockReply::BlockId(20_412)).unwrap(),
        borsh::to_vec(&clock_core::Reply::BlockId(20_412)).unwrap()
    );
    assert_eq!(
        borsh::to_vec(&ClockReply::Timestamp(1_700_000_000_000)).unwrap(),
        borsh::to_vec(&clock_core::Reply::Timestamp(1_700_000_000_000)).unwrap()
    );
}

#[test]
fn room_username_validation_rules_match_lns_exactly() {
    // Optional: empty is ok for validate_username, Err(Empty) for validate_label.
    assert_eq!(validate_username(""), Ok(()));
    assert_eq!(validate_label(""), Err(UsernameError::Empty));

    // Valid labels: 1 byte, 32 bytes, digits, single hyphens.
    let max_32 = "a".repeat(MAX_USERNAME_BYTES);
    for ok in ["a", "0", "alice", "pioneer-1", "a-b-c-0-9", max_32.as_str()] {
        assert_eq!(validate_label(ok), Ok(()), "expected valid label: {ok}");
        assert_eq!(validate_username(ok), Ok(()));
    }

    // Too long (33 bytes).
    let over_33 = "a".repeat(MAX_USERNAME_BYTES + 1);
    assert_eq!(
        validate_label(&over_33),
        Err(UsernameError::TooLong { len: 33 })
    );

    // Uppercase and non-allowed characters.
    for bad_char in [
        "Alice",
        "ALICE",
        "aB",
        "alice.lez",
        "alice_1",
        "alice 1",
        " alice",
        "alice ",
        "café",
        "a!b",
        "a\nb",
    ] {
        assert_eq!(
            validate_label(bad_char),
            Err(UsernameError::BadChar),
            "expected BadChar for {bad_char:?}"
        );
    }

    // Leading / trailing hyphen.
    for edge in ["-", "-alice", "alice-", "-a-"] {
        assert_eq!(
            validate_label(edge),
            Err(UsernameError::EdgeHyphen),
            "expected EdgeHyphen for {edge:?}"
        );
    }

    // Double hyphen anywhere.
    for dbl in ["a--b", "al--ice", "a---b"] {
        assert_eq!(
            validate_label(dbl),
            Err(UsernameError::DoubleHyphen),
            "expected DoubleHyphen for {dbl:?}"
        );
    }
}

#[test]
fn room_usernames_on_chain_none_valid_invalid_uppercase_taken_and_second_entry() {
    let mut chain = RoomTestChain::new(NB + 500);
    chain.init_room().unwrap();

    // 1. Every invalid rule + uppercase is refused on chain with "room: bad username", changing nothing.
    chain.plant_valid_fact(&SLOT1, ACTOR1, 0, NB);
    let too_long = "x".repeat(33);
    for bad in [
        "Alice",
        "ALICE",
        "alice.lez",
        "alice_1",
        "alice 1",
        "-alice",
        "alice-",
        "-",
        "a--b",
        "café",
        too_long.as_str(),
    ] {
        let err = chain
            .enter_with_username(ACTOR1, SLOT1, "hi", bad, 1, true)
            .expect_err(&format!("bad username {bad:?} must be refused"));
        assert!(
            err.contains("room: bad username"),
            "expected 'room: bad username' for {bad:?}, got: {err}"
        );
    }
    let rs0 =
        RoomState::decode(&chain.actor_state(room_state_pda(&ROOM_PROGRAM), ROOM_PROGRAM)).unwrap();
    assert_eq!(rs0.total, 0);

    // 2. Entry #1 with valid username "alice".
    chain
        .enter_with_username(ACTOR1, SLOT1, "Hello from Alice", "alice", 1, true)
        .expect("entry #1 with username 'alice' must succeed");

    let entry1 =
        EntryRecord::decode(&chain.actor_state(entry_pda(&ROOM_PROGRAM, 1), ROOM_PROGRAM)).unwrap();
    assert_eq!(entry1.version, ENTRY_RECORD_VERSION);
    assert_eq!(entry1.number, 1);
    assert_eq!(entry1.actor, ACTOR1);
    assert_eq!(entry1.message, "Hello from Alice");
    assert_eq!(entry1.username, "alice");

    let marker_raw = chain.actor_state(username_marker_pda(&ROOM_PROGRAM, "alice"), ROOM_PROGRAM);
    assert_eq!(marker_raw.len(), 41);
    let marker = UsernameMarker::decode(&marker_raw).expect("username marker must decode");
    assert_eq!(
        marker,
        UsernameMarker {
            version: MARKER_VERSION,
            number: 1,
            actor: ACTOR1,
        }
    );

    let gated: RoomGated = borsh::from_slice(&chain.last_events[0].data).unwrap();
    assert_eq!(gated.username, "alice");

    // 3. Second actor trying the SAME username "alice" is refused with "room: username taken"
    //    and changes NOTHING (total, nonce, slot marker, actor marker, entry #2, username marker).
    chain.plant_valid_fact(&SLOT2, ACTOR2, 0, NB);
    let err = chain
        .enter_with_username(ACTOR2, SLOT2, "Steal alice", "alice", 2, true)
        .expect_err("duplicate username must fail");
    assert!(
        err.contains("room: username taken"),
        "expected 'room: username taken', got: {err}"
    );
    let rs_after_dup =
        RoomState::decode(&chain.actor_state(room_state_pda(&ROOM_PROGRAM), ROOM_PROGRAM)).unwrap();
    assert_eq!(rs_after_dup.total, 1);
    assert!(chain.actor_state(ACTOR2, ROOM_PROGRAM).is_empty());
    assert!(chain
        .actor_state(slot_marker_pda(&ROOM_PROGRAM, &SLOT2), ROOM_PROGRAM)
        .is_empty());
    assert!(chain
        .actor_state(actor_marker_pda(&ROOM_PROGRAM, &ACTOR2), ROOM_PROGRAM)
        .is_empty());
    assert!(chain
        .actor_state(entry_pda(&ROOM_PROGRAM, 2), ROOM_PROGRAM)
        .is_empty());
    let marker_still = UsernameMarker::decode(
        &chain.actor_state(username_marker_pda(&ROOM_PROGRAM, "alice"), ROOM_PROGRAM),
    )
    .unwrap();
    assert_eq!(marker_still.number, 1);
    assert_eq!(marker_still.actor, ACTOR1);

    // 4. Same actor (ACTOR1) trying a second entry with a DIFFERENT username is still refused!
    chain.plant_valid_fact(&SLOT3, ACTOR1, 1, NB);
    let err = chain
        .enter_with_username(ACTOR1, SLOT3, "Second try", "bob", 2, true)
        .expect_err("same actor second entry must still be refused");
    assert!(
        err.contains("room: actor already entered"),
        "expected 'room: actor already entered', got: {err}"
    );
    assert!(chain
        .actor_state(username_marker_pda(&ROOM_PROGRAM, "bob"), ROOM_PROGRAM)
        .is_empty());

    // 5. ACTOR2 enters with NO username ("") — succeeds cleanly with empty username!
    chain
        .enter_with_username(ACTOR2, SLOT2, "", "", 2, true)
        .expect("entry without username must succeed");
    let entry2 =
        EntryRecord::decode(&chain.actor_state(entry_pda(&ROOM_PROGRAM, 2), ROOM_PROGRAM)).unwrap();
    assert_eq!(entry2.number, 2);
    assert_eq!(entry2.username, "");
    assert_eq!(entry2.message, "");

    // 6. ACTOR3 enters with a 32-char hyphenated username — succeeds cleanly!
    let long_valid = "pioneer-0123456789-abcdefghijklm";
    assert_eq!(long_valid.len(), MAX_USERNAME_BYTES);
    chain.plant_valid_fact(&SLOT3, ACTOR3, 0, NB);
    chain
        .enter_with_username(ACTOR3, SLOT3, "Max length label", long_valid, 3, true)
        .expect("32-char valid username must succeed");
    let entry3 =
        EntryRecord::decode(&chain.actor_state(entry_pda(&ROOM_PROGRAM, 3), ROOM_PROGRAM)).unwrap();
    assert_eq!(entry3.number, 3);
    assert_eq!(entry3.username, long_valid);
    let marker3 = UsernameMarker::decode(
        &chain.actor_state(username_marker_pda(&ROOM_PROGRAM, long_valid), ROOM_PROGRAM),
    )
    .unwrap();
    assert_eq!(marker3.number, 3);
    assert_eq!(marker3.actor, ACTOR3);
}

#[test]
fn two_entries_sent_from_the_same_total_both_land_when_later_records_are_declared() {
    let act = |slot| {
        borsh::to_vec(&RoomMessage::Act {
            slot,
            message: String::new(),
            username: String::new(),
        })
        .unwrap()
    };
    // Both read a total of 0. Declaring only record #1, the second entry reverts.
    let mut chain = RoomTestChain::new(NB + 500);
    chain.init_room().unwrap();
    chain.plant_valid_fact(&SLOT1, ACTOR1, 0, NB);
    chain.plant_valid_fact(&SLOT2, ACTOR2, 0, NB);
    chain
        .enter_declaring(ACTOR1, SLOT1, act(SLOT1), 1..=1, true, None)
        .unwrap();
    chain
        .enter_declaring(ACTOR2, SLOT2, act(SLOT2), 1..=1, true, None)
        .expect_err("record #2 was not declared");

    // Declaring the next eight, as the helper does, it becomes #2. The first entry left seven
    // declared records untouched, which LEZ accepts.
    let mut chain = RoomTestChain::new(NB + 500);
    chain.init_room().unwrap();
    chain.plant_valid_fact(&SLOT1, ACTOR1, 0, NB);
    chain.plant_valid_fact(&SLOT2, ACTOR2, 0, NB);
    for (actor, slot) in [(ACTOR1, SLOT1), (ACTOR2, SLOT2)] {
        chain
            .enter_declaring(actor, slot, act(slot), 1..=8, true, None)
            .unwrap();
    }
    let entry = |number| {
        EntryRecord::decode(&chain.actor_state(entry_pda(&ROOM_PROGRAM, number), ROOM_PROGRAM))
    };
    assert_eq!(entry(1).unwrap().actor, ACTOR1);
    assert_eq!(entry(2).unwrap().actor, ACTOR2);
    assert_eq!(entry(3), None);
}
