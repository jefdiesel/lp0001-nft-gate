// SPDX-License-Identifier: MIT OR Apache-2.0
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { b58encode, hex } from '../basecamp/qml/verify.mjs';
import {
  DEFAULT_COPIES,
  DEFAULT_FIRST_LINE,
  DEFAULT_ROOM_CAP,
  DEFAULT_SUPPLY,
  MAX_MESSAGE_BYTES,
  MAX_USERNAME_BYTES,
  PIONEERS_ART_URI,
  decodeEntryRecord,
  decodeMintState,
  decodeRoomGated,
  decodeRoomReadReply,
  decodeRoomState,
  decodeUsernameMarker,
  encodeMintClaim,
  encodeRoomAct,
  encodeRoomInit,
  encodeRoomReadState,
  mintConfigPda,
  mintConfigSeed,
  mintDefinitionPda,
  mintDefinitionSeed,
  mintMasterPda,
  mintMasterSeed,
  roomActorMarkerPda,
  roomActorMarkerSeed,
  roomEntryPda,
  roomEntrySeed,
  roomGatedSelector,
  roomSlotMarkerPda,
  roomSlotMarkerSeed,
  roomStatePda,
  roomStateSeed,
  roomUsernameMarkerPda,
  roomUsernameMarkerSeed,
} from '../basecamp/qml/pioneers_codec.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const VEC = JSON.parse(
  fs.readFileSync(path.resolve(__dirname, '../../vectors/pioneers-vectors.json'), 'utf8'),
);

test('constants match Rust pioneers-vectors.json', () => {
  assert.equal(PIONEERS_ART_URI, VEC.constants.pioneers_art_uri);
  assert.equal(MAX_MESSAGE_BYTES, VEC.constants.max_message_bytes);
  assert.equal(MAX_USERNAME_BYTES, VEC.constants.max_username_bytes);
  assert.equal(DEFAULT_SUPPLY, VEC.constants.default_supply);
  assert.equal(DEFAULT_COPIES, VEC.constants.default_copies);
  assert.equal(DEFAULT_ROOM_CAP, VEC.constants.default_room_cap);
  assert.equal(DEFAULT_FIRST_LINE, VEC.constants.default_first_line);
  assert.equal(hex(roomGatedSelector()), VEC.constants.room_gated_selector_hex);
});

test('mint and room PDA derivations match Rust vectors byte-for-byte', () => {
  const inp = VEC.pdas.inputs;
  const mp = inp.mint_program_b58;
  const rp = inp.room_program_b58;
  const salt = inp.salt_hex;
  const staging = inp.staging_b58;
  const slot = inp.slot_hex;
  const actor = inp.actor_b58;

  assert.equal(hex(mintConfigSeed(salt, staging)), VEC.pdas.mint.config_seed_hex);
  assert.equal(b58encode(mintConfigPda(mp, salt, staging)), VEC.pdas.mint.config_pda_b58);
  assert.equal(hex(mintDefinitionSeed(salt, staging)), VEC.pdas.mint.definition_seed_hex);
  assert.equal(b58encode(mintDefinitionPda(mp, salt, staging)), VEC.pdas.mint.definition_pda_b58);
  assert.equal(hex(mintMasterSeed(salt, staging)), VEC.pdas.mint.master_seed_hex);
  assert.equal(b58encode(mintMasterPda(mp, salt, staging)), VEC.pdas.mint.master_pda_b58);

  assert.equal(hex(roomStateSeed()), VEC.pdas.room.room_state_seed_hex);
  assert.equal(b58encode(roomStatePda(rp)), VEC.pdas.room.room_state_pda_b58);
  assert.equal(hex(roomEntrySeed(1)), VEC.pdas.room.entry_1_seed_hex);
  assert.equal(b58encode(roomEntryPda(rp, 1)), VEC.pdas.room.entry_1_pda_b58);
  assert.equal(hex(roomEntrySeed(42)), VEC.pdas.room.entry_42_seed_hex);
  assert.equal(b58encode(roomEntryPda(rp, 42)), VEC.pdas.room.entry_42_pda_b58);
  assert.equal(hex(roomSlotMarkerSeed(slot)), VEC.pdas.room.slot_marker_seed_hex);
  assert.equal(b58encode(roomSlotMarkerPda(rp, slot)), VEC.pdas.room.slot_marker_pda_b58);
  assert.equal(hex(roomActorMarkerSeed(actor)), VEC.pdas.room.actor_marker_seed_hex);
  assert.equal(b58encode(roomActorMarkerPda(rp, actor)), VEC.pdas.room.actor_marker_pda_b58);
  assert.equal(hex(roomUsernameMarkerSeed(inp.username)), VEC.pdas.room.username_marker_seed_hex);
  assert.equal(b58encode(roomUsernameMarkerPda(rp, inp.username)), VEC.pdas.room.username_marker_pda_b58);
});

