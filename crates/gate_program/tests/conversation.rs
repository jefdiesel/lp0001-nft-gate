// SPDX-License-Identifier: MIT OR Apache-2.0
//! Whole conversations, natively (LEZ v0.4.1): the gate, Logos's deployed reference NFT
//! program's real handler (`nft_program::handle_message` from `lez-programs` commit `1a549ea9`),
//! and the reference consumer, run by a small stand-in for the LEZ v0.4.1 executor with explicit
//! grant passing (`grants`, `with_lent_grant`, `pda_seeds`) and async message delivery.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Once;

use gate_core::{Outcome, Sha2};
use gate_interface::{ConsumerMessage, ConsumerState, GateMessage, Gated};
use lee_core::{
    account::{AccountId, Actor, ActorState},
    program::{ProgramEvent, ReceiveInput, Response, StateReply, SyncMessage, ValidityWindows},
};
use nft_core::{
    Message as NftMessage, MetadataStandard, NftCopy, NftDefinition, NftMaster, NftMetadata,
    NftState,
};

const GATE: AccountId = AccountId::new([0x6A; 32]); // = consumer_program::GATE (test default)
const NFT: AccountId = AccountId::new([0xAA; 32]); // = gate_program::NFT_PROGRAM (test default)
const CONSUMER: AccountId = AccountId::new([0xCC; 32]);
const COLLECTION: AccountId = AccountId::new([0xC0; 32]); // = consumer_program::COLLECTION
const OTHER_COLLECTION: AccountId = AccountId::new([0xC1; 32]);
const H1: AccountId = AccountId::new([0x11; 32]);
const H2: AccountId = AccountId::new([0x12; 32]);
const NOBODY: AccountId = AccountId::new([0x13; 32]);
const MASTER_HOLDER: AccountId = AccountId::new([0x14; 32]);
const A: AccountId = AccountId::new([0xA1; 32]);
const B: AccountId = AccountId::new([0xB2; 32]);
const NB: u64 = 1_763_500_200_000;
const HOUR: u64 = 3_600_000;

type Handler = fn(&ReceiveInput) -> Response;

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

fn run_handler(handler: Handler, input: &ReceiveInput) -> Result<Response, String> {
    struct Quiet;
    impl Drop for Quiet {
        fn drop(&mut self) {
            SILENCE_PANIC.with(|s| s.set(false));
        }
    }
    SILENCE_PANIC.with(|s| s.set(true));
    let _quiet = Quiet;
    catch_unwind(AssertUnwindSafe(|| handler(input))).map_err(|e| panic_text(&*e))
}

