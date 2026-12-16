// SPDX-License-Identifier: MIT OR Apache-2.0
//! The app-code verifier (spec §3.2): check a membership proof without sending a transaction.
//!
//! Steps, exactly the spec's:
//! 1. Recompute the context from the app's own values. Never take it from the proof object.
//! 2. Compute the binding from the gate's pinned NFT program, the collection the app gates
//!    on, and that context.
//! 3. Fetch the gate actor state of `for_public_pda(gate, slot)` (`getAccountView`) and the
//!    latest block's timestamp (`getLastBlockId`, `getBlock`).
//! 4. `gate_core::check(state, binding, chain_timestamp)`.
//! 5. The caller marks its nonce used.
//!
//! **What this trusts.** The RPC, fully: for the slot state, the time, and that the gate
//! account runs the pinned immutable image. `verify_onchain_use` also trusts the LEZ
//! indexer for the Act transaction's `Gated` event (actor and nonce); it checks the event's
//! emitter, selector and submission id, but a lying indexer can still substitute an event. A lying RPC can show a fact that does not exist or
//! hide a newer one; a LEZ block header carries no state root (LEZ v0.4.1
//! `lez/common/src/block.rs`, layout confirmed live: id 0..8, prev_hash 8..40, hash 40..72,
//! timestamp 72..80), so nothing here can check it. The sequencer: for having
//! verified the proof, the commitment root and the nullifiers when it included the
//! transaction, and for its clock. RISC Zero receipts, the LEZ privacy circuit, SHA-256.
//! Use your own node; several independent RPCs reduce the trust but do not remove it.

use gate_core::{Bytes32, Fact, Outcome, Sha2};
use serde_json::{json, Value};

/// What a verifier pins, from its own configuration (never from the proof object).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pinned {
    /// The gate program's account id.
    pub gate: Bytes32,
    /// Logos's deployed reference NFT program (`DCRRy1...mw6w`) the gate is pinned to.
    pub nft_program: Bytes32,
    /// The reference NFT `Definition` account id (32 bytes) the app gates on.
    pub collection: Bytes32,
    /// The zone id (RPC `getZoneId` — distinct from `channel_id` / `getChannelId`).
    pub zone_id: Bytes32,
}

/// The proof object a wallet returns: `{ gate, slot, not_before, expires_at, tx_hash }`.
/// Only `slot` is used to find the fact; the chain's fact is what is checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofObject {
    pub gate: Bytes32,
    pub slot: Bytes32,
    pub not_before: u64,
    pub expires_at: u64,
    pub tx_hash: Option<Bytes32>,
}

/// The off-chain context's inputs, all the app's own (spec §2.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffchainUse<'a> {
    /// The dApp identity as the wallet's provider sees the caller (the wallet fills the
    /// audience from it; the app must use the same string it is known by).
    pub caller_identity: &'a [u8],
    pub purpose: &'a [u8],
    /// The 32 random bytes the app issued for this session.
    pub nonce: Bytes32,
}

/// The on-chain use's inputs. The acting account and nonce are read from the Act
/// transaction's `Gated` event, not taken from the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnchainUse {
    /// The consumer program that must have emitted the event.
    pub consumer: Bytes32,
    pub submission_id: Bytes32,
    /// The hash of the `Act` transaction whose event is read.
    pub tx_hash: Bytes32,
}

/// One record from the LEZ indexer's `getEvents` reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRecord {
    /// The emitting *program* (LEZ sets `TransactionEvent.account_id` to the program).
    pub program_account_id: Bytes32,
    /// The transaction that emitted it, from the indexer record (hex in JSON).
    pub tx_hash: Bytes32,
    pub selector: [u8; 8],
    pub data: Vec<u8>,
    pub block_id: Option<u64>,
}

/// The fields read from a borsh-encoded `Gated` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GatedFields {
    pub slot: Bytes32,
    pub actor: Bytes32,
    pub nonce: u64,
    pub expires_at: u64,
}

/// The Act transaction as decoded from `getTransaction` by the reader (no indexer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActTransaction {
    pub actor: Bytes32,
    pub consumer: Bytes32,
    pub slot: Bytes32,
    /// Whether the transaction was included and not reverted.
    pub applied: bool,
    pub block_id: Option<u64>,
}

/// Outcome of looking up a transaction on the sequencer for Act verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActLookup {
    /// The transaction was not included (`getTransaction` returned `null`).
    NotIncluded,
    /// The transaction was included, but is not a valid LEZ v0.4.1 `ConsumerMessage::Act`.
    NotAnAct,
    /// A decoded LEZ v0.4.1 `Act` transaction with its receipt status.
    Act(ActTransaction),
}

