// SPDX-License-Identifier: MIT OR Apache-2.0
// Tests for Logos Pioneers UI logic (`pioneers_ui.mjs`), module-backed `chunk.mjs` transport,
// Names Wallet SDK 1.1 path (against BOTH built-in `logos_pioneers_core` AND fake `names`),
// room list decoding from committed wire vectors, and strict Qt 6.11 V4 syntax guard.

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';

import * as SDK from '../basecamp/qml/NamesWalletSDK.mjs';
import * as Ui from '../basecamp/qml/pioneers_ui.mjs';
import * as Stub from '../basecamp/qml/StubModule.mjs';
import * as Chunk from '../basecamp/qml/chunk.mjs';
import * as Codec from '../basecamp/qml/pioneers_codec.mjs';
import * as Networks from '../basecamp/qml/networks.mjs';
import * as Verify from '../basecamp/qml/verify.mjs';

const VECTORS = JSON.parse(
  readFileSync(new URL('../../vectors/pioneers-vectors.json', import.meta.url), 'utf8'),
);

const FX_ZSTD_MANIFEST = JSON.parse(
  readFileSync(new URL('./fixtures/v2-zstd-manifest.json', import.meta.url), 'utf8'),
);
const FX_ZSTD_PIECE = JSON.parse(
  readFileSync(new URL('./fixtures/v2-zstd-piece-0.json', import.meta.url), 'utf8'),
);
const ZSTD_ART_CID = 'cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw';
const ZSTD_ART_SHA256 = '2e0db54149523ab75e4cd3f55d0a5fc8420e6934c5e6a250c856ef77c6b5b836';

function stripJsCommentsAndStrings(src) {
  return src
    .replace(/\/\*[\s\S]*?\*\//g, ' ')
    .replace(/(^|[^:])\/\/.*$/gm, '$1 ')
    .replace(/"(?:\\.|[^"\\])*"/g, '""')
    .replace(/'(?:\\.|[^'\\])*'/g, "''");
}

test('UTF-8 byte counter and room message validation (ASCII, accented, CJK, emoji, exact 140 bytes)', () => {
  assert.equal(Ui.utf8ByteLength(''), 0);
  assert.equal(Ui.utf8ByteLength('Hello'), 5);
  assert.equal(Ui.utf8ByteLength('café'), 5); // é = 2 bytes
  assert.equal(Ui.utf8ByteLength('星'), 3);
  assert.equal(Ui.utf8ByteLength('🚀'), 4);
  assert.equal(Ui.utf8ByteLength('é星🚀'), 9);

  assert.equal(Ui.validateRoomMessage('').ok, false);
  assert.equal(Ui.validateRoomMessage('Hello Pioneers!').ok, true);
  assert.equal(Ui.validateRoomMessage('a'.repeat(140)).ok, true);
  assert.equal(Ui.validateRoomMessage('a'.repeat(140)).remaining, 0);
  assert.equal(Ui.validateRoomMessage('a'.repeat(141)).ok, false);
  assert.equal(Ui.validateRoomMessage('🚀'.repeat(35)).bytes, 140);
  assert.equal(Ui.validateRoomMessage('🚀'.repeat(35)).ok, true);
  assert.equal(Ui.validateRoomMessage('🚀'.repeat(36)).ok, false);
  assert.equal(Ui.validateRoomMessage('line1\nline2').ok, false);
  assert.equal(Ui.validateRoomMessage('tab\there').ok, false);
});

