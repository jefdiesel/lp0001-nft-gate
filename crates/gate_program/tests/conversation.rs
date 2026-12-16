// SPDX-License-Identifier: MIT OR Apache-2.0
//! Whole conversations, natively (ported to LEZ v0.4.1 + `lez_nft` v3): the gate, a stand-in
//! `lez_nft` v3 `Message::ReadState` handler (matching `lez_nft_core::handle_read_state` byte
//! for byte) and the reference consumer, run by a small stand-in for the LEZ v0.4.1 executor
//! with grant passing (`grants`, `with_lent_grant`, `pda_seeds`).

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Once;

use gate_core::{Outcome, Sha2};
use gate_interface::{
    lez_nft::{PrivateDeed, ReadStateMessage, VERSION as LEZ_NFT_VERSION},
    ConsumerMessage, ConsumerState, GateMessage, Gated,
};
use lee_core::{
    account::{AccountId, Actor, ActorState},
    program::{ProgramEvent, ReceiveInput, Response, StateReply, SyncMessage, ValidityWindows},
};

const GATE: AccountId = AccountId::new([0x6A; 32]); // = consumer_program::GATE (test default)
const NFT: AccountId = AccountId::new([0xAA; 32]); // = gate_program::NFT_PROGRAM (test default)
const CONSUMER: AccountId = AccountId::new([0xCC; 32]);
const COLLECTION: [u8; 32] = [0xC0; 32]; // = consumer_program::COLLECTION
const OTHER_COLLECTION: [u8; 32] = [0xC1; 32];
const H1: AccountId = AccountId::new([0x11; 32]);
const H2: AccountId = AccountId::new([0x12; 32]);
const NOBODY: AccountId = AccountId::new([0x13; 32]);
const DEED1: AccountId = AccountId::new([0xD1; 32]);
const DEED2: AccountId = AccountId::new([0xD2; 32]);
const DEED_EMPTY: AccountId = AccountId::new([0xD3; 32]);
const A: AccountId = AccountId::new([0xA1; 32]);
const B: AccountId = AccountId::new([0xB2; 32]);
const NB: u64 = 1_763_500_200_000;
const HOUR: u64 = 3_600_000;

type Handler = fn(&ReceiveInput) -> Response;

/// Matches `lez_nft_core::handle_read_state` (`lez-nft-ref/core/src/lib.rs:1479-1485`).
fn lez_nft_read_state_handler(input: &ReceiveInput) -> Response {
    let _read: ReadStateMessage = borsh::from_slice(&input.message)
        .expect("lez_nft: only ReadState (0x03) in conversation test");
    let reader = input.from.expect("ReadState requires a sender to reply to");
    Response::keep_state()
        .send(SyncMessage::new(reader, &StateReply::from(input)).with_lent_grant(input))
}

struct Chain {
    programs: BTreeMap<AccountId, Handler>,
    states: BTreeMap<Actor, Vec<u8>>,
    /// The sequencer's clock for the next transaction.
    now: u64,
}

#[derive(Debug)]
struct Applied {
    events: Vec<(Actor, ProgramEvent)>,
    window: ValidityWindows,
}

fn panic_text(e: &(dyn std::any::Any + Send)) -> String {
    e.downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "panic".to_owned())
}

thread_local! {
    static SILENCE_PANIC: Cell<bool> = const { Cell::new(false) };
}

/// Silence expected panics caught inside `Chain::run` while still letting test-assertion
/// failures print their panic text and location via the default hook.
fn install_panic_hook() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !SILENCE_PANIC.with(Cell::get) {
                default(info);
            }
        }));
    });
}

impl Chain {
    fn new() -> Self {
        install_panic_hook();
        let mut programs: BTreeMap<AccountId, Handler> = BTreeMap::new();
        programs.insert(GATE, gate_program::handle_message);
        programs.insert(NFT, lez_nft_read_state_handler);
        programs.insert(CONSUMER, consumer_program::handle_message);
        Self {
            programs,
            states: BTreeMap::new(),
            now: NB + 60_000,
        }
    }