/// Plain-language disclosure attached to verdicts produced by the 1024-Act no-indexer fallback.
pub const NO_INDEXER_NOTE: &str = "No-indexer fallback (1024-Act scan): proves this tx was an applied Act on this slot by this actor and a live matching fact exists for a recent nonce, not that this tx made the current fact.";

/// Decode a LEZ v0.4.1 `LeeTransaction::Public` (`ConsumerMessage::Act { slot }`) from its raw
/// borsh bytes (`lee/state_machine/src/public_transaction/message.rs` pinned layout):
/// - `0x00`: `LeeTransaction::Public` enum tag
/// - `public_context.actors`: `u32` count + 65 bytes each (32 account + 32 program + 1 Authority)
/// - `public_context.authorized_accounts`: `u32` count + 32 bytes each
/// - `public_context.promotions`: `u32` count + 8 bytes each
/// - `public_context.private_signers`: `u32` count + 64 bytes each
/// - `execution.root.to`: 32-byte actor account + 32-byte consumer program
/// - `execution.root.message`: `u32` length (must be 33) + `0x00` (`Act` tag) + 32-byte slot
#[must_use]
pub fn decode_act_transaction_bytes(bytes: &[u8]) -> Option<ActTransaction> {
    if *bytes.first()? != 0 {
        return None;
    }
    let mut at: usize = 1;
    let read_u32 = |off: usize| -> Option<usize> {
        let slice = bytes.get(off..off.checked_add(4)?)?;
        let n = u32::from_le_bytes(slice.try_into().ok()?);
        usize::try_from(n).ok()
    };
    let skip_entries = |off: usize, elem_size: usize| -> Option<usize> {
        let count = read_u32(off)?;
        let header_end = off.checked_add(4)?;
        let payload = count.checked_mul(elem_size)?;
        let end = header_end.checked_add(payload)?;
        if end > bytes.len() {
            return None;
        }
        Some(end)
    };
    at = skip_entries(at, 65)?; // public_context.actors (AccountId 32 + ProgramId 32 + Authority 1)
    at = skip_entries(at, 32)?; // public_context.authorized_accounts
    at = skip_entries(at, 8)?; // public_context.promotions
    at = skip_entries(at, 64)?; // public_context.private_signers
    let to_end = at.checked_add(64)?;
    let to = bytes.get(at..to_end)?;
    let actor: Bytes32 = to[..32].try_into().ok()?;
    let consumer: Bytes32 = to[32..64].try_into().ok()?;
    at = to_end;
    let msg_len = read_u32(at)?;
    at = at.checked_add(4)?;
    let msg_end = at.checked_add(msg_len)?;
    let message = bytes.get(at..msg_end)?;
    if message.len() != 33 || message[0] != 0 {
        return None;
    }
    let slot: Bytes32 = message[1..33].try_into().ok()?;
    Some(ActTransaction {
        actor,
        consumer,
        slot,
        applied: false,
        block_id: None,
    })
}

/// Decode a base64-encoded LEZ v0.4.1 `LeeTransaction::Public` (`ConsumerMessage::Act { slot }`).
/// Note: `applied` defaults to `false`; callers must check `getTransactionReceipt` on the sequencer.
#[must_use]
pub fn decode_act_transaction(b64: &str) -> Option<ActTransaction> {
    let bytes = b64decode(b64).ok()?;
    decode_act_transaction_bytes(&bytes)
}

/// A consumer's state on A, as read from `getAccountView` (borsh ConsumerState).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsumerStateView {
    pub nonce: u64,
}

/// Decode the borsh `ConsumerState { nonce: u64, pending: Option<[u8;32]> }`:
/// strictly 9 bytes with `bytes[8] == 0` (`None`) or 41 bytes with `bytes[8] == 1` (`Some`).
#[must_use]
pub fn decode_consumer_state(bytes: &[u8]) -> Option<ConsumerStateView> {
    let valid = (bytes.len() == 9 && bytes[8] == 0) || (bytes.len() == 41 && bytes[8] == 1);
    if !valid {
        return None;
    }
    Some(ConsumerStateView {
        nonce: u64::from_le_bytes(bytes[..8].try_into().ok()?),
    })
}

/// The Gated event selector: sha256("lp0001-consumer::Gated")[..8].
#[must_use]
pub fn gated_selector() -> [u8; 8] {
    let digest = <Sha2 as gate_core::Sha256>::hash(&[b"lp0001-consumer::Gated"]);
    let mut out = [0_u8; 8];
    out.copy_from_slice(&digest[..8]);
    out
}