test('State -> plain words for balances, faucet, claim, and enter steps', () => {
  assert.equal(Ui.balanceSummaryLine('0', '0', '25000000'), 'No test LEZ yet.');
  assert.match(Ui.balanceSummaryLine('5000000', '0', '25000000'), /below what a full run needs/i);
  assert.match(Ui.balanceSummaryLine('25000000', '0', '25000000'), /Ready for a full run/);
  assert.equal(Ui.formatLez('25000000'), '25,000,000 LEZ');
  assert.equal(Ui.addDecimalStrings('15500000', '9500000'), '25000000');

  assert.equal(Ui.faucetStatusLine('', '', null), "The faucet isn't set up yet.");
  assert.equal(Ui.faucetStatusLine('https://lez.itsremi.app/faucet/pioneers', 'asking', null), 'Asking the faucet…');
  assert.equal(
    Ui.faucetStatusLine('https://lez.itsremi.app/faucet/pioneers', 'waiting', { amount: '25000000' }),
    'Sent 25,000,000 LEZ. It arrives in about a minute.',
  );
  assert.equal(
    Ui.faucetStatusLine('https://lez.itsremi.app/faucet/pioneers', 'error', { error: 'the Logos Pioneers faucet is closed' }),
    'the Logos Pioneers faucet is closed',
  );

  assert.equal(Ui.validateFaucetUrl('https://lez.itsremi.app/faucet/pioneers').ok, true);
  assert.equal(Ui.validateFaucetUrl('http://127.0.0.1:3041/faucet/pioneers').ok, true);
  assert.equal(Ui.validateFaucetUrl('http://localhost:3041/faucet/pioneers').ok, true);
  assert.equal(Ui.validateFaucetUrl('http://example.com/faucet').ok, false);
  assert.equal(Ui.validateFaucetUrl('file:///etc/passwd').ok, false);

  assert.match(Ui.claimStatusLine({ state: 'running', phase: 'shield' }, false), /Moving LEZ/);
  assert.match(Ui.claimStatusLine({ state: 'running', phase: 'prove' }, false), /about 8 minutes/);
  assert.equal(
    Ui.claimStatusLine({ state: 'done' }, false),
    'You hold a Logos Pioneers NFT, in your private account.',
  );
  assert.equal(
    Ui.enterStatusLine({ state: 'running', status: { state: 'proving', elapsed_seconds: 125 } }, null, false),
    'Proving that you hold a Pioneer, without showing which account (2:05, about 8 minutes)…',
  );
  assert.equal(
    Ui.enterStatusLine(null, { state: 'done', result: { number: 7 } }, false),
    "You're #7 in the room.",
  );

  const summary = Ui.proofApprovalSummary('Public/BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH', 'Hello!');
  assert.ok(summary.whatBecomesPublic.some((l) => l.includes('BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH')));
  assert.ok(summary.whatBecomesPublic.some((l) => l.includes('Hello!')));
  assert.ok(summary.whatStaysPrivate.some((l) => /which private account/i.test(l)));
});

test('networks.mjs exposes empty testnet04 mint/room/collection slots and faucet URL', () => {
  assert.equal(Networks.PIONEERS_TESTNET04.mintProgram, '');
  assert.equal(Networks.PIONEERS_TESTNET04.roomProgram, '');
  assert.equal(Networks.PIONEERS_TESTNET04.roomState, '');
  assert.equal(Networks.PIONEERS_TESTNET04.collection, '');
  assert.equal(Networks.PIONEERS_TESTNET04.faucetUrl, 'https://lez.itsremi.app/faucet/pioneers');

  const resolved = Networks.resolveConfig(Networks.NETWORKS.testnet04, {});
  assert.equal(resolved.pioneersDeployed, false);
  assert.equal(resolved.faucetUrl, 'https://lez.itsremi.app/faucet/pioneers');

  const deployed = Networks.resolveConfig(Networks.NETWORKS.testnet04, {
    mintProgram: VECTORS.pdas.inputs.mint_program_b58,
    roomProgram: VECTORS.pdas.inputs.room_program_b58,
    pioneersCollection: VECTORS.pdas.mint.definition_pda_b58,
  });
  assert.equal(deployed.pioneersDeployed, true);
});