test('message encoders match Rust vectors (public/private Claim, Act empty, ASCII, and 140B UTF-8)', () => {
  const pubClaim = VEC.messages.mint_claim_public;
  assert.deepEqual(encodeMintClaim(pubClaim.payer_b58, pubClaim.to_b58), pubClaim.borsh_bytes);

  const privClaim = VEC.messages.mint_claim_private;
  assert.deepEqual(
    encodeMintClaim(privClaim.payer_alias_b58, privClaim.hold_alias_b58),
    privClaim.borsh_bytes,
  );

  assert.deepEqual(encodeRoomInit(), VEC.messages.room_init.borsh_bytes);
  assert.deepEqual(encodeRoomReadState(), VEC.messages.room_read_state.borsh_bytes);

  const actEmpty = VEC.messages.room_act_empty;
  assert.equal(actEmpty.message_utf8_len, 0);
  assert.deepEqual(encodeRoomAct(actEmpty.slot_hex, actEmpty.message, actEmpty.username), actEmpty.borsh_bytes);

  const actAscii = VEC.messages.room_act_ascii;
  assert.deepEqual(encodeRoomAct(actAscii.slot_hex, actAscii.message, actAscii.username), actAscii.borsh_bytes);

  const actUtf8 = VEC.messages.room_act_utf8_140;
  assert.equal(actUtf8.message_utf8_len, 140);
  assert.deepEqual(encodeRoomAct(actUtf8.slot_hex, actUtf8.message, actUtf8.username), actUtf8.borsh_bytes);
});

test('state, reply, and event decoders match Rust vectors byte-for-byte', () => {
  for (const key of ['room_state_initial', 'room_state_active']) {
    const v = VEC.states[key];
    const got = decodeRoomState(v.borsh_bytes);
    assert.deepEqual(got, {
      version: v.decoded.version,
      total: v.decoded.total,
      cap: v.decoded.cap,
      firstLine: v.decoded.first_line,
      gate: v.decoded.gate_b58,
      gateImageId: v.decoded.gate_image_id_hex,
      nftProgram: v.decoded.nft_program_b58,
      collection: v.decoded.collection_b58,
      submissionId: v.decoded.submission_id_hex,
      zoneId: v.decoded.zone_id_hex,
    });
  }
  assert.equal(decodeRoomState([]), null);

  for (const key of ['entry_record_ascii', 'entry_record_utf8_140', 'entry_record_empty']) {
    const v = VEC.states[key];
    const got = decodeEntryRecord(v.borsh_bytes);
    assert.deepEqual(got, {
      version: v.decoded.version,
      number: v.decoded.number,
      actor: v.decoded.actor_b58,
      actorHex: v.decoded.actor_hex,
      slot: v.decoded.slot_hex,
      blockTimeMs: v.decoded.block_time_ms,
      blockId: v.decoded.block_id,
      message: v.decoded.message,
      username: v.decoded.username,
    });
  }
  assert.equal(decodeEntryRecord([]), null);

  const um = VEC.states.username_marker;
  assert.deepEqual(decodeUsernameMarker(um.borsh_bytes), {
    version: um.decoded.version,
    number: um.decoded.number,
    actor: um.decoded.actor_b58,
    actorHex: um.decoded.actor_hex,
  });
  assert.equal(decodeUsernameMarker([]), null);

  const ms = VEC.states.mint_state;
  assert.deepEqual(decodeMintState(ms.borsh_bytes), {
    version: ms.decoded.version,
    salt: ms.decoded.salt_hex,
    staging: ms.decoded.staging_b58,
    definition: ms.decoded.definition_b58,
    master: ms.decoded.master_b58,
    price: ms.decoded.price,
    treasury: ms.decoded.treasury_b58,
    name: ms.decoded.name,
    uri: ms.decoded.uri,
    supply: ms.decoded.supply,
    minted: ms.decoded.minted,
  });
  assert.equal(decodeMintState([]), null);

  const rr = VEC.states.room_read_reply;
  assert.deepEqual(decodeRoomReadReply(rr.borsh_bytes), {
    total: rr.decoded.total,
    cap: rr.decoded.cap,
    firstLine: rr.decoded.first_line,
  });

  for (const key of ['room_gated_ascii', 'room_gated_utf8_140']) {
    const ev = VEC.events[key];
    assert.equal(hex(roomGatedSelector()), ev.selector_hex);
    assert.deepEqual(decodeRoomGated(ev.data_bytes), {
      submissionId: ev.decoded.submission_id_hex,
      slot: ev.decoded.slot_hex,
      actor: ev.decoded.actor_b58,
      actorHex: ev.decoded.actor_hex,
      nonce: ev.decoded.nonce,
      expiresAt: ev.decoded.expires_at,
      number: ev.decoded.number,
      message: ev.decoded.message,
      username: ev.decoded.username,
    });
  }
});

test('pioneers_codec.mjs stays QML-safe (no BigInt, TextEncoder, optional chaining)', () => {
  const src = fs
    .readFileSync(path.resolve(__dirname, '../basecamp/qml/pioneers_codec.mjs'), 'utf8')
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/\/\/.*$/gm, '');
  assert.equal(/\bBigInt\b|\d+n\b|TextEncoder|TextDecoder|crypto\.subtle|\?\.|\?\?/.test(src), false);
});