/// Decode a Gated event's borsh data: submission id, slot, actor (32 bytes each),
/// then nonce and expires_at as little-endian u64 (gate_interface's `Gated`).
/// Returns None unless the submission id is the one this consumer expects.
#[must_use]
pub fn decode_gated_event(data: &[u8], submission_id: &Bytes32) -> Option<GatedFields> {
    if data.len() < 112 || &data[..32] != submission_id {
        return None;
    }
    let mut slot = [0_u8; 32];
    slot.copy_from_slice(&data[32..64]);
    let mut actor = [0_u8; 32];
    actor.copy_from_slice(&data[64..96]);
    Some(GatedFields {
        slot,
        actor,
        nonce: u64::from_le_bytes(data[96..104].try_into().ok()?),
        expires_at: u64::from_le_bytes(data[104..112].try_into().ok()?),
    })
}

/// A verdict, with what was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub outcome: Outcome,
    pub fact: Option<Fact>,
    /// The chain time the verdict was made at, when it was read.
    pub chain_time_ms: Option<u64>,
    /// The slot's account id.
    pub slot_account: Bytes32,
    /// The RPC error, for `RPC_UNAVAILABLE`.
    pub error: Option<String>,
    /// Plain-language scope disclosure (set on the 1024-Act no-indexer fallback).
    pub note: Option<String>,
}

/// What the verifier reads from the chain.
pub trait ChainReader {
    /// The actor state of `(account, program)`; empty when there is none.
    fn actor_state(&self, account: &Bytes32, program: &Bytes32) -> Result<Vec<u8>, String>;
    /// The latest block's timestamp, Unix milliseconds.
    fn latest_timestamp(&self) -> Result<u64, String>;
    /// The Gated events of one transaction hash, from the LEZ indexer RPC.
    fn gated_events(
        &self,
        tx_hash: &Bytes32,
        consumer: &Bytes32,
    ) -> Result<Vec<EventRecord>, String>;
    /// An Act transaction decoded from the sequencer's `getTransaction` (no indexer).
    /// `None` when it was not included; `applied` is false when the block reverted it.
    fn act_transaction(&self, tx_hash: &Bytes32) -> Result<Option<ActTransaction>, String>;
    /// Transaction lookup distinguishing "not included" from "included, but not an Act".
    fn act_lookup(&self, tx_hash: &Bytes32) -> Result<ActLookup, String> {
        Ok(match self.act_transaction(tx_hash)? {
            Some(tx) => ActLookup::Act(tx),
            None => ActLookup::NotIncluded,
        })
    }
    /// Sequencer `getTransactionReceipt(...).success` check. `Ok(Some(true))` means applied;
    /// `Ok(Some(false))` means reverted or missing receipt; `Ok(None)` means the reader supplies
    /// receipt status via [`Self::act_transaction`] instead.
    fn transaction_receipt(&self, _tx_hash: &Bytes32) -> Result<Option<bool>, String> {
        Ok(None)
    }
    /// Whether this reader has a dedicated indexer/events source configured.
    /// When `true`, on-chain verification prefers the indexer `getEvents` path over the 1024-Act scan.
    fn has_events_source(&self) -> bool {
        false
    }
}

/// A `ChainReader` over values read beforehand, for async callers that read first and then
/// run the synchronous check (gate-cli). Each actor state is keyed by `(account, program)`;
/// a key that was not read is an error, never another account's bytes. (gate-cli's own
/// reader once answered every `actor_state` with the slot's fact, so the no-indexer path
/// decoded the fact as A's consumer nonce and refused a correct Act: rc3 run 2026-11-20.)
#[derive(Debug, Clone)]
pub struct Prefetched {
    pub states: Vec<((Bytes32, Bytes32), Result<Vec<u8>, String>)>,
    pub now: Result<u64, String>,
    pub events: Result<Vec<EventRecord>, String>,
    pub act: Result<Option<ActTransaction>, String>,
}

impl ChainReader for Prefetched {
    fn actor_state(&self, account: &Bytes32, program: &Bytes32) -> Result<Vec<u8>, String> {
        self.states
            .iter()
            .find(|((a, p), _)| a == account && p == program)
            .map_or_else(
                || Err("this actor state was not read".to_owned()),
                |(_, s)| s.clone(),
            )
    }
    fn latest_timestamp(&self) -> Result<u64, String> {
        self.now.clone()
    }
    fn gated_events(&self, _: &Bytes32, _: &Bytes32) -> Result<Vec<EventRecord>, String> {
        self.events.clone()
    }
    fn act_transaction(&self, _: &Bytes32) -> Result<Option<ActTransaction>, String> {
        self.act.clone()
    }
}