test('loadRoomEntries decodes committed RoomState and EntryRecords via module transport', async () => {
  const roomProg = VECTORS.pdas.inputs.room_program_b58;
  const statePda = Verify.b58encode(Codec.roomStatePda(roomProg));
  const e1Pda = Verify.b58encode(Codec.roomEntryPda(roomProg, 1));
  const e2Pda = Verify.b58encode(Codec.roomEntryPda(roomProg, 2));

  // Use committed RoomState (patch total=2 at byte 1..9) and committed EntryRecords #1 & #2.
  const stateBytes = Uint8Array.from(VECTORS.states.room_state_active.borsh_bytes);
  stateBytes[1] = 2; // total = 2
  const e1Bytes = Uint8Array.from(VECTORS.states.entry_record_ascii.borsh_bytes);
  const e2Bytes = Uint8Array.from(VECTORS.states.entry_record_utf8_140.borsh_bytes);
  e2Bytes[1] = 2; // number = 2
  const progBytes = Array.from(Verify.b58decode32(roomProg));

  const fakeRead = (method, paramsJson, cb) => {
    assert.equal(method, 'getAccountView');
    const p = JSON.parse(paramsJson)[0];
    let bytes = null;
    if (p.account_id === statePda) bytes = stateBytes;
    if (p.account_id === e1Pda) bytes = e1Bytes;
    if (p.account_id === e2Pda) bytes = e2Bytes;
    const reply = bytes
      ? { ok: true, result: { data: { actor_states: { [roomProg]: Array.from(bytes) } } } }
      : { ok: true, result: null };
    cb(JSON.stringify(reply));
  };

  const rpcCall = Ui.makeModuleRpcTransport(fakeRead);
  const res = await new Promise((resolve) => Ui.loadRoomEntries(rpcCall, roomProg, resolve));
  assert.equal(res.ok, true);
  assert.equal(res.initialized, true);
  assert.equal(res.total, 2);
  assert.equal(res.entries.length, 2);
  assert.equal(res.entries[0].number, 1);
  assert.equal(res.entries[0].message, VECTORS.states.entry_record_ascii.decoded.message);
  assert.equal(res.entries[1].number, 2);
  assert.equal(res.entries[1].message, VECTORS.states.entry_record_utf8_140.decoded.message);
});

test('chunk.mjs loads and verifies live v2 zstd art through injectable module RPC transport (zero XHR)', async () => {
  const byHash = {
    [FX_ZSTD_MANIFEST.hash]: FX_ZSTD_MANIFEST.result,
    [FX_ZSTD_PIECE.hash]: FX_ZSTD_PIECE.result,
  };
  const fakeRead = (method, paramsJson, cb) => {
    assert.equal(method, 'getTransaction');
    const hash = JSON.parse(paramsJson)[0];
    cb(JSON.stringify({ ok: true, result: byHash[hash] || null }));
  };
  const rpcCall = Ui.makeModuleRpcTransport(fakeRead);
  const res = await new Promise((resolve) =>
    Chunk.loadChunkFile('', ZSTD_ART_CID, resolve, {
      rpcCall,
      programs: Networks.DEPLOYED_TESTNET04.chunkPrograms,
    }),
  );
  assert.equal(res.ok, true, res.error || 'expected ok');
  assert.equal(res.sha256, ZSTD_ART_SHA256);
  assert.equal(res.mime, 'image/png');
  assert.ok(res.dataUrl.startsWith('data:image/png;base64,'));
});

