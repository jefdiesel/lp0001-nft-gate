// SPDX-License-Identifier: MIT OR Apache-2.0
//! Generates `vectors/pioneers-vectors.json` directly from `mint_core` and `room_core`
//! so Rust and JS/QML encoders and decoders share one authoritative wire specification.

use std::fmt::Write as _;

use lee_core::account::AccountId;
use mint_core::{
    config_pda, config_seed, definition_pda, definition_seed, master_pda, master_seed,
    nft_wire::{MetadataStandard, NftMetadata},
    MintMessage, MintState, DEFAULT_PIONEERS_COPIES, DEFAULT_PIONEERS_SUPPLY, DOMAIN_MINT_CONFIG,
    DOMAIN_MINT_DEFINITION, DOMAIN_MINT_MASTER, MINT_STATE_VERSION, PIONEERS_ART_URI,
};
use room_core::{
    actor_marker_pda, actor_marker_seed, entry_pda, entry_seed, room_gated_selector,
    room_state_pda, room_state_seed, slot_marker_pda, slot_marker_seed, username_marker_pda,
    username_marker_seed, EntryRecord, RoomActorState, RoomGated, RoomMessage, RoomReadReply,
    RoomState, UsernameMarker, DEFAULT_FIRST_LINE, DEFAULT_ROOM_CAP, DEFAULT_SUBMISSION_ID_HEX,
    DOMAIN_ROOM_ACTOR, DOMAIN_ROOM_ENTRY, DOMAIN_ROOM_SLOT, DOMAIN_ROOM_STATE,
    DOMAIN_ROOM_USERNAME, ENTRY_RECORD_VERSION, MARKER_VERSION, MAX_MESSAGE_BYTES,
    MAX_USERNAME_BYTES, ROOM_GATED_SELECTOR_NAME, ROOM_STATE_VERSION,
};
use serde_json::json;

fn seed_hex(seed: &lee_core::program::PdaSeed) -> String {
    let bytes = borsh::to_vec(seed).unwrap();
    assert_eq!(bytes.len(), 32);
    hex(&bytes)
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn unhex32(s: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap();
    }
    out
}