/// Step 1, off chain.
#[must_use]
pub fn offchain_context(pinned: &Pinned, u: &OffchainUse<'_>) -> Bytes32 {
    gate_core::context_offchain::<Sha2>(
        &pinned.zone_id,
        &pinned.gate,
        u.caller_identity,
        u.purpose,
        &u.nonce,
    )
}

/// Step 1, on chain: the context a consumer rebuilt at `actor`/`nonce` (spec §3.1).
#[must_use]
pub fn onchain_context(
    pinned: &Pinned,
    consumer: &Bytes32,
    submission_id: &Bytes32,
    actor: &Bytes32,
    nonce: u64,
) -> Bytes32 {
    gate_core::context_onchain::<Sha2>(
        &pinned.zone_id,
        &pinned.gate,
        consumer,
        submission_id,
        actor,
        nonce,
    )
}

/// Steps 2-4 for a context the app computed itself.
pub fn verify_context(
    reader: &impl ChainReader,
    pinned: &Pinned,
    slot: &Bytes32,
    context: &Bytes32,
) -> Verdict {
    let expected = gate_core::binding::<Sha2>(&pinned.nft_program, &pinned.collection, context);
    let pda = gate_core::slot_pda::<Sha2>(&pinned.gate, slot);
    let unavailable = |error: String| Verdict {
        outcome: Outcome::RpcUnavailable,
        fact: None,
        chain_time_ms: None,
        slot_account: pda,
        error: Some(error),
        note: None,
    };
    let state = match reader.actor_state(&pda, &pinned.gate) {
        Ok(s) => s,
        Err(e) => return unavailable(e),
    };
    let now = match reader.latest_timestamp() {
        Ok(t) => t,
        Err(e) => return unavailable(e),
    };
    let (outcome, fact) = gate_core::check_detailed(&state, &expected, Some(now));
    Verdict {
        outcome,
        fact,
        chain_time_ms: Some(now),
        slot_account: pda,
        error: None,
        note: None,
    }
}

/// The whole off-chain check of a proof object. A proof object for another gate than the
/// pinned one is not looked at: `BINDING_MISMATCH` (the binding names the pinned gate).
pub fn verify_offchain(
    reader: &impl ChainReader,
    pinned: &Pinned,
    proof: &ProofObject,
    u: &OffchainUse<'_>,
) -> Verdict {
    if proof.gate != pinned.gate {
        return Verdict {
            outcome: Outcome::BindingMismatch,
            fact: None,
            chain_time_ms: None,
            slot_account: gate_core::slot_pda::<Sha2>(&pinned.gate, &proof.slot),
            error: Some("the proof names another gate than the pinned one".to_owned()),
            note: None,
        };
    }
    verify_context(reader, pinned, &proof.slot, &offchain_context(pinned, u))
}

fn refusal_at(pda: Bytes32, outcome: Outcome, error: &str) -> Verdict {
    Verdict {
        outcome,
        fact: None,
        chain_time_ms: None,
        slot_account: pda,
        error: Some(error.to_owned()),
        note: None,
    }
}

/// Prefer the indexer `getEvents` path when an events source is configured; otherwise fall back
/// to the 1024-Act no-indexer scan (which attaches [`NO_INDEXER_NOTE`]).
#[must_use]
pub fn verify_onchain(
    reader: &impl ChainReader,
    pinned: &Pinned,
    proof: &ProofObject,
    u: &OnchainUse,
) -> Verdict {
    if reader.has_events_source() {
        verify_onchain_use(reader, pinned, proof, u)
    } else {
        verify_onchain_tx(reader, pinned, proof, u)
    }
}