test('ONE SDK path works against BOTH built-in logos_pioneers_core AND fake Names Wallet', async () => {
  // ── Case A: Names not installed -> SDK picks built-in `logos_pioneers_core` ──
  const builtinBridge = Stub.createStubBridge('empty');
  const sdkA = SDK.create({
    wallets: Ui.CANDIDATE_WALLETS,
    call: (mod, method, args, cb) => {
      builtinBridge.callModuleAsync(mod, method, args, cb);
      return true;
    },
    later: (fn) => fn(),
  });
  const probedA = await new Promise((r) => sdkA.listWallets(r));
  const pickA = Ui.pickStartupWallet(probedA);
  assert.equal(pickA.module, Ui.CORE_MODULE);
  assert.equal(pickA.label, 'Wallet: built into Logos Pioneers');

  sdkA.wallets = probedA;
  assert.equal(sdkA.chooseWallet(pickA.module), true);
  const checkA = await new Promise((r) => sdkA.check({}, r));
  assert.equal(checkA.state, 'disconnected');

  // Connect -> approve -> faucet -> claim (proposePrivateCall) -> separate proof -> enter (proposeCall)
  const accReq = await new Promise((r) => sdkA.call('request_access', ['Connect'], r, (e) => assert.fail(e.error)));
  assert.equal(accReq.state, 'pending');
  builtinBridge.callModule(Ui.CORE_MODULE, 'approve_request', [accReq.request, '']);

  const grantedA = await new Promise((r) => sdkA.call('granted_accounts', [], r, (e) => assert.fail(e.error)));
  assert.equal(grantedA.connected, true);
  const pubAcctA = Ui.stripAccountPrefix(grantedA.accounts[0].account);
  const privAcctA = grantedA.accounts[1].account;

  const faucetA = JSON.parse(builtinBridge.callModule(Ui.CORE_MODULE, 'faucet', [JSON.stringify({ url: 'https://lez.itsremi.app/faucet/pioneers', account: pubAcctA })]));
  assert.equal(faucetA.ok, true);
  assert.equal(faucetA.amount, '25000000');

  const cfgA = {
    nftProgram: VECTORS.states.room_state_active.decoded.nft_program_b58,
    mintProgram: VECTORS.pdas.inputs.mint_program_b58,
    roomProgram: VECTORS.pdas.inputs.room_program_b58,
    pioneersCollection: VECTORS.pdas.mint.definition_pda_b58,
    submissionId: VECTORS.states.room_state_active.decoded.submission_id_hex,
  };
  const claimReq = await new Promise((r) =>
    sdkA.call('propose_private_call', [privAcctA, JSON.stringify(Ui.buildClaimPrivateCall(cfgA)), 'Claim'], r, (e) => assert.fail(e.error)),
  );
  assert.equal(claimReq.state, 'pending');
  const claimApproved = SDK.reply(builtinBridge.callModule(Ui.CORE_MODULE, 'approve_request', [claimReq.request, '']));
  assert.equal(claimApproved.ok, true);
  assert.equal(claimApproved.value.state, 'done');

  const proofReq = await new Promise((r) =>
    sdkA.call('request_membership_proof', [JSON.stringify(Ui.buildMembershipProofRequest(cfgA, pubAcctA, 'Hello!'))], r, (e) => assert.fail(e.error)),
  );
  assert.equal(proofReq.status.state, 'awaiting-approval');
  const proofApproved = SDK.reply(builtinBridge.callModule(Ui.CORE_MODULE, 'approve_request', [proofReq.request, '']));
  assert.equal(proofApproved.value.status.state, 'ready');
  const slotHex = proofApproved.value.status.proof.slot;

  const enterCall = Ui.buildRoomEnterCall(cfgA, slotHex, 'Hello!');
  const enterReq = await new Promise((r) =>
    sdkA.call('propose_call', [enterCall.programId, enterCall.accountsJson, enterCall.instructionHex, enterCall.summary], r, (e) => assert.fail(e.error)),
  );
  const enterApproved = SDK.reply(builtinBridge.callModule(Ui.CORE_MODULE, 'approve_request', [enterReq.request, '']));
  assert.equal(enterApproved.value.state, 'done');
  assert.equal(enterApproved.value.result.number, 1);

  // ── Case B: Names Wallet installed -> SDK picks `names`, handles onchain refusal cleanly ──
  const namesBridge = Stub.createStubBridge('names_wallet');
  const sdkB = SDK.create({
    wallets: Ui.CANDIDATE_WALLETS,
    call: (mod, method, args, cb) => {
      namesBridge.callModuleAsync(mod, method, args, cb);
      return true;
    },
    later: (fn) => fn(),
  });
  const probedB = await new Promise((r) => sdkB.listWallets(r));
  const pickB = Ui.pickStartupWallet(probedB);
  assert.equal(pickB.module, Ui.NAMES_MODULE);
  assert.equal(pickB.label, 'Wallet: Names Wallet');

  sdkB.wallets = probedB;
  assert.equal(sdkB.chooseWallet(pickB.module), true);
  const checkB = await new Promise((r) => sdkB.check({}, r));
  assert.equal(checkB.state, 'connected');
  assert.ok(checkB.accounts[0].account.startsWith('Public/'));

  // Names Wallet refuses on-chain membership proofs -> app detects and offers built-in wallet!
  const namesProofErr = await new Promise((resolve) =>
    sdkB.call(
      'request_membership_proof',
      [JSON.stringify(Ui.buildMembershipProofRequest(cfgA, checkB.accounts[0].account, 'Hi from Names'))],
      () => assert.fail('Names stub should refuse onchain proof'),
      resolve,
    ),
  );
  assert.equal(Ui.isOnchainProofUnsupported(namesProofErr.error), true);
});