impl Chain {
    fn new() -> Self {
        install_panic_hook();
        let mut programs: BTreeMap<AccountId, Handler> = BTreeMap::new();
        programs.insert(GATE, gate_program::handle_message);
        programs.insert(NFT, nft_program::handle_message);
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
        let mut asyncs = Vec::new();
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
            let response = run_handler(handler, &input)?;
            window = window
                .intersect(response.validity)
                .map_err(|_| "EmptyValidityWindowIntersection".to_owned())?;
            if let Some(post) = response.post_state {
                self.set(to, post.to_vec());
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
            asyncs.extend(
                response
                    .async_messages
                    .into_iter()
                    .map(|m| (m.to, to, m.message)),
            );
        }
        if !window.is_valid_at(1, self.now) {
            return Err("OutOfValidityWindow".to_owned());
        }
        // Async messages are delivered with empty grants (promoted / claimed messages).
        for (to, from, message) in asyncs {
            let mut stack: Vec<(Actor, Option<Actor>, BTreeSet<Actor>, Vec<u8>)> =
                vec![(to, Some(from), BTreeSet::new(), message)];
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
                let response = run_handler(handler, &input)?;
                if let Some(post) = response.post_state {
                    self.set(to, post.to_vec());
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
        }
        Ok(Applied { events, window })
    }
}

fn copy(owned: bool) -> Vec<u8> {
    NftState::Copy(NftCopy {
        definition_id: COLLECTION,
        owned,
    })
    .encode()
}

fn copy_of(collection: AccountId, owned: bool) -> Vec<u8> {
    NftState::Copy(NftCopy {
        definition_id: collection,
        owned,
    })
    .encode()
}

fn master(print_balance: u128) -> Vec<u8> {
    NftState::Master(NftMaster {
        definition_id: COLLECTION,
        print_balance,
    })
    .encode()
}

fn definition(printable_supply: u128) -> Vec<u8> {
    NftState::Definition(NftDefinition {
        name: "Test Collection".to_owned(),
        printable_supply,
        metadata: NftMetadata {
            standard: MetadataStandard::Simple,
            uri: "https://example.invalid/meta.json".to_owned(),
            creators: String::new(),
        },
    })
    .encode()
}

fn with_holder(chain: &mut Chain, holder: AccountId, nft_state: Vec<u8>) {
    chain.set(Actor::new(holder, NFT), nft_state);
}

fn prove_msg(
    context: [u8; 32],
    not_before: u64,
    ttl_class: u8,
    secret: Option<[u8; 32]>,
) -> Vec<u8> {
    borsh::to_vec(&GateMessage::Prove {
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
    gate_core::binding::<Sha2>(NFT.value(), COLLECTION.value(), context)
}

fn slot_pda(secret: &[u8; 32]) -> Actor {
    let slot = gate_core::slot::<Sha2>(secret);
    Actor::new(
        AccountId::new(gate_core::slot_pda::<Sha2>(GATE.value(), &slot)),
        GATE,
    )
}

#[test]
fn a_holder_proves_and_the_fact_checks_ok() {
    let mut c = Chain::new();
    with_holder(&mut c, H1, copy(true));
    let secret = [1; 32];
    let ctx = offchain_context(1);
    let before_nft = c.get(Actor::new(H1, NFT));
    let applied = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(ctx, NB, 0, Some(secret)),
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
    // Outcome check, natively: the holder's NFT actor is byte-identical; the holder's gate actor
    // is an idle Holder; nothing else but the slot changed.
    assert_eq!(c.get(Actor::new(H1, NFT)), before_nft);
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
fn a_non_holder_is_refused_and_nothing_is_written() {
    let mut c = Chain::new();
    with_holder(&mut c, NOBODY, copy(false));
    let secret = [2; 32];
    let err = c
        .send(
            Actor::new(NOBODY, GATE),
            &[NOBODY],
            prove_msg(offchain_context(1), NB, 0, Some(secret)),
        )
        .unwrap_err();
    assert!(err.contains("gate: NOT_A_MEMBER"), "{err}");
    assert!(c.get(slot_pda(&secret)).is_empty());
    assert!(c.get(Actor::new(NOBODY, GATE)).is_empty());
    assert_eq!(c.get(Actor::new(NOBODY, NFT)), copy(false));
}

#[test]
fn an_account_without_any_nft_holding_is_refused() {
    let mut c = Chain::new();
    let secret = [2; 32];
    let err = c
        .send(
            Actor::new(NOBODY, GATE),
            &[NOBODY],
            prove_msg(offchain_context(1), NB, 0, Some(secret)),
        )
        .unwrap_err();
    assert!(err.contains("gate: NOT_A_MEMBER"), "{err}");
    assert!(c.get(slot_pda(&secret)).is_empty());
    assert!(c.get(Actor::new(NOBODY, GATE)).is_empty());
}

#[test]
fn a_master_holder_proves() {
    let mut c = Chain::new();
    with_holder(&mut c, MASTER_HOLDER, master(1));
    let secret = [3; 32];
    let ctx = offchain_context(1);
    c.send(
        Actor::new(MASTER_HOLDER, GATE),
        &[MASTER_HOLDER],
        prove_msg(ctx, NB, 0, Some(secret)),
    )
    .expect("master with print_balance 1 proves");
    assert_eq!(
        gate_core::check(&c.get(slot_pda(&secret)), &binding(&ctx), Some(NB + 1)),
        Outcome::Ok
    );
    assert_eq!(c.get(Actor::new(MASTER_HOLDER, NFT)), master(1));
}

#[test]
fn an_empty_master_is_refused() {
    let mut c = Chain::new();
    with_holder(&mut c, MASTER_HOLDER, master(0));
    let secret = [3; 32];
    let err = c
        .send(
            Actor::new(MASTER_HOLDER, GATE),
            &[MASTER_HOLDER],
            prove_msg(offchain_context(1), NB, 0, Some(secret)),
        )
        .unwrap_err();
    assert!(err.contains("gate: NOT_A_MEMBER"), "{err}");
    assert!(c.get(slot_pda(&secret)).is_empty());
}

#[test]
fn an_unsigned_root_is_refused() {
    let mut c = Chain::new();
    with_holder(&mut c, H1, copy(true));
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[],
            prove_msg(offchain_context(1), NB, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert_eq!(err, "gate: root not authorized");
}

#[test]
fn a_copy_of_another_collection_is_refused() {
    let mut c = Chain::new();
    with_holder(&mut c, H1, copy_of(OTHER_COLLECTION, true));
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(offchain_context(1), NB, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert!(err.contains("NOT_A_MEMBER"), "{err}");
}

#[test]
fn a_second_proof_rewrites_the_same_slot_and_supersedes_the_first() {
    let mut c = Chain::new();
    with_holder(&mut c, H1, copy(true));
    let secret = [1; 32];
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(offchain_context(1), NB, 0, Some(secret)),
    )
    .unwrap();
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(offchain_context(2), NB, 1, None),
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
    with_holder(&mut c, H1, copy(true));
    c.now = NB + HOUR;
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(offchain_context(1), NB, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert_eq!(err, "OutOfValidityWindow");
    c.now = NB - 1;
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(offchain_context(1), NB, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert_eq!(err, "OutOfValidityWindow");
    c.now = NB;
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(offchain_context(1), NB + 1, 0, Some([1; 32])),
        )
        .unwrap_err();
    assert_eq!(err, "gate: not_before is off the grid");
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(offchain_context(1), NB, 3, Some([1; 32])),
        )
        .unwrap_err();
    assert_eq!(err, "gate: bad ttl_class");
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(offchain_context(1), NB, 0, Some([1; 32])),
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
    with_holder(&mut c, H1, copy(true));
    let secret = [1; 32];
    let slot = gate_core::slot::<Sha2>(&secret);
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(onchain_context(A, 0), NB, 0, Some(secret)),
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
    with_holder(&mut c, H1, copy(true));
    let secret = [1; 32];
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(onchain_context(A, 0), NB, 0, Some(secret)),
    )
    .unwrap();
    c.now = NB + HOUR;
    let err = act(&mut c, A, true, gate_core::slot::<Sha2>(&secret)).unwrap_err();
    assert_eq!(err, "OutOfValidityWindow");
    assert!(c.get(Actor::new(A, CONSUMER)).is_empty());
}

#[test]
fn a_transfer_leaves_the_old_fact_live_and_the_new_holder_gets_a_new_slot() {
    // T9 / limit L2, natively, with Logos's real nft_program::handle_message Transfer.
    let mut c = Chain::new();
    with_holder(&mut c, H1, copy(true));
    with_holder(&mut c, H2, copy(false));
    let (s1, s2) = ([1; 32], [2; 32]);
    let ctx = offchain_context(1);
    c.send(Actor::new(H1, GATE), &[H1], prove_msg(ctx, NB, 0, Some(s1)))
        .unwrap();

    c.send(
        Actor::new(H1, NFT),
        &[H1],
        borsh::to_vec(&NftMessage::Transfer { to: H2 }).unwrap(),
    )
    .expect("real Transfer");
    assert_eq!(c.get(Actor::new(H1, NFT)), copy(false));
    assert_eq!(c.get(Actor::new(H2, NFT)), copy(true));

    // H1 can no longer prove ...
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(offchain_context(3), NB, 0, None),
        )
        .unwrap_err();
    assert!(err.contains("NOT_A_MEMBER"), "{err}");
    // ... but its old fact stays live until expiry (L2).
    assert_eq!(
        gate_core::check(&c.get(slot_pda(&s1)), &binding(&ctx), Some(NB + 10)),
        Outcome::Ok
    );
    // H2 proves into its own, different slot without touching H1's slot.
    c.send(Actor::new(H2, GATE), &[H2], prove_msg(ctx, NB, 0, Some(s2)))
        .unwrap();
    assert_ne!(slot_pda(&s1), slot_pda(&s2));
    assert_eq!(
        gate_core::check(&c.get(slot_pda(&s2)), &binding(&ctx), Some(NB + 10)),
        Outcome::Ok
    );
}

#[test]
fn a_burn_leaves_the_old_fact_live_and_blocks_new_proofs() {
    // Limit L2 on Burn, natively, with Logos's real nft_program::handle_message Burn.
    let mut c = Chain::new();
    c.set(Actor::new(COLLECTION, NFT), definition(10));
    with_holder(&mut c, H1, copy(true));
    let s1 = [1; 32];
    let ctx = offchain_context(1);
    c.send(Actor::new(H1, GATE), &[H1], prove_msg(ctx, NB, 0, Some(s1)))
        .unwrap();

    c.send(
        Actor::new(H1, NFT),
        &[H1],
        borsh::to_vec(&NftMessage::Burn { amount: 1 }).unwrap(),
    )
    .expect("real Burn");
    assert_eq!(c.get(Actor::new(H1, NFT)), copy(false));
    assert_eq!(c.get(Actor::new(COLLECTION, NFT)), definition(9));

    // H1 can no longer prove ...
    let err = c
        .send(
            Actor::new(H1, GATE),
            &[H1],
            prove_msg(offchain_context(2), NB, 0, None),
        )
        .unwrap_err();
    assert!(err.contains("NOT_A_MEMBER"), "{err}");
    // ... but its existing fact remains live until expiry (L2).
    assert_eq!(
        gate_core::check(&c.get(slot_pda(&s1)), &binding(&ctx), Some(NB + 10)),
        Outcome::Ok
    );
}

#[test]
fn an_unsolicited_nft_reply_with_no_pending_is_refused() {
    let mut c = Chain::new();
    with_holder(&mut c, H1, copy(true));
    let secret = [1; 32];
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(offchain_context(1), NB, 0, Some(secret)),
    )
    .unwrap();
    let fact_before = c.get(slot_pda(&secret));
    // Simulate NFT_PROGRAM sending a StateReply directly to (H1, GATE) when pending is None.
    c.programs.insert(NFT, |input: &ReceiveInput| {
        Response::keep_state().send_sync(
            Actor::new(input.receiver.account_id, GATE),
            &StateReply::from(input),
        )
    });
    let err = c.send(Actor::new(H1, NFT), &[H1], vec![]).unwrap_err();
    assert!(err.contains("gate: message must decode"), "{err}");
    assert_eq!(c.get(slot_pda(&secret)), fact_before);
}

#[test]
fn the_gate_refuses_to_be_read_where_a_holder_lives() {
    let mut c = Chain::new();
    with_holder(&mut c, H1, copy(true));
    c.send(
        Actor::new(H1, GATE),
        &[H1],
        prove_msg(offchain_context(1), NB, 0, Some([1; 32])),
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
    with_holder(&mut c, H1, copy(true));
    let secret = [1; 32];
    let message = prove_msg(offchain_context(1), NB, 0, Some(secret));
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
    assert_eq!(c.get(Actor::new(H1, NFT)), copy(true));
}