/// Re-check an on-chain use with no indexer: the Act transaction gives actor, consumer and
/// slot; the public fact's binding commits to `context(A, N)`, so N is found by trying the
/// nonces below A's current consumer nonce (at most 1024 tries).
///
/// When `reader.has_events_source()` is true (an indexer events URL was supplied), this prefers
/// [`verify_onchain_use`] instead of the 1024-Act fallback.
///
/// On the fallback path, every verdict carries [`NO_INDEXER_NOTE`] explaining plainly what it
/// does and does not prove (an applied Act on this slot by this actor + a live matching fact,
/// not that this specific tx created the current fact).
#[must_use]
pub fn verify_onchain_tx(
    reader: &impl ChainReader,
    pinned: &Pinned,
    proof: &ProofObject,
    u: &OnchainUse,
) -> Verdict {
    if reader.has_events_source() {
        return verify_onchain_use(reader, pinned, proof, u);
    }
    let pda = gate_core::slot_pda::<Sha2>(&pinned.gate, &proof.slot);
    let fallback_refusal = |outcome: Outcome, error: &str| Verdict {
        outcome,
        fact: None,
        chain_time_ms: None,
        slot_account: pda,
        error: Some(error.to_owned()),
        note: Some(NO_INDEXER_NOTE.to_owned()),
    };
    if proof.gate != pinned.gate {
        return fallback_refusal(
            Outcome::BindingMismatch,
            "the proof names another gate than the pinned one",
        );
    }
    let act = match reader.act_lookup(&u.tx_hash) {
        Ok(ActLookup::Act(act)) => act,
        Ok(ActLookup::NotIncluded) => {
            return fallback_refusal(Outcome::NoFact, "the Act transaction was not included")
        }
        Ok(ActLookup::NotAnAct) => {
            return fallback_refusal(Outcome::BindingMismatch, "not an Act transaction")
        }
        Err(error) => return fallback_refusal(Outcome::RpcUnavailable, &error),
    };
    if !act.applied {
        return fallback_refusal(Outcome::NoFact, "the Act transaction reverted");
    }
    if act.consumer != u.consumer {
        return fallback_refusal(Outcome::BindingMismatch, "another consumer's Act");
    }
    if act.slot != proof.slot {
        return fallback_refusal(Outcome::BindingMismatch, "the Act names a different pass");
    }
    let state = match reader.actor_state(&act.actor, &u.consumer) {
        Ok(bytes) => bytes,
        Err(error) => return fallback_refusal(Outcome::RpcUnavailable, &error),
    };
    let current = match decode_consumer_state(&state) {
        Some(s) => s.nonce,
        None => return fallback_refusal(Outcome::Malformed, "the consumer state does not decode"),
    };
    let fact_bytes = match reader.actor_state(&pda, &pinned.gate) {
        Ok(bytes) => bytes,
        Err(error) => return fallback_refusal(Outcome::RpcUnavailable, &error),
    };
    if fact_bytes.is_empty() {
        return fallback_refusal(Outcome::NoFact, "the slot has no membership fact");
    }
    let fact = match Fact::decode(&fact_bytes) {
        Ok(f) => f,
        Err(_) => return fallback_refusal(Outcome::Malformed, "the slot state is not a gate fact"),
    };
    // Find the nonce whose context the fact was written for. The latest Act is the likely
    // one, so search downward from current-1, at most 1024 tries (a large on-chain nonce
    // must not mean a long loop).
    let mut matched = None;
    for n in (current.saturating_sub(1024)..current).rev() {
        let context = onchain_context(pinned, &u.consumer, &u.submission_id, &act.actor, n);
        let expected =
            gate_core::binding::<Sha2>(&pinned.nft_program, &pinned.collection, &context);
        if expected == fact.binding {
            matched = Some(expected);
            break;
        }
    }
    let Some(expected) = matched else {
        return fallback_refusal(
            Outcome::BindingMismatch,
            "no matching nonce in the last 1024 Acts by this account",
        );
    };
    // Reuse the fetched slot bytes (single getAccountView) and read only the latest block time.
    let now = match reader.latest_timestamp() {
        Ok(t) => t,
        Err(error) => return fallback_refusal(Outcome::RpcUnavailable, &error),
    };
    let (outcome, fact) = gate_core::check_detailed(&fact_bytes, &expected, Some(now));
    Verdict {
        outcome,
        fact,
        chain_time_ms: Some(now),
        slot_account: pda,
        error: None,
        note: Some(NO_INDEXER_NOTE.to_owned()),
    }
}