test('Qt 6.11 V4 syntax guard across ALL miniapp/basecamp/qml/*.mjs and Main.qml', () => {
  const qmlDir = new URL('../basecamp/qml/', import.meta.url);
  const files = readdirSync(qmlDir).filter((f) => f.endsWith('.mjs') || f === 'Main.qml');
  assert.ok(files.includes('Main.qml'));
  assert.ok(files.includes('pioneers_ui.mjs'));
  assert.ok(files.includes('pioneers_codec.mjs'));
  assert.ok(files.includes('chunk.mjs'));
  assert.ok(files.includes('zstd.mjs'));

  const javaReservedDecl = /\b(?:function|var|property\s+\w+)\s+(?:short|int|char|long|byte|float|double|final|abstract|boolean|goto|native|synchronized|throws|transient|volatile|package)\b/;

  for (const file of files) {
    const src = readFileSync(new URL(file, qmlDir), 'utf8');
    const code = stripJsCommentsAndStrings(src);
    assert.ok(!/\basync\b/.test(code), `${file}: async is forbidden in Qt 6.11 V4`);
    assert.ok(!/\bawait\b/.test(code), `${file}: await is forbidden in Qt 6.11 V4`);
    assert.ok(!/\bfunction\s*\*/.test(code), `${file}: generators are forbidden in Qt 6.11 V4`);
    assert.ok(!/\bBigInt\b/.test(code), `${file}: BigInt is forbidden in Qt 6.11 V4`);
    assert.ok(!/\b\d+n\b/.test(code), `${file}: BigInt literal is forbidden in Qt 6.11 V4`);
    assert.ok(!/\?\./.test(code), `${file}: optional chaining (?.) is forbidden in Qt 6.11 V4`);
    assert.ok(!/\?\?/.test(code), `${file}: nullish coalescing (??) is forbidden in Qt 6.11 V4`);
    assert.ok(!/\bTextEncoder\b/.test(code), `${file}: TextEncoder is forbidden in Qt 6.11 V4`);
    assert.ok(!/\bTextDecoder\b/.test(code), `${file}: TextDecoder is forbidden in Qt 6.11 V4`);
    assert.ok(!javaReservedDecl.test(code), `${file}: Java reserved word used as identifier`);
    // Forbid ES class field declarations (`class Foo { bar = 1 }`).
    assert.ok(!/\bclass\s+[A-Za-z_$]/.test(code), `${file}: ES class syntax / class fields are avoided for Qt 6.11 V4`);
  }
});