    fn set(&mut self, actor: Actor, bytes: Vec<u8>) {
        if bytes.is_empty() {
            self.states.remove(&actor);
        } else {
            self.states.insert(actor, bytes);
        }
    }

    fn get(&self, actor: Actor) -> Vec<u8> {
        self.states.get(&actor).cloned().unwrap_or_default()
    }

    /// One transaction: `message` to `root`, signed by `signers`. All or nothing.
    fn send(
        &mut self,
        root: Actor,
        signers: &[AccountId],
        message: Vec<u8>,
    ) -> Result<Applied, String> {
        let snapshot = self.states.clone();
        let result = self.run(root, signers, message);
        if result.is_err() {
            self.states = snapshot;
        }
        result
    }

    fn run(
        &mut self,
        root: Actor,
        signers: &[AccountId],
        message: Vec<u8>,
    ) -> Result<Applied, String> {
        let mut window = ValidityWindows::new_unbounded();
        let mut events = Vec::new();
        let mut root_grants = BTreeSet::new();
        if signers.contains(&root.account_id) {
            root_grants.insert(root);
        }
        let mut stack: Vec<(Actor, Option<Actor>, BTreeSet<Actor>, Vec<u8>)> =
            vec![(root, None, root_grants, message)];
        while let Some((to, from, grants, message)) = stack.pop() {
            let handler = *self
                .programs
                .get(&to.program_account_id)
                .ok_or("no such program")?;
            let input = ReceiveInput {
                receiver: to,
                from,
                grants: grants.clone(),
                pre_state: ActorState::from(self.get(to)),
                message,
            };
            let response = {
                struct Quiet;
                impl Drop for Quiet {
                    fn drop(&mut self) {
                        SILENCE_PANIC.with(|s| s.set(false));
                    }
                }
                SILENCE_PANIC.with(|s| s.set(true));
                let _quiet = Quiet;
                catch_unwind(AssertUnwindSafe(|| handler(&input)))
            }
            .map_err(|e| panic_text(&*e))?;
            window = window
                .intersect(response.validity)
                .map_err(|_| "EmptyValidityWindowIntersection".to_owned())?;
            if let Some(post) = response.post_state {
                if post.is_empty() {
                    self.states.remove(&to);
                } else {
                    self.states.insert(to, post.to_vec());
                }
            }
            events.extend(response.events.into_iter().map(|e| (to, e)));
            for m in response.sync_messages.into_iter().rev() {
                for g in &m.grants {
                    if !grants.contains(g) {
                        return Err(format!("actor attached unheld grant {g:?}"));
                    }
                }
                stack.push((m.to, Some(to), m.grants, m.message));
            }
        }
        if !window.is_valid_at(1, self.now) {
            return Err("OutOfValidityWindow".to_owned());
        }
        Ok(Applied { events, window })
    }
}

fn deed_bytes(collection_id: [u8; 32], token_id: [u8; 32], expires: u64) -> Vec<u8> {
    borsh::to_vec(&PrivateDeed {
        version: LEZ_NFT_VERSION,
        collection_id,
        token_id,
        expires,
    })
    .unwrap()
}

fn prove_msg(
    deed_account: AccountId,
    context: [u8; 32],
    not_before: u64,
    ttl_class: u8,
    secret: Option<[u8; 32]>,
) -> Vec<u8> {
    borsh::to_vec(&GateMessage::Prove {
        deed_account,
        collection: COLLECTION,
        context,
        not_before,
        ttl_class,
        slot_secret: secret,
    })
    .unwrap()
}

fn offchain_context(nonce: u8) -> [u8; 32] {
    gate_core::context_offchain::<Sha2>(
        &consumer_program::ZONE_ID,
        GATE.value(),
        b"app.example",
        b"Check in",
        &[nonce; 32],
    )
}

