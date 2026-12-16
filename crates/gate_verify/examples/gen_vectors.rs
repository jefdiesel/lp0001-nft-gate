// SPDX-License-Identifier: MIT OR Apache-2.0
//! Generates `vectors/act-tx-vector.json` (from real LEZ v0.4.1 `lee::PublicTransaction` bytes)
//! and `vectors/gated-event-vector.json` (multi-case agreement vectors for Rust and JS).
//!
//! Run from workspace root:
//!   cargo run -p gate_verify --example gen_vectors

use std::collections::BTreeMap;

use gate_core::{Bytes32, Fact, Sha2};
use gate_interface::ConsumerMessage;
use gate_verify::{b58encode, gated_selector, hex, onchain_context, Pinned};
use lee::{
    public_transaction::{Message, PublicTransaction, WitnessSet},
    signature::{public_account_id, PublicAccountSecret, Signer},
    AccountId, Actor, Authority, SignedTransaction as _,
};
use lee_core::{account::Nonce, signing_key::KeyType};
use serde_json::{json, Value};

const NB: u64 = 1_763_500_200_000;

fn b64encode(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(A[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Builds a real, signed, statelessly valid LEZ v0.4.1 `LeeTransaction::Public` (tag 0 + borsh PublicTransaction).
fn make_real_v041_tx(
    secret: &PublicAccountSecret,
    zone_id: Bytes32,
    gate: Bytes32,
    consumer: Bytes32,
    slot: Bytes32,
    raw_message: Vec<u8>,
) -> (Bytes32, Vec<u8>) {
    let actor_id = public_account_id(secret);
    let actor = *actor_id.value();
    let to = Actor::new(actor_id, AccountId::new(consumer));
    let slot_pda = gate_core::slot_pda::<Sha2>(&gate, &slot);
    let slot_actor = Actor::new(AccountId::new(slot_pda), AccountId::new(gate));
    // Two public actors (Authority::Signer + Authority::None): proves 65-byte actor map layout.
    let message = Message::new_preserialized(
        to,
        raw_message,
        [(to, Authority::Signer), (slot_actor, Authority::None)],
        BTreeMap::from([(actor_id, Nonce(1))]),
        None,
    );
    let signer = Signer::new(secret, Nonce(1), KeyType::Schnorr, KeyType::Schnorr);
    let witness_set = WitnessSet::sign(&message, &zone_id, &[signer]);
    let tx = PublicTransaction::new(message, witness_set);
    tx.check_stateless()
        .expect("generated v0.4.1 PublicTransaction must pass lee::check_stateless()");
    let mut lee_tx_bytes = vec![0_u8]; // LeeTransaction::Public discriminant
    lee_tx_bytes.extend_from_slice(&borsh::to_vec(&tx).expect("borsh serialize PublicTransaction"));
    (actor, lee_tx_bytes)
}

fn consumer_state_none(nonce: u64) -> Vec<u8> {
    let mut b = nonce.to_le_bytes().to_vec();
    b.push(0);
    b
}

fn consumer_state_pending(nonce: u64, slot: Bytes32) -> Vec<u8> {
    let mut b = nonce.to_le_bytes().to_vec();
    b.push(1);
    b.extend_from_slice(&slot);
    b
}

fn fact_bytes(
    pinned: &Pinned,
    consumer: Bytes32,
    submission: Bytes32,
    actor: Bytes32,
    nonce: u64,
) -> Vec<u8> {
    let ctx = onchain_context(pinned, &consumer, &submission, &actor, nonce);
    Fact {
        binding: gate_core::binding::<Sha2>(&pinned.nft_program, &pinned.collection, &ctx),
        not_before: NB,
        expires_at: NB + 3_600_000,
    }
    .encode()
    .to_vec()
}

fn gated_event_json(
    program: Bytes32,
    tx_hash: Bytes32,
    submission: Bytes32,
    slot: Bytes32,
    actor: Bytes32,
    nonce: u64,
) -> Value {
    let mut data = Vec::with_capacity(112);
    data.extend_from_slice(&submission);
    data.extend_from_slice(&slot);
    data.extend_from_slice(&actor);
    data.extend_from_slice(&nonce.to_le_bytes());
    data.extend_from_slice(&(NB + 3_600_000).to_le_bytes());
    json!({
        "block_id": 42,
        "tx_index": 0,
        "tx_hash": hex(&tx_hash),
        "program_account_id": b58encode(&program),
        "selector": hex(&gated_selector()),
        "data": b64encode(&data),
    })
}

fn main() {
    let pinned = Pinned {
        gate: [0x6A; 32],
        nft_program: [0xAA; 32],
        collection: [0xC0; 32],
        zone_id: [0x2E; 32],
    };
    let consumer = [0xCC; 32];
    let wrong_consumer = [0x99; 32];
    let submission = [0x5B; 32];
    let tx_hash = [0x42; 32];
    let slot = [0x51; 32];
    let slot_alt = [0x52; 32];
    let secret = PublicAccountSecret::new([0xA1; 32]);

    let act_msg = borsh::to_vec(&ConsumerMessage::Act { slot }).unwrap();
    let (actor, ok_tx_bytes) = make_real_v041_tx(
        &secret,
        pinned.zone_id,
        pinned.gate,
        consumer,
        slot,
        act_msg.clone(),
    );
    let (_, wrong_consumer_tx_bytes) = make_real_v041_tx(
        &secret,
        pinned.zone_id,
        pinned.gate,
        wrong_consumer,
        slot,
        act_msg,
    );
    let mut wrong_msg = vec![1_u8]; // unknown tag != 0
    wrong_msg.extend_from_slice(&slot);
    let (_, wrong_msg_tx_bytes) = make_real_v041_tx(
        &secret,
        pinned.zone_id,
        pinned.gate,
        consumer,
        slot,
        wrong_msg,
    );
    // Truncate mid-public_context (after actors count + 1st actor, before authorized_accounts)
    let truncated_tx_bytes = ok_tx_bytes[..70].to_vec();

    let ok_b64 = b64encode(&ok_tx_bytes);
    let wrong_consumer_b64 = b64encode(&wrong_consumer_tx_bytes);
    let wrong_msg_b64 = b64encode(&wrong_msg_tx_bytes);
    let truncated_b64 = b64encode(&truncated_tx_bytes);

    let fact_4990 = fact_bytes(&pinned, consumer, submission, actor, 4990);
    let cs_5000 = consumer_state_none(5000);
    let cs_5000_pending = consumer_state_pending(5000, slot);

    let base_act_case = |name: &str,
                         proof_gate: Bytes32,
                         tx_b64: &str,
                         receipt_success: bool,
                         expected_decode: Value,
                         fact: Vec<u8>,
                         consumer_state: Vec<u8>,
                         expected: &str| {
        json!({
            "name": name,
            "gate": hex(&pinned.gate),
            "proof_gate": hex(&proof_gate),
            "nft_program": hex(&pinned.nft_program),
            "collection": hex(&pinned.collection),
            "zone_id": hex(&pinned.zone_id),
            "consumer": hex(&consumer),
            "submission_id": hex(&submission),
            "tx_hash": hex(&tx_hash),
            "slot": hex(&slot),
            "tx_b64": tx_b64,
            "receipt_success": receipt_success,
            "expected_decode": expected_decode,
            "fact": fact,
            "consumer_state": consumer_state,
            "now_ms": NB + 5,
            "expected": expected,
        })
    };

    let decoded_ok = json!({
        "actor": hex(&actor),
        "consumer": hex(&consumer),
        "slot": hex(&slot),
    });
    let decoded_wrong_consumer = json!({
        "actor": hex(&actor),
        "consumer": hex(&wrong_consumer),
        "slot": hex(&slot),
    });

    let act_vectors = json!([
        base_act_case(
            "act-tx-ok-v041",
            pinned.gate,
            &ok_b64,
            true,
            decoded_ok.clone(),
            fact_4990.clone(),
            cs_5000.clone(),
            "OK"
        ),
        base_act_case(
            "act-tx-reverted",
            pinned.gate,
            &ok_b64,
            false,
            decoded_ok.clone(),
            fact_4990.clone(),
            cs_5000.clone(),
            "NO_FACT"
        ),
        base_act_case(
            "act-tx-wrong-consumer",
            pinned.gate,
            &wrong_consumer_b64,
            true,
            decoded_wrong_consumer,
            fact_4990.clone(),
            cs_5000.clone(),
            "BINDING_MISMATCH"
        ),
        base_act_case(
            "act-tx-wrong-message",
            pinned.gate,
            &wrong_msg_b64,
            true,
            Value::Null,
            fact_4990.clone(),
            cs_5000.clone(),
            "BINDING_MISMATCH"
        ),
        base_act_case(
            "act-tx-truncated",
            pinned.gate,
            &truncated_b64,
            true,
            Value::Null,
            fact_4990.clone(),
            cs_5000.clone(),
            "BINDING_MISMATCH"
        ),
        base_act_case(
            "act-tx-wrong-proof-gate",
            [0x6B; 32],
            &ok_b64,
            true,
            decoded_ok.clone(),
            fact_4990.clone(),
            cs_5000.clone(),
            "BINDING_MISMATCH"
        ),
        base_act_case(
            "act-tx-empty-slot",
            pinned.gate,
            &ok_b64,
            true,
            decoded_ok.clone(),
            vec![],
            cs_5000.clone(),
            "NO_FACT"
        ),
        base_act_case(
            "act-tx-corrupted-slot",
            pinned.gate,
            &ok_b64,
            true,
            decoded_ok.clone(),
            vec![1, 1, 9, 9, 9],
            cs_5000.clone(),
            "MALFORMED"
        ),
        base_act_case(
            "act-tx-truncated-consumer-state",
            pinned.gate,
            &ok_b64,
            true,
            decoded_ok.clone(),
            fact_4990.clone(),
            5000_u64.to_le_bytes().to_vec(),
            "MALFORMED"
        ),
        base_act_case(
            "act-tx-bad-consumer-tag",
            pinned.gate,
            &ok_b64,
            true,
            decoded_ok.clone(),
            fact_4990.clone(),
            [5000_u64.to_le_bytes().as_slice(), &[2]].concat(),
            "MALFORMED"
        ),
        base_act_case(
            "act-tx-pending-consumer-state",
            pinned.gate,
            &ok_b64,
            true,
            decoded_ok,
            fact_4990,
            cs_5000_pending,
            "OK"
        ),
    ]);

    let event_actor = [0xA1; 32];
    let fact_0 = fact_bytes(&pinned, consumer, submission, event_actor, 0);
    let event_ok = gated_event_json(consumer, tx_hash, submission, slot, event_actor, 0);
    let event_alt_slot = gated_event_json(consumer, tx_hash, submission, slot_alt, event_actor, 0);
    let event_forged = gated_event_json([0x99; 32], tx_hash, submission, slot, event_actor, 0);
    let event_other_slot =
        gated_event_json(consumer, tx_hash, submission, [0x77; 32], event_actor, 0);

    let base_event_case = |name: &str,
                           mode: &str,
                           proof_gate: Bytes32,
                           case_slot: Bytes32,
                           fact: Vec<u8>,
                           event: Value,
                           receipt_success: bool,
                           consumer_state: Option<Vec<u8>>,
                           expected: &str| {
        let mut obj = json!({
            "name": name,
            "mode": mode,
            "gate": hex(&pinned.gate),
            "proof_gate": hex(&proof_gate),
            "nft_program": hex(&pinned.nft_program),
            "collection": hex(&pinned.collection),
            "zone_id": hex(&pinned.zone_id),
            "consumer": hex(&consumer),
            "submission_id": hex(&submission),
            "tx_hash": hex(&tx_hash),
            "slot": hex(&case_slot),
            "now_ms": NB + 1,
            "fact": fact,
            "event": event,
            "receipt_success": receipt_success,
            "expected": expected,
        });
        if let Some(cs) = consumer_state {
            obj["consumer_state"] = json!(cs);
            obj["tx_b64"] = json!(ok_b64);
        }
        obj
    };

    let gated_vectors = json!([
        base_event_case(
            "gated-event-ok",
            "onchain_use",
            pinned.gate,
            slot,
            fact_0.clone(),
            event_ok.clone(),
            true,
            None,
            "OK"
        ),
        base_event_case(
            "gated-event-non-default-slot",
            "onchain_use",
            pinned.gate,
            slot_alt,
            fact_0.clone(),
            event_alt_slot,
            true,
            None,
            "OK"
        ),
        base_event_case(
            "gated-event-wrong-proof-gate",
            "onchain_use",
            [0x6B; 32],
            slot,
            fact_0.clone(),
            event_ok.clone(),
            true,
            None,
            "BINDING_MISMATCH"
        ),
        base_event_case(
            "gated-event-empty-slot",
            "onchain_use",
            pinned.gate,
            slot,
            vec![],
            event_ok.clone(),
            true,
            None,
            "NO_FACT"
        ),
        base_event_case(
            "gated-event-corrupted-slot",
            "onchain_use",
            pinned.gate,
            slot,
            vec![1, 1, 0, 0, 0],
            event_ok.clone(),
            true,
            None,
            "MALFORMED"
        ),
        base_event_case(
            "gated-event-reverted-act",
            "onchain_use",
            pinned.gate,
            slot,
            fact_0.clone(),
            event_ok.clone(),
            false,
            None,
            "BINDING_MISMATCH"
        ),
        base_event_case(
            "gated-event-forged-emitter",
            "onchain_use",
            pinned.gate,
            slot,
            fact_0.clone(),
            event_forged,
            true,
            None,
            "NO_FACT"
        ),
        base_event_case(
            "gated-event-wrong-slot",
            "onchain_use",
            pinned.gate,
            slot,
            fact_0.clone(),
            event_other_slot,
            true,
            None,
            "BINDING_MISMATCH"
        ),
        base_event_case(
            "gated-event-truncated-consumer-state",
            "onchain_tx",
            pinned.gate,
            slot,
            fact_0,
            event_ok,
            true,
            Some(1_u64.to_le_bytes().to_vec()),
            "MALFORMED"
        ),
    ]);

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::write(
        root.join("vectors/act-tx-vector.json"),
        serde_json::to_string_pretty(&act_vectors).unwrap() + "\n",
    )
    .unwrap();
    std::fs::write(
        root.join("vectors/gated-event-vector.json"),
        serde_json::to_string_pretty(&gated_vectors).unwrap() + "\n",
    )
    .unwrap();
    println!("Wrote vectors/act-tx-vector.json and vectors/gated-event-vector.json");
}