/// Re-check an on-chain use in app code, without a transaction (spec §5, "same proof,
/// both ways"). The acting account and nonce come from the Act transaction's Gated
/// event over the LEZ indexer RPC, never from the caller. A record is accepted only
/// if its emitter is the pinned consumer, its selector is Gated's, and its embedded
/// submission id is the one expected. Refusals reuse the same codes as the JS library:
/// NO_FACT (no such event), BINDING_MISMATCH (another pass / wrong gate / reverted Act),
/// RPC_UNAVAILABLE.
#[must_use]
pub fn verify_onchain_use(
    reader: &impl ChainReader,
    pinned: &Pinned,
    proof: &ProofObject,
    u: &OnchainUse,
) -> Verdict {
    let pda = gate_core::slot_pda::<Sha2>(&pinned.gate, &proof.slot);
    if proof.gate != pinned.gate {
        return refusal_at(
            pda,
            Outcome::BindingMismatch,
            "the proof names another gate than the pinned one",
        );
    }
    let events = match reader.gated_events(&u.tx_hash, &u.consumer) {
        Ok(events) => events,
        Err(error) => return refusal_at(pda, Outcome::RpcUnavailable, &error),
    };
    for event in events {
        // Any program can emit the selector; the RPC filter is only an optimisation.
        // The JS reader also checks the record's tx hash; do the same here.
        if event.tx_hash != u.tx_hash
            || event.program_account_id != u.consumer
            || event.selector != gated_selector()
        {
            continue;
        }
        let Some(gated) = decode_gated_event(&event.data, &u.submission_id) else {
            continue;
        };
        if gated.slot != proof.slot {
            return refusal_at(
                pda,
                Outcome::BindingMismatch,
                "the Gated event names a different pass",
            );
        }
        // Cross-check against the sequencer's Act transaction and receipt.
        match reader.act_lookup(&u.tx_hash) {
            Ok(ActLookup::Act(tx)) => {
                if tx.actor != gated.actor
                    || tx.slot != gated.slot
                    || tx.consumer != u.consumer
                    || !tx.applied
                {
                    return refusal_at(
                        pda,
                        Outcome::BindingMismatch,
                        "the Gated event and the Act transaction disagree",
                    );
                }
            }
            Ok(ActLookup::NotAnAct | ActLookup::NotIncluded) => {
                return refusal_at(
                    pda,
                    Outcome::BindingMismatch,
                    "the Gated event and the Act transaction disagree",
                );
            }
            Err(_) => {
                // If getTransaction was unavailable on this reader, still check the sequencer receipt.
                match reader.transaction_receipt(&u.tx_hash) {
                    Ok(Some(true) | None) => {}
                    Ok(Some(false)) => {
                        return refusal_at(
                            pda,
                            Outcome::BindingMismatch,
                            "the Act transaction reverted or has no receipt",
                        );
                    }
                    Err(error) => return refusal_at(pda, Outcome::RpcUnavailable, &error),
                }
            }
        }
        let context = onchain_context(
            pinned,
            &u.consumer,
            &u.submission_id,
            &gated.actor,
            gated.nonce,
        );
        return verify_context(reader, pinned, &proof.slot, &context);
    }
    refusal_at(
        pda,
        Outcome::NoFact,
        "no Gated event from this consumer for this transaction and submission id",
    )
}

// ---------------------------------------------------------------------------------------------
// JSON-RPC shapes (LEZ v0.4.1 `lez/sequencer/service/rpc/src/lib.rs`)
// ---------------------------------------------------------------------------------------------

/// A JSON-RPC 2.0 transport: `method` with positional `params`, returning `result`.
pub trait RpcJson {
    fn call(&self, method: &str, params: Value) -> Result<Value, String>;
}

/// [`ChainReader`] over an LEZ sequencer [`RpcJson`] transport, with an optional separate
/// indexer transport for `getEvents` (LEZ v0.4.1 sequencers do not serve `getEvents`, and
/// indexers do not serve sequencer `getTransaction` tuples or `getLastBlockId`).
pub struct JsonRpcReader<T: RpcJson, E: RpcJson = T> {
    pub rpc: T,
    pub events: Option<E>,
}

/// Convenience constructor keeping tuple-style `JsonRpcReader(rpc)` call sites compatible.
#[allow(non_snake_case)]
pub fn JsonRpcReader<T: RpcJson>(rpc: T) -> JsonRpcReader<T, T> {
    JsonRpcReader { rpc, events: None }
}

impl<T: RpcJson> JsonRpcReader<T, T> {
    /// Creates a sequencer-only reader (no separate indexer transport).
    pub fn new(rpc: T) -> Self {
        Self { rpc, events: None }
    }
}

impl<T: RpcJson, E: RpcJson> JsonRpcReader<T, E> {
    /// Creates a reader with a sequencer transport (`rpc`) and a separate indexer transport (`events`).
    pub fn with_events(rpc: T, events: E) -> Self {
        Self {
            rpc,
            events: Some(events),
        }
    }

    /// Reads the sequencer's zone id via `getZoneId` (LEZ v0.4.1; distinct from `getChannelId`).
    pub fn zone_id(&self) -> Result<Bytes32, String> {
        let v = self.rpc.call("getZoneId", json!([]))?;
        let text = v.as_str().ok_or("getZoneId: not a hex string")?;
        unhex32(text)
    }

    /// Reads the chain's channel id via `getChannelId` (distinct from `getZoneId`).
    pub fn channel_id(&self) -> Result<Bytes32, String> {
        let v = self.rpc.call("getChannelId", json!([]))?;
        let text = v.as_str().ok_or("getChannelId: not a hex string")?;
        unhex32(text)
    }