fn onchain_context(actor: AccountId, nonce: u64) -> [u8; 32] {
    gate_core::context_onchain::<Sha2>(
        &consumer_program::ZONE_ID,
        GATE.value(),
        CONSUMER.value(),
        &consumer_program::SUBMISSION_ID,
        actor.value(),
        nonce,
    )
}

fn binding(context: &[u8; 32]) -> [u8; 32] {
    gate_core::binding::<Sha2>(NFT.value(), &COLLECTION, context)
}

fn slot_pda(secret: &[u8; 32]) -> Actor {
    let slot = gate_core::slot::<Sha2>(secret);
    Actor::new(
        AccountId::new(gate_core::slot_pda::<Sha2>(GATE.value(), &slot)),
        GATE,
    )
}

fn with_deed(
    chain: &mut Chain,
    deed_pda: AccountId,
    collection_id: [u8; 32],
    token_id: [u8; 32],
    expires: u64,
) {
    chain.set(
        Actor::new(deed_pda, NFT),
        deed_bytes(collection_id, token_id, expires),
    );
}

#[test]
fn a_holder_proves_with_private_deed_and_the_fact_checks_ok() {
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, COLLECTION, [0x01; 32], u64::MAX);
    let secret = [1; 32];
    let ctx = offchain_context(1);
    let before_deed = c.get(Actor::new(DEED1, NFT));
    let applied = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(DEED1, ctx, NB, 0, Some(secret)),
        )
        .expect("applied");
    let fact = c.get(slot_pda(&secret));
    assert_eq!(fact.len(), 50);
    assert_eq!(
        gate_core::check(&fact, &binding(&ctx), Some(NB + 1)),
        Outcome::Ok
    );
    assert!(
        applied.window.is_valid_at(1, NB)
            && !applied.window.is_valid_at(1, NB + HOUR)
            && !applied.window.is_valid_at(1, NB - 1)
    );
    // Outcome check, natively: the PrivateDeed PDA is byte-identical; the holder's gate actor
    // is an idle Holder; nothing else but the slot changed.
    assert_eq!(c.get(Actor::new(DEED1, NFT)), before_deed);
    assert_eq!(
        gate_core::GateState::decode(&c.get(Actor::new(H1, GATE))),
        Ok(gate_core::GateState::Holder {
            secret,
            pending: None
        })
    );
    assert_eq!(c.states.len(), 3);
}

#[test]
fn an_empty_or_unshielded_deed_is_refused_and_nothing_is_written() {
    let mut c = Chain::new();
    let secret = [2; 32];
    let err = c
        .send(
            Actor::new(NOBODY, GATE),
            &[NOBODY],
            prove_msg(DEED_EMPTY, offchain_context(1), NB, 0, Some(secret)),
        )
        .unwrap_err();
    assert!(err.contains("gate: NOT_A_MEMBER"), "{err}");
    assert!(c.get(slot_pda(&secret)).is_empty());
    assert!(c.get(Actor::new(NOBODY, GATE)).is_empty());
}

#[test]
fn an_unsigned_root_is_refused() {
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, COLLECTION, [0x01; 32], u64::MAX);
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[],
            prove_msg(DEED1, offchain_context(1), NB, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert_eq!(err, "gate: root not authorized");
}

#[test]
fn a_deed_of_another_collection_is_refused() {
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, OTHER_COLLECTION, [0x01; 32], u64::MAX);
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(DEED1, offchain_context(1), NB, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert!(err.contains("NOT_A_MEMBER"), "{err}");
}

#[test]
fn an_expiring_deed_cannot_issue_a_fact_outliving_deed_expires() {
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, COLLECTION, [0x01; 32], NB + HOUR - 1);
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(DEED1, offchain_context(1), NB, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert!(err.contains("NOT_A_MEMBER"), "{err}");
}