fn main() {
    let mint_program = AccountId::new([0x11; 32]);
    let room_program = AccountId::new([0x22; 32]);
    let gate = AccountId::new([0x6A; 32]);
    let gate_image_id = [0x6B; 32];
    let nft_program = AccountId::new([0xAA; 32]);
    let zone_id = [0x2E; 32];
    let submission_id = unhex32(DEFAULT_SUBMISSION_ID_HEX);
    let staging = AccountId::new([0x33; 32]);
    let treasury = AccountId::new([0x44; 32]);
    let salt = [0x77; 32];
    let buyer_pub = AccountId::new([0x55; 32]);
    let payer_alias = AccountId::new([0x81; 32]);
    let hold_alias = AccountId::new([0x82; 32]);
    let actor = AccountId::new([0xA1; 32]);
    let slot = [0x51; 32];

    let cfg_seed = config_seed(&salt, &staging);
    let cfg_pda = config_pda(&mint_program, &salt, &staging);
    let def_seed = definition_seed(&salt, &staging);
    let def_pda = definition_pda(&mint_program, &salt, &staging);
    let mstr_seed = master_seed(&salt, &staging);
    let mstr_pda = master_pda(&mint_program, &salt, &staging);

    let rs_seed = room_state_seed();
    let rs_pda = room_state_pda(&room_program);
    let e1_seed = entry_seed(1);
    let e1_pda = entry_pda(&room_program, 1);
    let e42_seed = entry_seed(42);
    let e42_pda = entry_pda(&room_program, 42);
    let sm_seed = slot_marker_seed(&slot);
    let sm_pda = slot_marker_pda(&room_program, &slot);
    let am_seed = actor_marker_seed(&actor);
    let am_pda = actor_marker_pda(&room_program, &actor);
    let username_sample = "alice";
    let um_seed = username_marker_seed(username_sample);
    let um_pda = username_marker_pda(&room_program, username_sample);

    let base_time_ms: u64 = 1_797_500_000_000;

    let msg_ascii = "Hello Logos Pioneers!";
    // Exact 140-byte multi-byte UTF-8 message:
    // "Pioneers " (9B) + "é" (2B)*15 (30B) + "星" (3B)*23 (69B) + "🚀" (4B)*8 (32B) = 140 bytes.
    let msg_utf8_140 = format!(
        "Pioneers {}{}{}",
        "é".repeat(15),
        "星".repeat(23),
        "🚀".repeat(8)
    );
    assert_eq!(msg_utf8_140.len(), MAX_MESSAGE_BYTES);

    let claim_pub_bytes = borsh::to_vec(&MintMessage::Claim {
        payer: buyer_pub,
        to: buyer_pub,
    })
    .unwrap();
    let claim_priv_bytes = borsh::to_vec(&MintMessage::Claim {
        payer: payer_alias,
        to: hold_alias,
    })
    .unwrap();
    let mint_init_bytes = borsh::to_vec(&MintMessage::Init {
        salt,
        name: "Logos Pioneers".to_owned(),
        printable_supply: DEFAULT_PIONEERS_SUPPLY,
        metadata: NftMetadata {
            standard: MetadataStandard::Simple,
            uri: PIONEERS_ART_URI.to_owned(),
            creators: "Logos Pioneers".to_owned(),
        },
        price: 0,
        treasury,
    })
    .unwrap();
    let room_init_bytes = borsh::to_vec(&RoomMessage::Init).unwrap();
    let room_read_state_bytes = borsh::to_vec(&RoomMessage::ReadState).unwrap();
    let room_act_empty_bytes = borsh::to_vec(&RoomMessage::Act {
        slot,
        message: String::new(),
        username: String::new(),
    })
    .unwrap();
    let room_act_ascii_bytes = borsh::to_vec(&RoomMessage::Act {
        slot,
        message: msg_ascii.to_owned(),
        username: username_sample.to_owned(),
    })
    .unwrap();
    let room_act_utf8_140_bytes = borsh::to_vec(&RoomMessage::Act {
        slot,
        message: msg_utf8_140.clone(),
        username: "pioneer-2".to_owned(),
    })
    .unwrap();

    let room_state_initial = RoomState {
        version: ROOM_STATE_VERSION,
        total: 0,
        cap: DEFAULT_ROOM_CAP,
        first_line: DEFAULT_FIRST_LINE,
        gate,
        gate_image_id,
        nft_program,
        collection: def_pda,
        submission_id,
        zone_id,
    };
    let room_state_active = RoomState {
        total: 42,
        ..room_state_initial.clone()
    };

    let entry_ascii = EntryRecord {
        version: ENTRY_RECORD_VERSION,
        number: 1,
        actor,
        slot,
        block_time_ms: base_time_ms + 12_345,
        block_id: 20_412,
        message: msg_ascii.to_owned(),
        username: username_sample.to_owned(),
    };
    let entry_utf8_140 = EntryRecord {
        version: ENTRY_RECORD_VERSION,
        number: 2,
        actor,
        slot,
        block_time_ms: base_time_ms + 72_345,
        block_id: 20_413,
        message: msg_utf8_140.clone(),
        username: "pioneer-2".to_owned(),
    };
    let entry_empty = EntryRecord {
        version: ENTRY_RECORD_VERSION,
        number: 3,
        actor,
        slot,
        block_time_ms: base_time_ms + 132_345,
        block_id: 20_414,
        message: String::new(),
        username: String::new(),
    };
    let username_marker = UsernameMarker {
        version: MARKER_VERSION,
        number: 1,
        actor,
    };

    let mint_state = MintState {
        version: MINT_STATE_VERSION,
        salt,
        staging,
        definition: def_pda,
        master: mstr_pda,
        price: 0,
        treasury,
        name: "Logos Pioneers".to_owned(),
        uri: PIONEERS_ART_URI.to_owned(),
        supply: DEFAULT_PIONEERS_SUPPLY,
        minted: 12,
    };

    let actor_state_0 = RoomActorState {
        nonce: 0,
        pending: None,
    };
    let actor_state_1 = RoomActorState {
        nonce: 1,
        pending: None,
    };

    let read_reply = RoomReadReply {
        total: 42,
        cap: DEFAULT_ROOM_CAP,
        first_line: DEFAULT_FIRST_LINE,
    };

    let selector = room_gated_selector();
    let gated_ascii = RoomGated {
        submission_id,
        slot,
        actor,
        nonce: 0,
        expires_at: base_time_ms + 3_600_000,
        number: 1,
        message: msg_ascii.to_owned(),
        username: username_sample.to_owned(),
    };
    let gated_utf8_140 = RoomGated {
        submission_id,
        slot,
        actor,
        nonce: 0,
        expires_at: base_time_ms + 7_200_000,
        number: 2,
        message: msg_utf8_140.clone(),
        username: "pioneer-2".to_owned(),
    };

    let doc = json!({
        "version": 3,
        "product": "Logos Pioneers",
        "constants": {
            "pioneers_art_uri": PIONEERS_ART_URI,
            "pioneers_art_uri_bytes": PIONEERS_ART_URI.len(),
            "max_message_bytes": MAX_MESSAGE_BYTES,
            "max_username_bytes": MAX_USERNAME_BYTES,
            "default_supply": DEFAULT_PIONEERS_SUPPLY.to_string(),
            "default_copies": DEFAULT_PIONEERS_COPIES.to_string(),
            "default_room_cap": DEFAULT_ROOM_CAP,
            "default_first_line": DEFAULT_FIRST_LINE,
            "submission_id_hex": DEFAULT_SUBMISSION_ID_HEX,
            "room_gated_selector_name": std::str::from_utf8(ROOM_GATED_SELECTOR_NAME).unwrap(),
            "room_gated_selector_hex": hex(&selector),
            "domains": {
                "mint_config": std::str::from_utf8(DOMAIN_MINT_CONFIG).unwrap(),
                "mint_definition": std::str::from_utf8(DOMAIN_MINT_DEFINITION).unwrap(),
                "mint_master": std::str::from_utf8(DOMAIN_MINT_MASTER).unwrap(),
                "room_state": std::str::from_utf8(DOMAIN_ROOM_STATE).unwrap(),
                "room_entry": std::str::from_utf8(DOMAIN_ROOM_ENTRY).unwrap(),
                "room_slot": std::str::from_utf8(DOMAIN_ROOM_SLOT).unwrap(),
                "room_actor": std::str::from_utf8(DOMAIN_ROOM_ACTOR).unwrap(),
                "room_username": std::str::from_utf8(DOMAIN_ROOM_USERNAME).unwrap(),
            }
        },
        "pdas": {
            "inputs": {
                "mint_program_b58": mint_program.to_string(),
                "mint_program_hex": hex(mint_program.value()),
                "room_program_b58": room_program.to_string(),
                "room_program_hex": hex(room_program.value()),
                "salt_hex": hex(&salt),
                "staging_b58": staging.to_string(),
                "staging_hex": hex(staging.value()),
                "slot_hex": hex(&slot),
                "actor_b58": actor.to_string(),
                "actor_hex": hex(actor.value()),
                "username": username_sample,
            },
            "mint": {
                "config_seed_hex": seed_hex(&cfg_seed),
                "config_pda_b58": cfg_pda.to_string(),
                "config_pda_hex": hex(cfg_pda.value()),
                "definition_seed_hex": seed_hex(&def_seed),
                "definition_pda_b58": def_pda.to_string(),
                "definition_pda_hex": hex(def_pda.value()),
                "master_seed_hex": seed_hex(&mstr_seed),
                "master_pda_b58": mstr_pda.to_string(),
                "master_pda_hex": hex(mstr_pda.value()),
            },
            "room": {
                "room_state_seed_hex": seed_hex(&rs_seed),
                "room_state_pda_b58": rs_pda.to_string(),
                "room_state_pda_hex": hex(rs_pda.value()),
                "entry_1_seed_hex": seed_hex(&e1_seed),
                "entry_1_pda_b58": e1_pda.to_string(),
                "entry_1_pda_hex": hex(e1_pda.value()),
                "entry_42_seed_hex": seed_hex(&e42_seed),
                "entry_42_pda_b58": e42_pda.to_string(),
                "entry_42_pda_hex": hex(e42_pda.value()),
                "slot_marker_seed_hex": seed_hex(&sm_seed),
                "slot_marker_pda_b58": sm_pda.to_string(),
                "slot_marker_pda_hex": hex(sm_pda.value()),
                "actor_marker_seed_hex": seed_hex(&am_seed),
                "actor_marker_pda_b58": am_pda.to_string(),
                "actor_marker_pda_hex": hex(am_pda.value()),
                "username_marker_seed_hex": seed_hex(&um_seed),
                "username_marker_pda_b58": um_pda.to_string(),
                "username_marker_pda_hex": hex(um_pda.value()),
            }
        },
        "messages": {
            "mint_claim_public": {
                "variant": "MintMessage::Claim",
                "tag": 1,
                "payer_b58": buyer_pub.to_string(),
                "payer_hex": hex(buyer_pub.value()),
                "to_b58": buyer_pub.to_string(),
                "to_hex": hex(buyer_pub.value()),
                "borsh_hex": hex(&claim_pub_bytes),
                "borsh_bytes": claim_pub_bytes,
            },
            "mint_claim_private": {
                "variant": "MintMessage::Claim",
                "tag": 1,
                "payer_alias_b58": payer_alias.to_string(),
                "payer_alias_hex": hex(payer_alias.value()),
                "hold_alias_b58": hold_alias.to_string(),
                "hold_alias_hex": hex(hold_alias.value()),
                "borsh_hex": hex(&claim_priv_bytes),
                "borsh_bytes": claim_priv_bytes,
            },
            "mint_init": {
                "variant": "MintMessage::Init",
                "tag": 0,
                "salt_hex": hex(&salt),
                "name": "Logos Pioneers",
                "printable_supply": DEFAULT_PIONEERS_SUPPLY.to_string(),
                "standard": "Simple",
                "uri": PIONEERS_ART_URI,
                "creators": "Logos Pioneers",
                "price": "0",
                "treasury_b58": treasury.to_string(),
                "borsh_hex": hex(&mint_init_bytes),
                "borsh_bytes": mint_init_bytes,
            },
            "room_init": {
                "variant": "RoomMessage::Init",
                "tag": 2,
                "borsh_hex": hex(&room_init_bytes),
                "borsh_bytes": room_init_bytes,
            },
            "room_read_state": {
                "variant": "RoomMessage::ReadState",
                "tag": 1,
                "borsh_hex": hex(&room_read_state_bytes),
                "borsh_bytes": room_read_state_bytes,
            },
            "room_act_empty": {
                "variant": "RoomMessage::Act",
                "tag": 0,
                "slot_hex": hex(&slot),
                "message": "",
                "message_utf8_len": 0,
                "username": "",
                "borsh_hex": hex(&room_act_empty_bytes),
                "borsh_bytes": room_act_empty_bytes,
            },
            "room_act_ascii": {
                "variant": "RoomMessage::Act",
                "tag": 0,
                "slot_hex": hex(&slot),
                "message": msg_ascii,
                "message_utf8_len": msg_ascii.len(),
                "username": username_sample,
                "borsh_hex": hex(&room_act_ascii_bytes),
                "borsh_bytes": room_act_ascii_bytes,
            },
            "room_act_utf8_140": {
                "variant": "RoomMessage::Act",
                "tag": 0,
                "slot_hex": hex(&slot),
                "message": msg_utf8_140,
                "message_utf8_len": msg_utf8_140.len(),
                "username": "pioneer-2",
                "borsh_hex": hex(&room_act_utf8_140_bytes),
                "borsh_bytes": room_act_utf8_140_bytes,
            },
        },
        "states": {
            "room_state_initial": {
                "decoded": {
                    "version": room_state_initial.version,
                    "total": room_state_initial.total,
                    "cap": room_state_initial.cap,
                    "first_line": room_state_initial.first_line,
                    "gate_b58": room_state_initial.gate.to_string(),
                    "gate_image_id_hex": hex(&room_state_initial.gate_image_id),
                    "nft_program_b58": room_state_initial.nft_program.to_string(),
                    "collection_b58": room_state_initial.collection.to_string(),
                    "submission_id_hex": hex(&room_state_initial.submission_id),
                    "zone_id_hex": hex(&room_state_initial.zone_id),
                },
                "borsh_hex": hex(&room_state_initial.encode()),
                "borsh_bytes": room_state_initial.encode(),
            },
            "room_state_active": {
                "decoded": {
                    "version": room_state_active.version,
                    "total": room_state_active.total,
                    "cap": room_state_active.cap,
                    "first_line": room_state_active.first_line,
                    "gate_b58": room_state_active.gate.to_string(),
                    "gate_image_id_hex": hex(&room_state_active.gate_image_id),
                    "nft_program_b58": room_state_active.nft_program.to_string(),
                    "collection_b58": room_state_active.collection.to_string(),
                    "submission_id_hex": hex(&room_state_active.submission_id),
                    "zone_id_hex": hex(&room_state_active.zone_id),
                },
                "borsh_hex": hex(&room_state_active.encode()),
                "borsh_bytes": room_state_active.encode(),
            },
            "entry_record_ascii": {
                "decoded": {
                    "version": entry_ascii.version,
                    "number": entry_ascii.number,
                    "actor_b58": entry_ascii.actor.to_string(),
                    "actor_hex": hex(entry_ascii.actor.value()),
                    "slot_hex": hex(&entry_ascii.slot),
                    "block_time_ms": entry_ascii.block_time_ms,
                    "block_id": entry_ascii.block_id,
                    "message": entry_ascii.message,
                    "username": entry_ascii.username,
                },
                "borsh_hex": hex(&entry_ascii.encode()),
                "borsh_bytes": entry_ascii.encode(),
            },
            "entry_record_utf8_140": {
                "decoded": {
                    "version": entry_utf8_140.version,
                    "number": entry_utf8_140.number,
                    "actor_b58": entry_utf8_140.actor.to_string(),
                    "actor_hex": hex(entry_utf8_140.actor.value()),
                    "slot_hex": hex(&entry_utf8_140.slot),
                    "block_time_ms": entry_utf8_140.block_time_ms,
                    "block_id": entry_utf8_140.block_id,
                    "message": entry_utf8_140.message,
                    "username": entry_utf8_140.username,
                },
                "borsh_hex": hex(&entry_utf8_140.encode()),
                "borsh_bytes": entry_utf8_140.encode(),
            },
            "entry_record_empty": {
                "decoded": {
                    "version": entry_empty.version,
                    "number": entry_empty.number,
                    "actor_b58": entry_empty.actor.to_string(),
                    "actor_hex": hex(entry_empty.actor.value()),
                    "slot_hex": hex(&entry_empty.slot),
                    "block_time_ms": entry_empty.block_time_ms,
                    "block_id": entry_empty.block_id,
                    "message": entry_empty.message,
                    "username": entry_empty.username,
                },
                "borsh_hex": hex(&entry_empty.encode()),
                "borsh_bytes": entry_empty.encode(),
            },
            "username_marker": {
                "decoded": {
                    "version": username_marker.version,
                    "number": username_marker.number,
                    "actor_b58": username_marker.actor.to_string(),
                    "actor_hex": hex(username_marker.actor.value()),
                },
                "borsh_hex": hex(&username_marker.encode()),
                "borsh_bytes": username_marker.encode(),
            },
            "mint_state": {
                "decoded": {
                    "version": mint_state.version,
                    "salt_hex": hex(&mint_state.salt),
                    "staging_b58": mint_state.staging.to_string(),
                    "definition_b58": mint_state.definition.to_string(),
                    "master_b58": mint_state.master.to_string(),
                    "price": mint_state.price.to_string(),
                    "treasury_b58": mint_state.treasury.to_string(),
                    "name": mint_state.name,
                    "uri": mint_state.uri,
                    "supply": mint_state.supply.to_string(),
                    "minted": mint_state.minted,
                },
                "borsh_hex": hex(&mint_state.encode()),
                "borsh_bytes": mint_state.encode(),
            },
            "room_actor_state_nonce_0": {
                "decoded": { "nonce": 0, "pending": null },
                "borsh_hex": hex(&actor_state_0.encode()),
                "borsh_bytes": actor_state_0.encode(),
            },
            "room_actor_state_nonce_1": {
                "decoded": { "nonce": 1, "pending": null },
                "borsh_hex": hex(&actor_state_1.encode()),
                "borsh_bytes": actor_state_1.encode(),
            },
            "room_read_reply": {
                "decoded": {
                    "total": read_reply.total,
                    "cap": read_reply.cap,
                    "first_line": read_reply.first_line,
                },
                "borsh_hex": hex(&borsh::to_vec(&read_reply).unwrap()),
                "borsh_bytes": borsh::to_vec(&read_reply).unwrap(),
            },
        },
        "events": {
            "room_gated_ascii": {
                "selector_hex": hex(&selector),
                "decoded": {
                    "submission_id_hex": hex(&gated_ascii.submission_id),
                    "slot_hex": hex(&gated_ascii.slot),
                    "actor_b58": gated_ascii.actor.to_string(),
                    "actor_hex": hex(gated_ascii.actor.value()),
                    "nonce": gated_ascii.nonce,
                    "expires_at": gated_ascii.expires_at,
                    "number": gated_ascii.number,
                    "message": gated_ascii.message,
                    "username": gated_ascii.username,
                },
                "data_hex": hex(&borsh::to_vec(&gated_ascii).unwrap()),
                "data_bytes": borsh::to_vec(&gated_ascii).unwrap(),
            },
            "room_gated_utf8_140": {
                "selector_hex": hex(&selector),
                "decoded": {
                    "submission_id_hex": hex(&gated_utf8_140.submission_id),
                    "slot_hex": hex(&gated_utf8_140.slot),
                    "actor_b58": gated_utf8_140.actor.to_string(),
                    "actor_hex": hex(gated_utf8_140.actor.value()),
                    "nonce": gated_utf8_140.nonce,
                    "expires_at": gated_utf8_140.expires_at,
                    "number": gated_utf8_140.number,
                    "message": gated_utf8_140.message,
                    "username": gated_utf8_140.username,
                },
                "data_hex": hex(&borsh::to_vec(&gated_utf8_140).unwrap()),
                "data_bytes": borsh::to_vec(&gated_utf8_140).unwrap(),
            },
        }
    });

    println!("{}", serde_json::to_string_pretty(&doc).unwrap());
}