    /// Calls `getTransactionReceipt` on the sequencer transport.
    fn fetch_receipt_applied(&self, tx_hash: &Bytes32) -> Result<bool, String> {
        let v = self
            .rpc
            .call("getTransactionReceipt", json!([hex(tx_hash)]))?;
        Ok(v.get("success").and_then(Value::as_bool) == Some(true))
    }
}

impl<T: RpcJson, E: RpcJson> ChainReader for JsonRpcReader<T, E> {
    fn actor_state(&self, account: &Bytes32, program: &Bytes32) -> Result<Vec<u8>, String> {
        let params =
            json!([{ "account_id": b58encode(account), "program_account_id": b58encode(program) }]);
        let result = self.rpc.call("getAccountView", params)?;
        actor_state_from_account_json(&result, program)
    }

    fn latest_timestamp(&self) -> Result<u64, String> {
        let id = self.rpc.call("getLastBlockId", json!([]))?;
        let id = id.as_u64().ok_or("getLastBlockId: not a number")?;
        let block = self.rpc.call("getBlock", json!([id]))?;
        if block.is_null() {
            return Err(format!("getBlock({id}): no block"));
        }
        let b64 = block.as_str().ok_or("getBlock: not a base64 string")?;
        block_timestamp_from_borsh(&b64decode(b64)?)
    }

    fn gated_events(
        &self,
        tx_hash: &Bytes32,
        consumer: &Bytes32,
    ) -> Result<Vec<EventRecord>, String> {
        // LEZ v0.4.1 indexer RPC `getEvents` with a tx-hash point query
        // (`lez/indexer/service/rpc/src/lib.rs:121-125`). Account ids are base58,
        // hashes and selectors hex, event data base64.
        let params = json!([{
            "tx_hash": hex(tx_hash),
            "program_account_id": b58encode(consumer),
            "selector": hex(&gated_selector()),
        }]);
        let result = match &self.events {
            Some(ev) => ev.call("getEvents", params)?,
            None => self.rpc.call("getEvents", params)?,
        };
        let rows = result.as_array().ok_or("getEvents: not an array")?;
        let mut out = Vec::new();
        for row in rows {
            let program_text = row
                .get("program_account_id")
                .and_then(Value::as_str)
                .ok_or("getEvents: no program_account_id")?;
            let selector_text = row
                .get("selector")
                .and_then(Value::as_str)
                .ok_or("getEvents: no selector")?;
            let data_text = row
                .get("data")
                .and_then(Value::as_str)
                .ok_or("getEvents: no data")?;
            let tx_text = row
                .get("tx_hash")
                .and_then(Value::as_str)
                .ok_or("getEvents: no tx_hash")?;
            let mut selector = [0_u8; 8];
            let bytes = unhex(selector_text)?;
            if bytes.len() != 8 {
                return Err("getEvents: selector is not 8 bytes".to_owned());
            }
            selector.copy_from_slice(&bytes);
            out.push(EventRecord {
                program_account_id: b58decode32(program_text)?,
                tx_hash: unhex32(tx_text)?,
                selector,
                data: b64decode(data_text)?,
                block_id: row.get("block_id").and_then(Value::as_u64),
            });
        }
        Ok(out)
    }

    fn act_transaction(&self, tx_hash: &Bytes32) -> Result<Option<ActTransaction>, String> {
        match self.act_lookup(tx_hash)? {
            ActLookup::Act(tx) => Ok(Some(tx)),
            ActLookup::NotIncluded | ActLookup::NotAnAct => Ok(None),
        }
    }

    fn act_lookup(&self, tx_hash: &Bytes32) -> Result<ActLookup, String> {
        let result = self.rpc.call("getTransaction", json!([hex(tx_hash)]))?;
        if result.is_null() {
            return Ok(ActLookup::NotIncluded);
        }
        let Some(arr) = result.as_array() else {
            return Ok(ActLookup::NotIncluded);
        };
        let Some(b64) = arr.first().and_then(Value::as_str) else {
            return Ok(ActLookup::NotAnAct);
        };
        let Some(mut act) = decode_act_transaction(b64) else {
            return Ok(ActLookup::NotAnAct);
        };
        act.block_id = arr.get(1).and_then(Value::as_u64);
        act.applied = self.fetch_receipt_applied(tx_hash)?;
        Ok(ActLookup::Act(act))
    }

    fn transaction_receipt(&self, tx_hash: &Bytes32) -> Result<Option<bool>, String> {
        Ok(Some(self.fetch_receipt_applied(tx_hash)?))
    }