#[test]
fn a_second_proof_rewrites_the_same_slot_and_supersedes_the_first() {
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, COLLECTION, [0x01; 32], u64::MAX);
    let secret = [1; 32];
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(DEED1, offchain_context(1), NB, 0, Some(secret)),
    )
    .unwrap();
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(DEED1, offchain_context(2), NB, 1, None),
    )
    .unwrap();
    let fact = c.get(slot_pda(&secret));
    assert_eq!(
        gate_core::check(&fact, &binding(&offchain_context(1)), Some(NB + 1)),
        Outcome::BindingMismatch
    );
    assert_eq!(
        gate_core::check(&fact, &binding(&offchain_context(2)), Some(NB + 1)),
        Outcome::Ok
    );
    assert_eq!(
        c.states
            .keys()
            .filter(|a| a.program_account_id == GATE && a.account_id != H1)
            .count(),
        1
    );
}

#[test]
fn the_sequencer_refuses_outside_the_window() {
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, COLLECTION, [0x01; 32], u64::MAX);
    c.now = NB + HOUR;
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(DEED1, offchain_context(1), NB, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert_eq!(err, "OutOfValidityWindow");
    c.now = NB - 1;
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(DEED1, offchain_context(1), NB, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert_eq!(err, "OutOfValidityWindow");
    c.now = NB;
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(DEED1, offchain_context(1), NB + 1, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert_eq!(err, "gate: not_before is off the grid");
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(DEED1, offchain_context(1), NB, 3, Some([1; 32])),
        )
        .unwrap_err();
    assert_eq!(err, "gate: bad ttl_class");
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(DEED1, offchain_context(1), NB, 0, Some([1; 32])),
    )
    .expect("inside");
}

fn act(c: &mut Chain, actor: AccountId, signed: bool, slot: [u8; 32]) -> Result<Applied, String> {
    let signers: Vec<AccountId> = if signed { vec![actor] } else { vec![] };
    c.send(
        Actor::new(actor, CONSUMER),
        &signers,
        borsh::to_vec(&ConsumerMessage::Act { slot }).unwrap(),
    )
}

#[test]
fn the_consumer_gates_once_per_fact_for_the_named_account() {
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, COLLECTION, [0x01; 32], u64::MAX);
    let secret = [1; 32];
    let slot = gate_core::slot::<Sha2>(&secret);
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(DEED1, onchain_context(A, 0), NB, 0, Some(secret)),
    )
    .unwrap();

    let err = act(&mut c, B, true, slot).unwrap_err();
    assert_eq!(err, "consumer: BINDING_MISMATCH");
    let err = act(&mut c, A, false, slot).unwrap_err();
    assert_eq!(err, "consumer: NOT_AUTHORIZED");
    let applied = act(&mut c, A, true, slot).expect("A acts");
    assert_eq!(applied.events.len(), 1);
    let (emitter, event) = &applied.events[0];
    assert_eq!(*emitter, Actor::new(A, CONSUMER));
    assert_eq!(event.selector, consumer_program::gated_selector());
    let gated: Gated = borsh::from_slice(&event.data).unwrap();
    assert_eq!(gated.nonce, 0);
    assert_eq!(gated.actor, A);
    assert_eq!(gated.submission_id, consumer_program::SUBMISSION_ID);
    assert_eq!(gated.expires_at, NB + HOUR);
    let state: ConsumerState = borsh::from_slice(&c.get(Actor::new(A, CONSUMER))).unwrap();
    assert_eq!(
        state,
        ConsumerState {
            nonce: 1,
            pending: None
        }
    );
    let err = act(&mut c, A, true, slot).unwrap_err();
    assert_eq!(err, "consumer: BINDING_MISMATCH");
    let err = act(&mut c, A, true, [0x77; 32]).unwrap_err();
    assert_eq!(err, "consumer: NO_FACT");
}