    fn has_events_source(&self) -> bool {
        self.events.is_some()
    }
}

/// `getAccountView` result → the actor state at `program`. `null` (no account) is empty.
/// Shape: `{"nonce":N,"data":{"actor_states":{"<base58>":[bytes...]}}}` (lee_core
/// `account.rs` serde test at :492-498).
pub fn actor_state_from_account_json(result: &Value, program: &Bytes32) -> Result<Vec<u8>, String> {
    if result.is_null() {
        return Ok(Vec::new());
    }
    let states = result
        .get("data")
        .and_then(|d| d.get("actor_states"))
        .and_then(Value::as_object)
        .ok_or("getAccountView: no data.actor_states")?;
    let Some(bytes) = states.get(&b58encode(program)) else {
        return Ok(Vec::new());
    };
    bytes
        .as_array()
        .ok_or("getAccountView: actor state is not a byte array")?
        .iter()
        .map(|b| {
            b.as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .ok_or_else(|| "getAccountView: not a byte".to_owned())
        })
        .collect()
}

/// A `Block` is JSON-encoded as base64 of its borsh bytes (LEZ `lez/common/src/block.rs`,
/// `impl Serialize for Block`). Its header comes first: `block_id u64` (0..8), `prev_block_hash`
/// 32 bytes (8..40), `hash` 32 bytes (40..72), `timestamp u64` (72..80, little-endian) —
/// confirmed live against LEZ v0.4.1 official testnet.
pub fn block_timestamp_from_borsh(bytes: &[u8]) -> Result<u64, String> {
    let ts = bytes
        .get(72..80)
        .ok_or("getBlock: block shorter than its header")?;
    let mut buf = [0_u8; 8];
    buf.copy_from_slice(ts);
    Ok(u64::from_le_bytes(buf))
}

const B58: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Base58 (Bitcoin alphabet), as LEZ prints account ids.
#[must_use]
pub fn b58encode(bytes: &[u8]) -> String {
    let zeros = bytes.iter().take_while(|&&b| b == 0).count();
    let mut digits: Vec<u8> = Vec::new();
    for &byte in bytes {
        let mut carry = u32::from(byte);
        for d in &mut digits {
            carry += u32::from(*d) << 8;
            *d = u8::try_from(carry % 58).unwrap_or(0);
            carry /= 58;
        }
        while carry > 0 {
            digits.push(u8::try_from(carry % 58).unwrap_or(0));
            carry /= 58;
        }
    }
    let mut out = String::with_capacity(zeros + digits.len());
    out.extend(std::iter::repeat('1').take(zeros));
    out.extend(
        digits
            .iter()
            .rev()
            .map(|&d| char::from(B58[usize::from(d)])),
    );
    out
}

/// Base58 to 32 bytes (an account id). Empty input is an error.
pub fn b58decode32(text: &str) -> Result<Bytes32, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty base58 string".to_owned());
    }
    let mut bytes = [0_u8; 32];
    for c in trimmed.chars() {
        let digit = B58
            .iter()
            .position(|&a| char::from(a) == c)
            .ok_or_else(|| format!("bad base58 character {c:?}"))?;
        let mut carry = u32::try_from(digit).unwrap_or(0);
        for slot in bytes.iter_mut().rev() {
            let v = u32::from(*slot) * 58 + carry;
            *slot = u8::try_from(v & 0xff).unwrap_or(0);
            carry = v >> 8;
        }
        if carry != 0 {
            return Err(format!("'{text}' is longer than 32 bytes"));
        }
    }
    Ok(bytes)
}

/// Standard base64 with padding.
pub fn b64decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc = 0_u32;
    let mut bits = 0_u32;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b'\n' | b'\r' => continue,
            _ => return Err(format!("bad base64 character {:?}", char::from(c))),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).unwrap_or(0));
        }
    }
    Ok(out)
}

/// Lower-case hex.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hex to bytes (any even length). Rejects non-ASCII without panicking.
fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let t = text.trim().trim_start_matches("0x");
    if !t.is_ascii() {
        return Err("non-ASCII hex".to_owned());
    }
    if t.len() % 2 != 0 {
        return Err("odd-length hex".to_owned());
    }
    (0..t.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&t[i..i + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

/// 64 hex characters to 32 bytes. Rejects non-ASCII without panicking.
pub fn unhex32(text: &str) -> Result<Bytes32, String> {
    let t = text.trim().trim_start_matches("0x");
    if !t.is_ascii() {
        return Err("non-ASCII hex".to_owned());
    }
    if t.len() != 64 {
        return Err(format!("expected 64 hex characters, got {}", t.len()));
    }
    let mut out = [0_u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