#[test]
fn the_sequencer_refuses_a_late_act() {
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, COLLECTION, [0x01; 32], u64::MAX);
    let secret = [1; 32];
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(DEED1, onchain_context(A, 0), NB, 0, Some(secret)),
    )
    .unwrap();
    c.now = NB + HOUR;
    let err = act(&mut c, A, true, gate_core::slot::<Sha2>(&secret)).unwrap_err();
    assert_eq!(err, "OutOfValidityWindow");
    assert!(c.get(Actor::new(A, CONSUMER)).is_empty());
}

#[test]
fn unshield_transfer_and_reshield_leaves_old_fact_live_and_new_holder_gets_new_slot() {
    // T9 / limit L2 under lez_nft v3: H1 unshields DEED1 (clearing it), transfers the token to
    // H2, and H2 shields it into DEED2.
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, COLLECTION, [0x01; 32], u64::MAX);
    let (s1, s2) = ([1; 32], [2; 32]);
    let ctx = offchain_context(1);
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(DEED1, ctx, NB, 0, Some(s1)),
    )
    .unwrap();

    // Unshield clears DEED1; H2 shields after transfer into DEED2.
    c.set(Actor::new(DEED1, NFT), Vec::new());
    with_deed(&mut c, DEED2, COLLECTION, [0x01; 32], u64::MAX);

    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(DEED1, offchain_context(3), NB, 0, None),
        )
        .unwrap_err();
    assert!(err.contains("NOT_A_MEMBER"), "{err}");
    // Old fact stays live until expiry (L2).
    assert_eq!(
        gate_core::check(&c.get(slot_pda(&s1)), &binding(&ctx), Some(NB + 10)),
        Outcome::Ok
    );
    // H2 proves into its own, different slot.
    c.send(
        Actor::new(H2, GATE),
        &[H2],
        prove_msg(DEED2, ctx, NB, 0, Some(s2)),
    )
    .unwrap();
    assert_ne!(slot_pda(&s1), slot_pda(&s2));
    assert_eq!(
        gate_core::check(&c.get(slot_pda(&s2)), &binding(&ctx), Some(NB + 10)),
        Outcome::Ok
    );
}

#[test]
fn the_gate_refuses_to_be_read_where_a_holder_lives() {
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, COLLECTION, [0x01; 32], u64::MAX);
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(DEED1, offchain_context(1), NB, 0, Some([1; 32])),
    )
    .unwrap();
    c.programs.insert(B, |input: &ReceiveInput| {
        Response::keep_state()
            .send(
                SyncMessage::new(
                    Actor::new(AccountId::new([0x11; 32]), GATE),
                    &GateMessage::ReadState,
                )
                .with_lent_grant(input),
            )
            .event(ProgramEvent {
                selector: [0; 8],
                data: input.message.clone(),
            })
    });
    let err = c.send(Actor::new(B, B), &[B], vec![]).unwrap_err();
    assert_eq!(err, "gate: a holder's state is not readable");
}

#[test]
fn an_identical_prove_a_second_time_is_refused_by_the_gate_for_a_second_slot_secret() {
    let mut c = Chain::new();
    with_deed(&mut c, DEED1, COLLECTION, [0x01; 32], u64::MAX);
    let secret = [1; 32];
    let message = prove_msg(DEED1, offchain_context(1), NB, 0, Some(secret));
    c.send(Actor::new(H1, GATE), &[H1], message.clone())
        .expect("first proof");
    let fact_at = slot_pda(&secret);
    let fact = c.get(fact_at);
    assert_eq!(
        gate_core::check(&fact, &binding(&offchain_context(1)), Some(NB + 1)),
        Outcome::Ok
    );

    let err = c.send(Actor::new(H1, GATE), &[H1], message).unwrap_err();
    assert_eq!(err, "gate: the slot secret is already set");
    assert_eq!(c.get(fact_at), fact);
    assert_eq!(
        gate_core::GateState::decode(&c.get(Actor::new(H1, GATE))),
        Ok(gate_core::GateState::Holder {
            secret,
            pending: None
        })
    );
}
