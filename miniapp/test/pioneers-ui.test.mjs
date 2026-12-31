// SPDX-License-Identifier: MIT OR Apache-2.0
// Tests for Logos Pioneers UI logic (`pioneers_ui.mjs`), module-backed `chunk.mjs` transport,
// Names Wallet SDK 1.1 path (against BOTH built-in `logos_pioneers_core` AND fake `names`),
// room list decoding from committed wire vectors, and strict Qt 6.11 V4 syntax guard.

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, existsSync } from 'node:fs';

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

  assert.equal(Ui.validateRoomMessage('').ok, true);
  assert.equal(Ui.validateRoomMessage('').bytes, 0);
  assert.equal(Ui.validateRoomMessage('').remaining, 140);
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
    Ui.claimStatusLine({ state: 'failed', error: 'action REVERTS: insufficient print balance' }, false),
    'All 11,111 Logos Pioneers are claimed.',
  );
  assert.equal(
    Ui.enterStatusLine({ state: 'running', status: { state: 'proving', elapsed_seconds: 125 } }, null, false),
    'Proving that you hold a Pioneer, without showing which account (2:05, about 8 minutes)…',
  );
  assert.equal(
    Ui.enterStatusLine(null, { state: 'done', result: { number: 7 } }, false),
    'ACCESS GRANTED — You entered the room. You are Pioneer #7.',
  );
  assert.equal(
    Ui.enterStatusLine(null, { state: 'done', result: { number: 112 } }, false),
    'ACCESS GRANTED — You entered the room. You are Pioneer #112.',
  );
  assert.equal(
    Ui.enterStatusLine(null, { state: 'failed', error: 'room: full' }, false),
    'The room is full (all 1,111 entries are taken).',
  );

  const summary = Ui.proofApprovalSummary('Public/BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH', 'Hello!');
  assert.ok(summary.whatBecomesPublic.some((l) => l.includes('BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH')));
  assert.ok(summary.whatBecomesPublic.some((l) => l.includes('Hello!')));
  assert.ok(summary.whatStaysPrivate.some((l) => /which private account/i.test(l)));
  const emptyNoteSummary = Ui.proofApprovalSummary('Public/BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH', '');
  assert.ok(emptyNoteSummary.whatBecomesPublic.some((l) => l.includes('(none)')));
});

test('networks.mjs carries the official testnet04 deployment (2026-12-17) and faucet URL', () => {
  assert.equal(Networks.PIONEERS_TESTNET04.mintProgram, 'ExAMVE3LNeCgUhiSgLKot338XW8eSmSicb1SZTVUKBXN');
  assert.equal(Networks.PIONEERS_TESTNET04.roomProgram, '4TDED2KZZ3tCWF2786uX7hgtUNTfuHpvN3fuav6p1mG2');
  assert.equal(Networks.PIONEERS_TESTNET04.roomState, '9xCKbQxvfDuDo2GX1pB62m11g9ir3EYZGVBkwLYMvyKg');
  assert.equal(Networks.PIONEERS_TESTNET04.collection, 'BbxXG4eshE44L9CyyRfvGp9Cf8RucgEMoaNBWgDJk4mb');
  assert.equal(Networks.PIONEERS_TESTNET04.faucetUrl, 'https://lez.itsremi.app/faucet/pioneers');

  const resolved = Networks.resolveConfig(Networks.NETWORKS.testnet04, {});
  assert.equal(resolved.pioneersDeployed, true);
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
  assert.equal(res.cap, 1111);
  assert.equal(res.firstLine, 111);
  assert.equal(res.full, false);
  assert.equal(res.entries.length, 2);
  assert.equal(res.entries[0].number, 1);
  assert.equal(res.entries[0].blockId, VECTORS.states.entry_record_ascii.decoded.block_id);
  assert.equal(res.entries[0].message, VECTORS.states.entry_record_ascii.decoded.message);
  assert.equal(res.entries[1].number, 2);
  assert.equal(res.entries[1].blockId, VECTORS.states.entry_record_utf8_140.decoded.block_id);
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
  assert.equal(enterApproved.value.result.number, 5);
  assert.equal(enterApproved.value.result.message, 'Hello!');

  // Re-reading room list immediately after entry lands includes #5 with this wallet's public account.
  const statusAfterEnter = JSON.parse(builtinBridge.callModule(Ui.CORE_MODULE, 'status', []));
  const rpcAfterEnter = Ui.makeModuleRpcTransport((m, pJson, cb) =>
    cb(builtinBridge.callModule(Ui.CORE_MODULE, 'read', [m, pJson])),
  );
  const roomAfterEnter = await new Promise((r) =>
    Ui.loadRoomEntries(rpcAfterEnter, statusAfterEnter.programs.room_program, r),
  );
  assert.equal(roomAfterEnter.ok, true);
  assert.equal(roomAfterEnter.total, 5);
  assert.equal(roomAfterEnter.entries.length, 5);
  assert.equal(roomAfterEnter.entries[4].number, 5);
  assert.equal(roomAfterEnter.entries[4].account, pubAcctA);
  assert.equal(roomAfterEnter.entries[4].message, 'Hello!');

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
  // 0.4.4 (decided 2026-12-17): built-in by default even with Names Wallet installed (Names Wallet 0.24.2
  // can't claim or enter). The SDK path to a Names Wallet is still tested below, chosen by hand.
  assert.equal(Ui.NAMES_WALLET_CAN_CLAIM, false);
  assert.equal(pickB.module, Ui.CORE_MODULE);
  assert.equal(pickB.label, 'Wallet: built into Logos Pioneers');

  sdkB.wallets = probedB;
  assert.equal(sdkB.chooseWallet(Ui.NAMES_MODULE), true);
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

test('B9b-1: StubModule serves committed v2-zstd art fixtures in all 9 stub states; Main.qml hides tx hashes in main view', async () => {
  const modes = ['empty', 'funded', 'claimed', 'entered', 'names_wallet', 'not_deployed', 'prover_missing', 'room_full', 'first_line_done'];
  const defNet = Networks.resolveConfig(Networks.NETWORKS[Networks.DEFAULT_NETWORK], {});

  for (const mode of modes) {
    const bridge = Stub.createStubBridge(mode);
    const st = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'status', []));

    // Exact fixture match for both getTransaction calls.
    const rawManifest = JSON.parse(
      bridge.callModule(Ui.CORE_MODULE, 'read', ['getTransaction', JSON.stringify([FX_ZSTD_MANIFEST.hash])]),
    );
    assert.equal(rawManifest.ok, true);
    assert.deepEqual(rawManifest.result, FX_ZSTD_MANIFEST.result);

    const rawPiece = JSON.parse(
      bridge.callModule(Ui.CORE_MODULE, 'read', ['getTransaction', JSON.stringify([FX_ZSTD_PIECE.hash])]),
    );
    assert.equal(rawPiece.ok, true);
    assert.deepEqual(rawPiece.result, FX_ZSTD_PIECE.result);

    // Full Chunk.loadCollectionArt succeeds via module transport in every stub mode.
    const rpcCall = Ui.makeModuleRpcTransport((m, pJson, cb) =>
      cb(bridge.callModule(Ui.CORE_MODULE, 'read', [m, pJson])),
    );
    const art = await new Promise((resolve) =>
      Chunk.loadCollectionArt(
        {
          rpcUrl: '',
          rpcCall,
          nftProgram: st.programs.nft_program,
          collection: st.programs.collection,
          fallbackCid: st.programs.art_cid || defNet.artCid,
          programs: defNet.chunkPrograms,
        },
        resolve,
      ),
    );
    assert.equal(art.ok, true, `mode=${mode}: ${art.error}`);
    assert.equal(art.sha256, ZSTD_ART_SHA256);
    assert.equal(art.mime, 'image/png');
    assert.ok(art.dataUrl.startsWith('data:image/png;base64,'));
  }

  // Main.qml art fallback: plain words + "Try again" inside art card, raw artError only in TechDetails.
  assert.equal(Ui.ART_ERROR_LINE, "The collection picture couldn't be loaded right now.");
  const mainQml = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  // The Pioneer tab's Technical details (0.8.1: the item view's Details fold comes before it).
  const techIdx = mainQml.indexOf('TechDetails {\n                look: root.look\n                title: "Technical details"');
  assert.ok(techIdx > 0);
  const mainViewBeforeTech = mainQml.slice(0, techIdx);
  const techSection = mainQml.slice(techIdx);
  assert.ok(mainViewBeforeTech.includes('Ui.ART_ERROR_LINE'), 'art card must show plain ART_ERROR_LINE');
  assert.ok(mainViewBeforeTech.includes('text: "Try again"'), 'art card must include Try again link');
  assert.ok(!mainViewBeforeTech.includes('text: root.artError'), 'main view must never display raw artError/tx hash');
  assert.ok(techSection.includes('root.artError'), 'TechDetails may display artError detail');
  assert.ok(techSection.includes('root.artManifestHash'), 'TechDetails may display artManifestHash');
});

test('B9b-2: StubModule room entries match every stub state (entered has #1 = this wallet; others have other accounts)', async () => {
  // Entered state: #1 is this wallet's public account, matching status().room.
  const enteredBridge = Stub.createStubBridge('entered');
  const enteredSt = JSON.parse(enteredBridge.callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(enteredSt.room.entered, true);
  assert.equal(enteredSt.room.entry_number, 1);
  assert.ok(enteredSt.room.total >= 1);

  const enteredRpc = Ui.makeModuleRpcTransport((m, pJson, cb) =>
    cb(enteredBridge.callModule(Ui.CORE_MODULE, 'read', [m, pJson])),
  );
  const enteredRoom = await new Promise((r) => Ui.loadRoomEntries(enteredRpc, enteredSt.programs.room_program, r));
  assert.equal(enteredRoom.ok, true);
  assert.equal(enteredRoom.total, enteredSt.room.total);
  assert.ok(enteredRoom.entries.length >= 1);
  assert.equal(enteredRoom.entries[0].number, 1);
  assert.equal(enteredRoom.entries[0].account, enteredSt.accounts.public);
  assert.ok(enteredRoom.entries[0].message.length > 0);
  assert.ok(enteredRoom.entries[0].date.includes('UTC'));

  const own = Ui.findOwnRoomEntry(enteredRoom.entries, enteredSt.accounts.public, enteredSt.room.entry_number);
  assert.ok(own);
  assert.equal(own.number, 1);
  assert.equal(own.message, enteredRoom.entries[0].message);

  // Other deployed states: entries exist from OTHER accounts (not this wallet's public account).
  for (const mode of ['empty', 'funded', 'claimed', 'names_wallet', 'prover_missing']) {
    const b = Stub.createStubBridge(mode);
    const st = JSON.parse(b.callModule(Ui.CORE_MODULE, 'status', []));
    assert.equal(st.room.entered, false, `mode=${mode}`);
    const rpc = Ui.makeModuleRpcTransport((m, pJson, cb) => cb(b.callModule(Ui.CORE_MODULE, 'read', [m, pJson])));
    const room = await new Promise((r) => Ui.loadRoomEntries(rpc, st.programs.room_program, r));
    assert.equal(room.ok, true, `mode=${mode}`);
    assert.ok(room.entries.length >= 2, `mode=${mode} should have sample entries`);
    assert.ok(
      room.entries.every((e) => e.account !== st.accounts.public),
      `mode=${mode} entries must belong to other accounts`,
    );
  }

  // not_deployed: empty room program -> 0 entries.
  const notDepBridge = Stub.createStubBridge('not_deployed');
  const notDepSt = JSON.parse(notDepBridge.callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(notDepSt.programs.room_program, '');
  const notDepRpc = Ui.makeModuleRpcTransport((m, pJson, cb) =>
    cb(notDepBridge.callModule(Ui.CORE_MODULE, 'read', [m, pJson])),
  );
  const notDepRoom = await new Promise((r) => Ui.loadRoomEntries(notDepRpc, notDepSt.programs.room_program, r));
  assert.equal(notDepRoom.ok, true);
  assert.equal(notDepRoom.entries.length, 0);
});

test('B9b-3: Balance warning hides once NFT held & entered, and checks prove+post once NFT held', () => {
  // Held AND entered -> hidden regardless of remaining balance.
  assert.equal(Ui.balanceSummaryLine('2050000', '4900000', '25000000', { holdsNft: true, entered: true }), '');
  assert.equal(Ui.balanceSummaryLine('0', '0', '25000000', { holdsNft: true, entered: true }), '');

  // Held, NOT entered: claimed stub balances (3.5M pub + 9.5M priv) cover prove (8.6M) + post (1.8M).
  const claimedReady = Ui.balanceSummaryLine('3500000', '9500000', '25000000', { holdsNft: true, entered: false });
  assert.equal(claimedReady, 'Ready to enter the room.');
  assert.ok(!/full run/i.test(claimedReady));

  // Real e2e post-claim balances with pending private refund (3.83M pub + 5.69M priv + 3.96M pending).
  assert.equal(
    Ui.balanceSummaryLine('3836336', '5696707', '25000000', {
      holdsNft: true,
      entered: false,
      pendingPrivateBal: '3962805',
    }),
    'Ready to enter the room.',
  );

  // Held, NOT entered, but balance below entering cost -> warns about entering, NOT full run.
  const lowEnter = Ui.balanceSummaryLine('1000000', '5000000', '25000000', { holdsNft: true, entered: false });
  assert.match(lowEnter, /entering the room needs/i);
  assert.ok(!/full run/i.test(lowEnter));

  // Held, NOT entered, enough private to prove but public below post cost (1.8M).
  const lowPost = Ui.balanceSummaryLine('500000', '9500000', '25000000', { holdsNft: true, entered: false });
  assert.match(lowPost, /posting to the room needs/i);
  assert.ok(!/full run/i.test(lowPost));

  // Neither held nor entered -> compares against full run (25M).
  assert.match(Ui.balanceSummaryLine('15000000', '0', '25000000', { holdsNft: false, entered: false }), /full run needs/i);
  assert.match(Ui.balanceSummaryLine('25000000', '0', '25000000', { holdsNft: false, entered: false }), /Ready for a full run/);
});

test('B9b-4: Claim disabled with no funds ("Get test LEZ first (step above).") and Enter disabled before NFT ("Claim your Pioneer first.")', () => {
  // Claim path affordability: needs >= 10.3M private OR >= 15.8M total (shield + claim).
  assert.equal(Ui.canAffordClaim('0', '0'), false);
  assert.equal(Ui.canAffordClaim('10000000', '0'), false);
  assert.equal(Ui.canAffordClaim('15799999', '0'), false);
  assert.equal(Ui.canAffordClaim('15800000', '0'), true);
  assert.equal(Ui.canAffordClaim('25000000', '0'), true);
  assert.equal(Ui.canAffordClaim('0', '10300000'), true);

  assert.equal(
    Ui.claimPrereqLine({ deployed: true, holdsNft: false, publicBal: '0', privateBal: '0', usingNamesWallet: false, proverReady: true }),
    'Get test LEZ first (step above).',
  );
  assert.equal(
    Ui.claimPrereqLine({ deployed: true, holdsNft: false, publicBal: '25000000', privateBal: '0', usingNamesWallet: false, proverReady: true }),
    '',
  );
  assert.equal(
    Ui.claimPrereqLine({ deployed: true, holdsNft: true, publicBal: '0', privateBal: '0', usingNamesWallet: false, proverReady: true }),
    '',
  );

  // Enter prereq before NFT is held.
  assert.equal(
    Ui.enterPrereqLine({ deployed: true, holdsNft: false, entered: false, publicBal: '0', privateBal: '0', usingNamesWallet: false, proverReady: true }),
    'Claim your Pioneer first.',
  );
  assert.equal(
    Ui.enterPrereqLine({ deployed: true, holdsNft: false, entered: false, publicBal: '25000000', privateBal: '0', usingNamesWallet: false, proverReady: true }),
    'Claim your Pioneer first.',
  );
  assert.equal(
    Ui.enterPrereqLine({ deployed: true, holdsNft: true, entered: false, publicBal: '3500000', privateBal: '9500000', usingNamesWallet: false, proverReady: true }),
    '',
  );
  assert.equal(
    Ui.enterPrereqLine({ deployed: true, holdsNft: true, entered: true, publicBal: '2050000', privateBal: '4900000', usingNamesWallet: false, proverReady: true }),
    '',
  );
});

test('B9b-5 & B9b-6: Posted entry view, faucet claimed state, and built-in init key in faucet field', () => {
  // Posted entry formatting (item 5a + B10 ACCESS GRANTED copy).
  const posted = Ui.formatPostedEntry(
    { number: 1, message: 'First in the Logos Pioneers room.', date: '2026-12-16 19:30 UTC', blockId: 20412 },
    1,
    '',
    '',
    0,
  );
  assert.equal(posted.accessGranted, 'ACCESS GRANTED');
  assert.equal(posted.headline, 'You entered the room. You are Pioneer #1.');
  assert.equal(posted.pioneerName, 'pioneer0001');
  assert.equal(posted.displayActor, 'pioneer0001');
  assert.equal(posted.message, 'First in the Logos Pioneers room.');
  assert.equal(posted.date, '2026-12-16 19:30 UTC');
  assert.equal(posted.blockId, 20412);

  const posted112 = Ui.formatPostedEntry(
    { number: 112, account: 'BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH', message: 'Past 111.', date: '2026-12-16 20:00 UTC', blockId: 21118 },
    112,
    '',
    '',
    0,
    {},
    'BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH',
  );
  // Hand-overs stopped after #14: no pioneer name for #112, its short account instead.
  assert.equal(posted112.headline, 'You entered the room. You are Pioneer #112.');
  assert.equal(posted112.pioneerName, '');
  assert.equal(posted112.displayActor, 'BVi17q…GCJRbH');

  // Faucet claimed line & per-account tracking (item 5b).
  assert.equal(Ui.faucetClaimedLine('25000000'), 'Claimed 25,000,000 test LEZ from the faucet.');
  const initKey = '001111111111111111111111111111111111111111111111111111111111111111';
  const pubAcct = 'BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH';
  const namesAcct = 'eeqJ2zdj2usZ7BZRFFoVnb4c5bwizaomERtu6kftE8G';

  assert.equal(
    Ui.isFaucetClaimedForAccount({
      target: initKey,
      usingNamesWallet: false,
      builtinPublicAccount: pubAcct,
      builtinPublicInitialKey: initKey,
      coreFaucetClaimed: false,
      claimedMap: {},
    }),
    false,
  );
  assert.equal(
    Ui.isFaucetClaimedForAccount({
      target: initKey,
      usingNamesWallet: false,
      builtinPublicAccount: pubAcct,
      builtinPublicInitialKey: initKey,
      coreFaucetClaimed: true,
      claimedMap: {},
    }),
    true,
  );
  assert.equal(
    Ui.isFaucetClaimedForAccount({
      target: namesAcct,
      usingNamesWallet: true,
      builtinPublicAccount: pubAcct,
      builtinPublicInitialKey: initKey,
      coreFaucetClaimed: true,
      claimedMap: {},
    }),
    false,
  );
  assert.equal(
    Ui.isFaucetClaimedForAccount({
      target: namesAcct,
      usingNamesWallet: true,
      builtinPublicAccount: pubAcct,
      builtinPublicInitialKey: initKey,
      coreFaucetClaimed: true,
      claimedMap: { [namesAcct]: true },
    }),
    true,
  );

  // Stub states report faucet_claimed accurately.
  for (const mode of ['empty', 'names_wallet', 'not_deployed', 'prover_missing']) {
    const st = JSON.parse(Stub.createStubBridge(mode).callModule(Ui.CORE_MODULE, 'status', []));
    assert.equal(st.faucet_claimed, false, `mode=${mode}`);
  }
  for (const mode of ['funded', 'claimed', 'entered']) {
    const st = JSON.parse(Stub.createStubBridge(mode).callModule(Ui.CORE_MODULE, 'status', []));
    assert.equal(st.faucet_claimed, true, `mode=${mode}`);
  }

  // Built-in wallet keeps 66-hex init key in faucet field; Names Wallet uses its public account (item 6).
  assert.equal(Ui.defaultFaucetAccount(false, pubAcct, initKey, pubAcct), initKey);
  assert.equal(Ui.defaultFaucetAccount(true, namesAcct, initKey, pubAcct), namesAcct);
  const emptySt = JSON.parse(Stub.createStubBridge('empty').callModule(Ui.CORE_MODULE, 'status', []));
  assert.match(emptySt.accounts.public_initial_key, /^[0-9a-f]{66}$/);

  // Main.qml structure check: Enter form hidden when roomEntered, Claim test LEZ hidden when faucetClaimedNow.
  const mainQml = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(mainQml.includes('visible: !root.roomEntered'));
  assert.ok(mainQml.includes('root.postedEntryView.headline'));
  assert.ok(mainQml.includes('visible: !root.faucetClaimedNow'));
  assert.ok(mainQml.includes('Ui.faucetClaimedLine(root.faucetClaimedAmount)'));
  assert.ok(!mainQml.includes('QtQuick.Effects'), 'QtQuick.Effects is not available on Qt 6.11 Basecamp');
  assert.ok(mainQml.includes('Ui.FIRST_LINE_DIVIDER'), 'Main.qml must draw the first 111 divider');
  assert.ok(mainQml.includes('Ui.formatRoomLogLine'), 'Main.qml must format entries as terminal log lines');
});

test('B10: Room log formatting, non-blocking LNS reverse cache, room_full and first_line_done stub states', async () => {
  // 1. Exact terminal log format (#1..14 use pioneerNNNN, the names handed over; later entries use reverse LNS or short address).
  const aliceAcct = '4dpBX5AUouGXvRheG2bDmuMNDMiVsLwXh1tenYbVS4BH';
  const rawAcct = 'GNpvHUysteEUvNMPqLt3LNhyfpdyDmHF7oYtdx6uAy8t';
  const cache = { [aliceAcct]: 'alice' };

  assert.equal(
    Ui.formatRoomLogLine({ number: 1, account: aliceAcct, blockId: 20412, message: 'Hello!' }, cache),
    '#0001  pioneer0001  block 20412  "Hello!"',
  );
  assert.equal(
    Ui.formatRoomLogLine({ number: 42, account: rawAcct, blockId: 20419, message: '' }, cache),
    '#0042  GNpvHU…6uAy8t  block 20419',
  );
  assert.equal(
    Ui.formatRoomLogLine({ number: 111, account: rawAcct, blockId: 21111, message: 'Last first-line' }, cache),
    '#0111  GNpvHU…6uAy8t  block 21111  "Last first-line"',
  );
  assert.equal(
    Ui.formatRoomLogLine({ number: 112, account: aliceAcct, blockId: 21118, message: 'Has LNS' }, cache),
    '#0112  alice  block 21118  "Has LNS"',
  );
  assert.equal(
    Ui.formatRoomLogLine({ number: 112, account: rawAcct, blockId: 21118, message: '' }, cache),
    '#0112  GNpvHU…6uAy8t  block 21118',
  );

  // 2. Non-blocking LNS reverse lookup with session caching (dedupes & caches per account).
  const lookupCalls = [];
  const nameCache = {};
  const inFlight = {};
  const bridgeNames = Stub.createStubBridge('names_wallet');
  const sdkNames = SDK.create({
    wallets: Ui.CANDIDATE_WALLETS,
    call: (mod, method, args, cb) => {
      bridgeNames.callModuleAsync(mod, method, args, cb);
      return true;
    },
    later: (fn) => fn(),
  });
  const probed = await new Promise((r) => sdkNames.listWallets(r));
  sdkNames.wallets = probed;
  sdkNames.chooseWallet(Ui.NAMES_MODULE);

  const sampleEntries = [
    { number: 1, account: aliceAcct, blockId: 20412, message: 'Hi' },
    { number: 2, account: aliceAcct, blockId: 20413, message: '' },
    { number: 3, account: rawAcct, blockId: 20414, message: '' },
  ];
  const queued1 = Ui.resolveEntryNames(
    sampleEntries,
    nameCache,
    inFlight,
    (acct, done) => {
      lookupCalls.push(acct);
      sdkNames.reverse(acct, (r) => done(r.ok ? (r.display || r.name || '') : ''));
    },
    () => {},
  );
  assert.equal(queued1, 2, 'deduplicates identical accounts');
  assert.equal(nameCache[aliceAcct], 'alice');
  assert.equal(nameCache[rawAcct], '');
  // Second pass hits session cache: zero extra lookups!
  const queued2 = Ui.resolveEntryNames(sampleEntries, nameCache, inFlight, () => assert.fail('should be cached'), () => {});
  assert.equal(queued2, 0);
  assert.equal(lookupCalls.length, 2);

  // 3. Built-in wallet SDK reverse works through the exact same SDK path.
  const bridgeCore = Stub.createStubBridge('claimed');
  const sdkCore = SDK.create({
    wallets: Ui.CANDIDATE_WALLETS,
    call: (mod, method, args, cb) => {
      bridgeCore.callModuleAsync(mod, method, args, cb);
      return true;
    },
    later: (fn) => fn(),
  });
  const probedCore = await new Promise((r) => sdkCore.listWallets(r));
  sdkCore.wallets = probedCore;
  sdkCore.chooseWallet(Ui.CORE_MODULE);
  const revCore = await new Promise((r) => sdkCore.reverse(aliceAcct, r));
  assert.equal(revCore.ok, true);
  assert.equal(revCore.display, 'alice');

  // 4. `room_full` stub state: total=1111, cap=1111, full=true, refuses entry with "room: full",
  //    and includes entries with/without notes and with/without LNS names.
  const fullBridge = Stub.createStubBridge('room_full');
  const fullSt = JSON.parse(fullBridge.callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(fullSt.room.total, 1111);
  assert.equal(fullSt.room.cap, 1111);
  assert.equal(fullSt.room.first_line, 111);
  assert.equal(fullSt.room.full, true);
  assert.equal(fullSt.room.entered, false);
  const fullRpc = Ui.makeModuleRpcTransport((m, pJson, cb) =>
    cb(fullBridge.callModule(Ui.CORE_MODULE, 'read', [m, pJson])),
  );
  const fullRoom = await new Promise((r) => Ui.loadRoomEntries(fullRpc, fullSt.programs.room_program, r));
  assert.equal(fullRoom.ok, true);
  assert.equal(fullRoom.total, 1111);
  assert.equal(fullRoom.full, true);
  assert.ok(fullRoom.entries.some((e) => e.number === 111), 'includes #111 for divider');
  assert.ok(fullRoom.entries.some((e) => e.number === 1111), 'includes #1111 cap entry');
  assert.ok(fullRoom.entries.some((e) => e.message === ''), 'includes empty-note entry');
  assert.ok(fullRoom.entries.some((e) => e.message !== ''), 'includes non-empty-note entry');

  // Refusal on room_full propose_call -> approve_request returns "room: full".
  const fullAct = Ui.buildRoomEnterCall({ roomProgram: fullSt.programs.room_program }, '43'.repeat(32), '');
  const fullReq = SDK.reply(fullBridge.callModule(Ui.CORE_MODULE, 'propose_call', [fullAct.programId, fullAct.accountsJson, fullAct.instructionHex, fullAct.summary]));
  const fullApproved = SDK.reply(fullBridge.callModule(Ui.CORE_MODULE, 'approve_request', [fullReq.value.request, '']));
  assert.equal(fullApproved.value.state, 'failed');
  assert.equal(fullApproved.value.error, 'room: full');

  // 5. `first_line_done` stub state: #1-#111 taken, you are #112!
  const flBridge = Stub.createStubBridge('first_line_done');
  const flSt = JSON.parse(flBridge.callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(flSt.room.total, 112);
  assert.equal(flSt.room.first_line, 111);
  assert.equal(flSt.room.entered, true);
  assert.equal(flSt.room.entry_number, 112);
  const flRpc = Ui.makeModuleRpcTransport((m, pJson, cb) =>
    cb(flBridge.callModule(Ui.CORE_MODULE, 'read', [m, pJson])),
  );
  const flRoom = await new Promise((r) => Ui.loadRoomEntries(flRpc, flSt.programs.room_program, r));
  assert.equal(flRoom.ok, true);
  assert.ok(flRoom.entries.some((e) => e.number === 111));
  const own112 = Ui.findOwnRoomEntry(flRoom.entries, flSt.accounts.public, flSt.room.entry_number);
  assert.ok(own112);
  assert.equal(own112.number, 112);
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
    // Basecamp 0.4.2 ships Qt 6.9.2, whose QML parser refuses a strict-mode reserved word after a dot
    // (`x.public`, `x.private`: "Expected token `identifier'", found in the headless kit 2026-12-17). Use x["public"].
    assert.ok(!/\.(?:public|private|protected|package|interface|implements|static|let|yield)\b/.test(code),
      `${file}: a reserved word after a dot breaks Qt 6.9 (Basecamp 0.4.2); use x["name"]`);
    // Forbid ES class field declarations (`class Foo { bar = 1 }`).
    assert.ok(!/\bclass\s+[A-Za-z_$]/.test(code), `${file}: ES class syntax / class fields are avoided for Qt 6.11 V4`);
  }
});

function listQmlFilesRecursive(dirUrl, prefix = '') {
  const out = [];
  for (const ent of readdirSync(dirUrl, { withFileTypes: true })) {
    const rel = prefix ? `${prefix}/${ent.name}` : ent.name;
    if (ent.isDirectory()) {
      out.push(...listQmlFilesRecursive(new URL(`${ent.name}/`, dirUrl), rel));
    } else if (ent.name.endsWith('.qml')) {
      out.push({ rel, url: new URL(ent.name, dirUrl) });
    }
  }
  return out;
}

function stripQmlCommentsPreserveStrings(src) {
  return src
    .replace(/\/\*[\s\S]*?\*\//g, ' ')
    .replace(/(^|[^:])\/\/.*$/gm, '$1 ');
}

// The one Image whose source is a binding (0.8.2): AnimFrames.qml's atlas, set only from a URL
// Basecamp's SandboxImages gave (image://sandbox-media/…; picture_anim.mjs sandboxSource).
const SANDBOX_IMAGE_SOURCES = { 'AnimFrames.qml': 'animBox.atlasSource' };

function checkQmlImageSandbox(fileLabel, src, fileUrl) {
  const stripped = stripQmlCommentsPreserveStrings(src);
  const allowed = SANDBOX_IMAGE_SOURCES[fileLabel.replace(/^qml\//, '')] || null;
  if (/["']\s*data\s*:/i.test(stripped) || /\bartDataUrl\b/.test(stripped)) {
    throw new Error(`${fileLabel}: data: image URLs and artDataUrl are forbidden in Basecamp sandboxed ui_qml`);
  }
  const re = /\bImage\s*\{/g;
  let m;
  while ((m = re.exec(stripped)) !== null) {
    let depth = 1;
    let i = m.index + m[0].length;
    while (i < stripped.length && depth > 0) {
      if (stripped[i] === '{') depth++;
      else if (stripped[i] === '}') depth--;
      i++;
    }
    const block = stripped.slice(m.index, i);
    const srcMatch = /\bsource\s*:\s*([^\n;}]+)/.exec(block);
    if (!srcMatch) {
      throw new Error(`${fileLabel}: Image block without a static packaged source`);
    }
    const expr = srcMatch[1].trim();
    if (allowed !== null && expr === allowed) continue;
    const lit = /^["']([^"']+)["']$/.exec(expr);
    if (!lit) {
      throw new Error(`${fileLabel}: Image source must be a static qrc: or packaged relative path, got: ${expr}`);
    }
    const val = lit[1].trim();
    if (/^(?:data|https?|file|ftp):/i.test(val)) {
      throw new Error(`${fileLabel}: Image source scheme forbidden in Basecamp sandbox: ${val}`);
    }
    if (val.startsWith('qrc:')) {
      continue;
    }
    if (val.startsWith('/') || val.includes('://')) {
      throw new Error(`${fileLabel}: Image source must be qrc: or a relative path shipped in the package, got: ${val}`);
    }
    const target = new URL(val, fileUrl);
    const pkgRoot = new URL('../basecamp/', import.meta.url).href;
    if (!target.href.startsWith(pkgRoot) || !existsSync(target)) {
      throw new Error(`${fileLabel}: Image relative source not found in package: ${val}`);
    }
  }
}

test('B12: Basecamp QML sandbox guard refuses data:/http(s): and unpackaged Image sources across all QML', () => {
  const qmlDir = new URL('../basecamp/qml/', import.meta.url);
  const qmlFiles = listQmlFilesRecursive(qmlDir);
  assert.ok(qmlFiles.some((f) => f.rel === 'Main.qml'));
  assert.ok(qmlFiles.some((f) => f.rel === 'ProofRequestSheet.qml'));
  assert.ok(qmlFiles.some((f) => f.rel === 'kit/Look.qml'));

  for (const { rel, url } of qmlFiles) {
    const src = readFileSync(url, 'utf8');
    checkQmlImageSandbox(`qml/${rel}`, src, url);
  }

  // Self-check that the guard catches violations and allows qrc:/packaged relative assets.
  const mainUrl = new URL('Main.qml', qmlDir);
  assert.throws(() => checkQmlImageSandbox('bad1.qml', 'Image { source: "data:image/png;base64,AA==" }', mainUrl));
  assert.throws(() => checkQmlImageSandbox('bad2.qml', 'Image { source: "https://example.com/a.png" }', mainUrl));
  assert.throws(() => checkQmlImageSandbox('bad3.qml', 'Image { source: root.artDataUrl }', mainUrl));
  assert.throws(() => checkQmlImageSandbox('bad4.qml', 'Image { source: "missing.png" }', mainUrl));
  assert.throws(() => checkQmlImageSandbox('bad5.qml', 'property string x: "data:image/png;base64,AA=="', mainUrl));
  checkQmlImageSandbox('ok1.qml', 'Image { source: "qrc:/icons/icon.png" }', mainUrl);
  // The sandbox atlas binding passes only in AnimFrames.qml, and only that one binding.
  checkQmlImageSandbox('qml/AnimFrames.qml', 'Image { source: animBox.atlasSource }', mainUrl);
  assert.throws(() => checkQmlImageSandbox('qml/Main.qml', 'Image { source: animBox.atlasSource }', mainUrl));
  assert.throws(() => checkQmlImageSandbox('qml/AnimFrames.qml', 'Image { source: animBox.other }', mainUrl));
  const anim = readFileSync(new URL('AnimFrames.qml', qmlDir), 'utf8');
  assert.equal((anim.match(/\bImage\s*\{/g) || []).length, 1);
  assert.ok(anim.includes('smooth: false') && anim.includes('mipmap: false'));
  // atlasSource is only ever the box's atlasUrl, and that only what retainPicAtlas gave.
  const main = readFileSync(mainUrl, 'utf8');
  assert.deepEqual(main.match(/atlasSource: .*/g), ['atlasSource: thumbBox.atlasUrl']);
  assert.deepEqual(main.match(/\batlasUrl = [^\n]*/g), ['atlasUrl = ""', 'atlasUrl = url']);
  assert.ok(main.includes('var url = root.retainPicAtlas(want)'));
  checkQmlImageSandbox('ok2.qml', 'Image { source: "../src/icons/icon.png" }', mainUrl);
});

test('B12: StubModule answers art_pixels from committed fixtures and Main.qml paints Canvas from RGBA pixels', () => {
  const modes = [
    'empty', 'funded', 'claimed', 'entered', 'entered_pioneer_name', 'names_wallet', 'not_deployed',
    'prover_missing', 'tools-outdated', 'room_full', 'first_line_done',
    'claim_running_shield', 'claim_running_prove', 'claim_done', 'room_closed_share',
  ];
  for (const mode of modes) {
    const bridge = Stub.createStubBridge(mode);
    const rep = SDK.reply(bridge.callModule(Ui.CORE_MODULE, 'art_pixels', ['240']));
    assert.equal(rep.ok, true, `mode=${mode}: ${rep.error}`);
    const v = rep.value;
    assert.ok(v.width > 0 && v.width <= 240, `mode=${mode} width=${v.width}`);
    assert.ok(v.height > 0 && v.height <= 240, `mode=${mode} height=${v.height}`);
    assert.equal(v.mime, 'image/png');
    assert.equal(v.sha256, ZSTD_ART_SHA256);
    const rgba = Verify.b64decode(v.rgba_b64);
    assert.equal(rgba.length, v.width * v.height * 4);
    assert.ok(rgba.some((b) => b !== 0), `mode=${mode} non-empty pixels`);
  }

  const bridge = Stub.createStubBridge('empty');
  const scaled = SDK.reply(bridge.callModule(Ui.CORE_MODULE, 'art_pixels', ['64']));
  assert.equal(scaled.ok, true);
  assert.equal(scaled.value.width, 64);
  assert.equal(scaled.value.height, 64);
  assert.equal(Verify.b64decode(scaled.value.rgba_b64).length, 64 * 64 * 4);

  const def = SDK.reply(bridge.callModule(Ui.CORE_MODULE, 'art_pixels', ['']));
  assert.equal(def.ok, true);
  assert.ok(def.value.width > 0 && def.value.width <= 480);

  const badZero = SDK.reply(bridge.callModule(Ui.CORE_MODULE, 'art_pixels', ['0']));
  assert.equal(badZero.ok, false);
  const badText = SDK.reply(bridge.callModule(Ui.CORE_MODULE, 'art_pixels', ['abc']));
  assert.equal(badText.ok, false);

  const mainQml = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(mainQml.includes('id: artCanvas'), 'Main.qml must paint art onto Canvas');
  assert.ok(mainQml.includes('"art_pixels"'), 'Main.qml must call art_pixels');
  assert.ok(!mainQml.includes('Art verified from LEZ'), 'decided 2026-12-17: no Art verified line under the picture');
  assert.ok(!mainQml.includes('artDataUrl'), 'Main.qml must not reference artDataUrl');
});

test('one wallet approval runs the action once (no double claim, 2026-12-17)', () => {
  const src = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  const start = src.indexOf('function connectWalletForAction(');
  assert.ok(start > 0);
  const body = src.slice(start, src.indexOf('function approvePendingAccess(', start));
  // Both paths that report the approval go through the same once-guard, never onConnected directly.
  assert.match(body, /onApproved: runOnce/);
  assert.match(body, /if \(fired\) return/);
  const afterConnect = body.slice(body.indexOf('s.connect('));
  assert.ok(!/onConnected\(\)/.test(afterConnect), 'connect callbacks must call runOnce(), not onConnected()');
});

test('replies from an older claim attempt are ignored (2026-12-17)', () => {
  const src = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  const start = src.indexOf('function startClaim()');
  const body = src.slice(start, src.indexOf('function approveClaimSheet()', start));
  assert.match(body, /var attempt = claimAttempt/);
  for (const cb of ['sent', 'update', 'done', 'failed']) {
    const re = new RegExp(cb + ': function\\((req|err)\\) \\{\\s*if \\(attempt !== claimAttempt\\) return');
    assert.match(body, re, `${cb} must ignore an older attempt`);
  }
});

test('B14b: no usernames in UI; pioneer0001..pioneer1111 by entry number, Step 3 copy, empty username sent, and entered_pioneer_name stub', async () => {
  // 1. Pure pioneerName(n): 1..111 -> pioneer0001..pioneer0111, "" otherwise.
  assert.equal(Ui.pioneerName(1), 'pioneer0001');
  assert.equal(Ui.pioneerName(9), 'pioneer0009');
  assert.equal(Ui.pioneerName(12), 'pioneer0012');
  assert.equal(Ui.pioneerName(42), 'pioneer0042');
  assert.equal(Ui.pioneerName(111), 'pioneer0111');
  assert.equal(Ui.pioneerName('42'), 'pioneer0042');
  assert.equal(Ui.pioneerName(0), '');
  assert.equal(Ui.pioneerName(-1), '');
  assert.equal(Ui.pioneerName(112), 'pioneer0112');
  assert.equal(Ui.pioneerName(1111), 'pioneer1111');
  assert.equal(Ui.pioneerName(1112), '');
  assert.equal(Ui.pioneerName(1.5), '');
  assert.equal(Ui.pioneerName(NaN), '');
  assert.equal(Ui.pioneerName(null), '');
  assert.equal(Ui.pioneerName(undefined), '');
  assert.equal(Ui.pioneerName(''), '');
  assert.equal(Ui.pioneerName('abc'), '');

  // 2. Step 3 before-entering & after-entering lines.
  const baseBefore = 'Entrants #1 to #14 hold the permanent LNS name for their number (pioneer0001 to pioneer0014). '
    + 'Name hand-overs for later entrants are paused, so for now the name may not reach your wallet.';
  assert.equal(Ui.pioneerBeforeEnterText(false, true, 11), baseBefore);
  assert.equal(Ui.pioneerBeforeEnterText(true, false, 11), baseBefore);
  assert.equal(Ui.pioneerBeforeEnterText(true, true, 0), baseBefore + ' You would be #1.');
  assert.equal(Ui.pioneerBeforeEnterText(true, true, 11), baseBefore + ' You would be #12.');
  assert.equal(Ui.pioneerBeforeEnterText(true, true, 110), baseBefore + ' You would be #111.');
  assert.equal(Ui.pioneerBeforeEnterText(true, true, 111), baseBefore + ' You would be #112.');
  assert.equal(Ui.pioneerBeforeEnterText(true, true, 1111), baseBefore);

  // No name promise after entering (hand-overs paused; #1 to #14 already hold theirs).
  assert.equal(Ui.pioneerAfterEnterLine(12), 'You entered the room. You are Pioneer #12.');
  assert.equal(Ui.pioneerAfterEnterLine(1), 'You entered the room. You are Pioneer #1.');
  assert.equal(Ui.pioneerAfterEnterLine(111), 'You entered the room. You are Pioneer #111.');
  assert.equal(Ui.pioneerAfterEnterLine(112), 'You entered the room. You are Pioneer #112.');
  assert.equal(Ui.pioneerAfterEnterLine(0), 'You entered the room.');
  for (const n of [1, 12, 14, 15, 112, 1111]) assert.ok(!/pioneer\d|comes to your wallet/.test(Ui.pioneerAfterEnterLine(n)), String(n));

  // 3. Room log & actor display: pioneerNNNN only for #1..14, the names handed over; later entries
  // show the account's own LNS name or the short address.
  const acct = '4dpBX5AUouGXvRheG2bDmuMNDMiVsLwXh1tenYbVS4BH';
  const cache = { [acct]: 'alice' };
  assert.equal(Ui.PIONEER_NAMES_HANDED, 14);
  assert.equal(Ui.pioneerNameHeld(1), 'pioneer0001');
  assert.equal(Ui.pioneerNameHeld(14), 'pioneer0014');
  assert.equal(Ui.pioneerNameHeld(15), '');
  assert.equal(Ui.pioneerNameHeld(0), '');
  assert.equal(Ui.formatEntryActor(acct, cache, 14), 'pioneer0014');
  assert.equal(Ui.formatEntryActor(acct, cache, 42), 'alice');
  assert.equal(Ui.formatEntryActor(acct, cache, 112), 'alice');
  assert.equal(Ui.formatEntryActor(acct, {}, 1111), '4dpBX5…bVS4BH');
  // No entry number (not a room entry): reverse LNS name, else the short address.
  assert.equal(Ui.formatEntryActor(acct, cache, 0), 'alice');
  assert.equal(Ui.formatEntryActor(acct, {}, 0), '4dpBX5…bVS4BH');

  const line42 = Ui.formatRoomLogLine({ number: 42, account: acct, blockId: 20412, message: 'hi', username: 'ignored' }, cache);
  assert.equal(line42, '#0042  alice  block 20412  "hi"');
  const line112Lns = Ui.formatRoomLogLine({ number: 112, account: acct, blockId: 21118, message: 'hi' }, cache);
  assert.equal(line112Lns, '#0112  alice  block 21118  "hi"');
  const line112Short = Ui.formatRoomLogLine({ number: 112, account: acct, blockId: 21118, message: '' }, {});
  assert.equal(line112Short, '#0112  4dpBX5…bVS4BH  block 21118');

  // 4. Enter sends empty username (""); no username field in proof request or summary.
  const cfg = { nftProgram: 'DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w', pioneersCollection: 'B2e1gwSF9xviUUVPihGrt6ELmATiFnSMWp86RTbDijMH', roomProgram: 'GpZ7aUR7bMARyUQgE5C3P4Jo8H1SQSMWN6BezRhphWrb', submissionId: 'aa'.repeat(32) };
  const proofReq = Ui.buildMembershipProofRequest(cfg, acct, 'hi');
  assert.equal(proofReq.onchain.username, undefined);
  const summary = Ui.proofApprovalSummary(acct, 'hi');
  assert.ok(!summary.whatBecomesPublic.some((l) => /Username:/i.test(l)));

  const slotHex = '43'.repeat(32);
  const enterCall = Ui.buildRoomEnterCall(cfg, slotHex, 'hi');
  assert.equal(enterCall.instructionHex, Verify.hex(Codec.encodeRoomAct(slotHex, 'hi', '')));

  // 5. Main.qml has no username field, no username_check calls, no "with usernames", and wires pioneerNameHeld into Share.
  const mainSrc = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(!mainSrc.includes('usernameField'), 'Step 3 must have no username input');
  assert.ok(!mainSrc.includes('username_check'), 'Main.qml must make no username_check calls');
  assert.ok(!/with usernames/i.test(mainSrc), 'Main.qml must not say "with usernames"');
  assert.ok(!mainSrc.includes('usernameBlocked'), 'Main.qml must have no pre-proof username block');
  assert.ok(mainSrc.includes('Ui.pioneerNameHeld(postedEntryView.number)'), 'Share text must use pioneerNameHeld(n)');
  assert.ok(mainSrc.includes('Ui.pioneerBeforeEnterText('), 'Step 3 must show before-entering pioneerNNN line');

  // 6. Stub state `entered_pioneer_name` (#12 -> pioneer0012) and `claim_done` (11 entries -> #12 next).
  const entBridge = Stub.createStubBridge('entered_pioneer_name');
  const entSt = JSON.parse(entBridge.callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(entSt.version, '0.7.0');
  assert.equal(entSt.room.entered, true);
  assert.equal(entSt.room.entry_number, 12);
  assert.equal(entSt.room.total, 12);
  const entRpc = Ui.makeModuleRpcTransport((m, pJson, cb) =>
    cb(entBridge.callModule(Ui.CORE_MODULE, 'read', [m, pJson])),
  );
  const entRoom = await new Promise((r) => Ui.loadRoomEntries(entRpc, entSt.programs.room_program, r));
  assert.equal(entRoom.ok, true);
  const own12 = Ui.findOwnRoomEntry(entRoom.entries, entSt.accounts.public, entSt.room.entry_number);
  assert.ok(own12);
  assert.equal(own12.number, 12);
  assert.match(Ui.formatRoomLogLine(own12, {}), /^#0012  pioneer0012  block /);
  const share12 = Ui.shareText({ holdsNft: true, entered: true, number: own12.number, username: Ui.pioneerName(own12.number) });
  assert.match(share12, /^I'm a Logos Pioneer: I entered/);
  assert.ok(!/#12|pioneer0012/.test(share12));

  const cdSt = JSON.parse(Stub.createStubBridge('claim_done').callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(cdSt.room.total, 11);
  assert.equal(Ui.pioneerBeforeEnterText(true, cdSt.room.initialized, cdSt.room.total), baseBefore + ' You would be #12.');
});

test('0.5.0: the room is open (room v3 4TDED2…, 2026-12-17); the off switch stays for later', () => {
  const src = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.match(src, /readonly property bool roomOpen: true/);
  const start = src.indexOf('function startEnterRoom()');
  const head = src.slice(start, start + 400);
  assert.match(head, /if \(!roomOpen\) \{\s*enterLine = roomSoonLine\s*return/);
  assert.match(src, /enabledNow: root\.roomOpen && root\.deployed && root\.holdsNft/);
  assert.match(src, /readonly property string roomSoonLine: "The room opens soon\./);
});

test('share on X: post text by state, fits one X post, names no account, number or name', () => {
  const claimed = Ui.shareText({ holdsNft: true, entered: false, number: 0, lnsName: 'alice' });
  assert.match(claimed, /I claimed my Logos Pioneer/);
  assert.ok(claimed.endsWith('https://nameswallet.app/pioneers/'));
  assert.ok(!/alice|#\d/.test(claimed), 'a claim-only post names nobody and has no number');

  const entered = Ui.shareText({ holdsNft: true, entered: true, number: 42, username: Ui.pioneerName(42), lnsName: 'alice' });
  assert.equal(entered, "I'm a Logos Pioneer: I entered the Logos Pioneers room on the Logos testnet. Posting order is bragging order.\n\nhttps://nameswallet.app/pioneers/");
  // Decided 2026-12-17: no number and no name, or the X account is tied to the wallet's room account.
  const past111Lns = Ui.shareText({ holdsNft: true, entered: true, number: 112, username: Ui.pioneerName(112), lnsName: 'alice' });
  const bad = Ui.shareText({ holdsNft: true, entered: true, number: 1, username: Ui.pioneerName(1), lnsName: 'Not A Name!' });
  for (const t of [entered, past111Lns, bad]) {
    assert.equal(t, entered, 'the same post for every entrant');
    assert.ok(!/#\d|pioneer\d|alice/.test(t), 'no entry number and no name in the post');
  }
  assert.match(Ui.shareText({ entered: true, number: 0, holdsNft: true }), /I claimed/, 'no number yet: claim text');

  for (const t of [claimed, entered, past111Lns, bad, Ui.shareText({})]) {
    assert.ok(Ui.xPostLength(t) <= 280, `fits one X post: ${Ui.xPostLength(t)}`);
    assert.ok(!/official/i.test(t));
  }
  assert.equal(Ui.xPostLength('a https://nameswallet.app/pioneers/'), 2 + 23);
});

test('share on X card: shown once you hold a Pioneer, copy only, own Copied label', () => {
  const src = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  const start = src.indexOf('// ── Step 4: Share on X');
  assert.ok(start > 0);
  const card = src.slice(start, src.indexOf('// ── Your wallet', start));
  assert.match(card, /visible: step4Card\.isOpen/);
  assert.match(card, /readonly property bool isOpen: \(root\.holdsNft \|\| root\.roomEntered\)/);
  assert.match(card, /onPressed: root\.copyPost\("share"\)/);
  assert.match(src, /function copyPost\(which\) \{\s+copyToClipboard\(shareText, which\)/);
  assert.match(src, /onPressed: root\.copyPost\("card-share"\)/, 'the item card copy completes step 4 too');
  assert.ok(!/openUrlExternally|Qt\.openUrl/.test(card), 'the sandbox opens no links');
  assert.match(src, /label: \(root\.copyFeedback !== "" && root\.copyFeedbackFor === "account"\) \? root\.copyFeedback : "Copy"/);
});

test('0.4.4: no "Use Names Wallet" switch while Names Wallet cannot claim or enter', () => {
  const src = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  const i = src.indexOf('label: "Use Names Wallet"');
  assert.ok(i > 0);
  assert.match(src.slice(i - 200, i), /visible: !root\.usingNamesWallet && root\.namesWalletAvailable && Ui\.NAMES_WALLET_CAN_CLAIM/);
});

test('B14: pioneerSteps transitions from empty -> funded -> claimed -> entered (and skips closed room to Share)', () => {
  // 1. Empty wallet -> Step 1 open, Steps 2-4 later.
  const s1 = Ui.pioneerSteps({
    faucetClaimed: false,
    publicBalance: '0',
    privateBalance: '0',
    holdsNft: false,
    roomOpen: true,
    roomEntered: false,
  });
  assert.equal(s1.current, 'faucet');
  assert.deepEqual(s1.steps.map((x) => x.state), ['now', 'later', 'later', 'later']);
  assert.equal(s1.steps[1].line, 'after you get test LEZ');
  assert.equal(s1.steps[2].line, 'after you claim');
  assert.equal(s1.steps[3].line, 'after you claim');

  // 2. Funded via faucet -> Step 1 done ("25,000,000 test LEZ received"), Step 2 open.
  const s2 = Ui.pioneerSteps({
    faucetClaimed: true,
    faucetClaimedAmount: '25000000',
    publicBalance: '25000000',
    privateBalance: '0',
    holdsNft: false,
    roomOpen: true,
    roomEntered: false,
  });
  assert.equal(s2.current, 'claim');
  assert.deepEqual(s2.steps.map((x) => x.state), ['done', 'now', 'later', 'later']);
  assert.equal(s2.steps[0].line, '25,000,000 test LEZ received');

  // 3. Already funded without faucet -> jumps straight to Step 2.
  const s2b = Ui.pioneerSteps({
    faucetClaimed: false,
    publicBalance: '25000000',
    privateBalance: '0',
    holdsNft: false,
    roomOpen: false,
    roomEntered: false,
  });
  assert.equal(s2b.current, 'claim');
  assert.equal(s2b.steps[0].state, 'done');
  assert.equal(s2b.steps[0].line, '25,000,000 test LEZ ready');
  assert.equal(s2b.steps[2].line, 'The room opens soon.');

  // 4. Holds Pioneer, roomOpen = true -> Step 3 open, Step 2 collapsed with exact done line.
  const s3 = Ui.pioneerSteps({
    faucetClaimed: true,
    publicBalance: '3500000',
    privateBalance: '9500000',
    holdsNft: true,
    roomOpen: true,
    roomEntered: false,
  });
  assert.equal(s3.current, 'enter');
  assert.deepEqual(s3.steps.map((x) => x.state), ['done', 'done', 'now', 'later']);
  assert.equal(s3.steps[1].line, 'You hold a Logos Pioneer, in your private account.');
  assert.equal(s3.steps[3].line, 'after you enter the room');

  // 5. Holds Pioneer, roomOpen = false -> Step 3 not required, Step 4 opens right after claim.
  const s3Closed = Ui.pioneerSteps({
    faucetClaimed: true,
    publicBalance: '3500000',
    privateBalance: '9500000',
    holdsNft: true,
    roomOpen: false,
    roomEntered: false,
  });
  assert.equal(s3Closed.current, 'done');
  assert.deepEqual(s3Closed.steps.map((x) => x.state), ['done', 'done', 'later', 'optional']);
  assert.equal(s3Closed.steps[2].line, 'The room opens soon.');

  // 6. Entered #1..111 -> Step 4 open, Step 3 done line shows pioneerNNN LNS line.
  const s4 = Ui.pioneerSteps({
    faucetClaimed: true,
    publicBalance: '2050000',
    privateBalance: '4900000',
    holdsNft: true,
    roomOpen: false,
    roomEntered: true,
    entryNumber: 12,
    entryActor: 'pioneer0012',
    entryMessage: 'Hello!',
  });
  assert.equal(s4.current, 'done');
  assert.deepEqual(s4.steps.map((x) => x.state), ['done', 'done', 'done', 'optional']);
  assert.equal(s4.steps[2].line, 'You entered the room. You are Pioneer #12.');

  // 7. Entered after #14 (no name handed over) -> Step 3 done line shows entry number + actor + note.
  const s4Past = Ui.pioneerSteps({
    faucetClaimed: true,
    publicBalance: '2050000',
    privateBalance: '4900000',
    holdsNft: true,
    roomOpen: false,
    roomEntered: true,
    entryNumber: 112,
    entryActor: 'BVi17q…GCJRbH',
    entryMessage: 'Hello!',
  });
  assert.equal(s4Past.current, 'done');
  assert.equal(s4Past.steps[2].line, 'Pioneer #112 · BVi17q…GCJRbH · "Hello!"');
});

test('B14: claimParts and enterParts map every phase, elapsed time, skip-shield, and failure cleanly', () => {
  // Claim idle (needs shield vs does not need shield).
  const cIdle = Ui.claimParts(null);
  assert.equal(cIdle.length, 3);
  assert.deepEqual(cIdle.map((p) => p.state), ['waiting', 'waiting', 'waiting']);
  assert.match(cIdle[0].title, /about 4 minutes/);
  assert.match(cIdle[1].title, /about 7 minutes, ~7\.5 GB memory/);
  assert.match(cIdle[2].title, /about 1 minute/);

  const cNoShield = Ui.claimParts({ state: '', needShield: false });
  assert.equal(cNoShield[0].state, 'done');
  assert.equal(cNoShield[0].line, 'done · not needed');
  assert.equal(cNoShield[1].state, 'waiting');

  // Claim running: shield -> prove -> confirm / waiting-for-block -> done.
  const cShield = Ui.claimParts({ state: 'running', phase: 'shield', elapsedSeconds: 95 });
  assert.deepEqual(cShield.map((p) => p.state), ['running', 'waiting', 'waiting']);
  assert.equal(cShield[0].elapsed, '1:35');
  assert.match(cShield[0].line, /1:35/);

  const cProve = Ui.claimParts({ state: 'running', phase: 'prove', elapsedSeconds: 252 });
  assert.deepEqual(cProve.map((p) => p.state), ['done', 'running', 'waiting']);
  assert.equal(cProve[0].line, 'done');
  assert.equal(cProve[1].elapsed, '4:12');

  const cProveNoShield = Ui.claimParts({ state: 'running', phase: 'prove', needShield: false, elapsedSeconds: 30 });
  assert.equal(cProveNoShield[0].state, 'done');
  assert.equal(cProveNoShield[0].line, 'done · not needed');
  assert.equal(cProveNoShield[1].state, 'running');

  const cConfirm = Ui.claimParts({ state: 'sent', phase: 'waiting-for-block', elapsedSeconds: 18 });
  assert.deepEqual(cConfirm.map((p) => p.state), ['done', 'done', 'running']);
  assert.equal(cConfirm[2].elapsed, '0:18');

  const cDone = Ui.claimParts({ state: 'done', phase: 'done' });
  assert.deepEqual(cDone.map((p) => p.state), ['done', 'done', 'done']);

  // Claim failure attaches plain words to the failed part.
  const cFailProve = Ui.claimParts({ state: 'failed', phase: 'prove', error: 'insufficient print balance' });
  assert.deepEqual(cFailProve.map((p) => p.state), ['done', 'failed', 'waiting']);
  assert.equal(cFailProve[1].line, Ui.SOLD_OUT_LINE);

  // Enter parts: idle -> proving -> ready/post -> waiting-for-block -> done -> failed.
  const eIdle = Ui.enterParts(null);
  assert.deepEqual(eIdle.map((p) => p.state), ['waiting', 'waiting', 'waiting']);

  const eProve = Ui.enterParts({ proofReq: { state: 'running', status: { state: 'proving', elapsed_seconds: 125 } }, callReq: null });
  assert.deepEqual(eProve.map((p) => p.state), ['running', 'waiting', 'waiting']);
  assert.equal(eProve[0].elapsed, '2:05');

  const ePost = Ui.enterParts({ proofReq: null, callReq: { state: 'running', phase: 'submit' }, elapsedSeconds: 4 });
  assert.deepEqual(ePost.map((p) => p.state), ['done', 'running', 'waiting']);
  assert.equal(ePost[1].elapsed, '0:04');

  const eConfirm = Ui.enterParts({ proofReq: null, callReq: { state: 'sent', phase: 'confirm' }, elapsedSeconds: 19 });
  assert.deepEqual(eConfirm.map((p) => p.state), ['done', 'done', 'running']);
  assert.equal(eConfirm[2].elapsed, '0:19');

  const eDone = Ui.enterParts({ proofReq: null, callReq: { state: 'done' } });
  assert.deepEqual(eDone.map((p) => p.state), ['done', 'done', 'done']);

  const eFailFull = Ui.enterParts({ proofReq: null, callReq: { state: 'failed', error: 'room: full' } });
  assert.deepEqual(eFailFull.map((p) => p.state), ['done', 'failed', 'waiting']);
  assert.equal(eFailFull[1].line, Ui.ROOM_FULL_LINE);
});

test('B14: Main.qml step layout stability, inline auto-approval for built-in wallet, and new stub states', () => {
  const src = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  const idxHeader = src.indexOf('PageHeader {');
  const idxBar = src.indexOf('id: stepBarCard');
  const idxArt = src.indexOf('id: artCard');
  const idxS1 = src.indexOf('id: step1Card');
  const idxS2 = src.indexOf('id: step2Card');
  const idxS3 = src.indexOf('id: step3Card');
  const idxS4 = src.indexOf('id: step4Card');
  const idxWallet = src.indexOf('id: walletCard');
  const idxRoom = src.indexOf('id: secretRoomCard');
  // The Pioneer tab's Technical details (0.8.1: the item view's Details fold is in the Collections tab).
  const idxTech = src.indexOf('TechDetails {\n                look: root.look\n                title: "Technical details"');

  assert.ok(idxHeader < idxBar && idxBar < idxArt && idxArt < idxS1, 'Step bar under header, art above steps');
  assert.ok(idxS1 < idxS2 && idxS2 < idxS3 && idxS3 < idxS4, 'Steps in exact order 1 -> 2 -> 3 -> 4');
  assert.ok(idxS4 < idxWallet && idxWallet < idxRoom && idxRoom < idxTech, 'Wallet below steps, room & tech at bottom');

  // The item card's height follows its facts (0.5.6); the picture stays 240.
  const artBlock = src.slice(idxArt, idxArt + 600);
  assert.match(artBlock, /implicitHeight: artCol\.implicitHeight \+ 28/);

  // Built-in wallet auto-approves right away (no surprise popup sheets); Names Wallet path preserved.
  assert.match(src, /approvePendingAccess\(\)/);
  assert.match(src, /approveClaimSheet\(\)/);
  assert.match(src, /approveProofAndEnterSheet\(\)/);
  assert.ok(!src.includes('text: "Approve private claim"'), 'no separate claim approval sheet popup');
  assert.ok(!src.includes('text: "Approve membership proof"'), 'no separate proof approval sheet popup');
  assert.ok(!src.includes('text: "Approve wallet access"'), 'no separate access approval sheet popup');
  assert.ok(src.includes('Claim my Pioneer'));
  assert.ok(src.includes('Try again'));
  assert.ok(src.includes('root.claimSummary.keepOpenNote'));

  // 4 new stub states exist and report expected balances/flags.
  const stShield = JSON.parse(Stub.createStubBridge('claim_running_shield').callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(stShield.faucet_claimed, true);
  assert.equal(stShield.holding.holds_nft, false);
  assert.equal(stShield.balances.public, '25000000');

  const stProve = JSON.parse(Stub.createStubBridge('claim_running_prove').callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(stProve.holding.holds_nft, false);
  assert.equal(stProve.balances.private, '16000000');

  const stDone = JSON.parse(Stub.createStubBridge('claim_done').callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(stDone.holding.holds_nft, true);
  assert.equal(stDone.room.entered, false);

  const stClosed = JSON.parse(Stub.createStubBridge('room_closed_share').callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(stClosed.holding.holds_nft, true);
  assert.equal(stClosed.room.entered, false);
});

test('B15: per-platform tool downloads in networks.mjs and prover_missing install flow', () => {
  const resolved = Networks.resolveConfig(Networks.NETWORKS.testnet04, {});
  const mac = resolved.tools['darwin-arm64'];
  const linux = resolved.tools['linux-x86_64'];

  assert.equal(
    mac.helperUrl,
    'https://github.com/jefdiesel/lp0001-nft-gate/releases/download/pioneers-tools-2/pioneers-darwin-arm64',
  );
  assert.equal(
    mac.helperSha256,
    '84925078e8d1edb56aae37359ed2b4af912a50e5d4cac1a9147fc4cb2db095ea',
  );
  assert.equal(
    mac.proverUrl,
    'https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-aarch64-apple-darwin.tgz',
  );
  assert.equal(
    mac.proverSha256,
    '3b50b0393b8e4158e7129add4cfe0cbc536e994b5abc6a3a435e1e6b841c0990',
  );

  assert.equal(
    linux.helperUrl,
    'https://github.com/jefdiesel/lp0001-nft-gate/releases/download/pioneers-tools-2/pioneers-linux-x86_64',
  );
  assert.equal(
    linux.proverUrl,
    'https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-x86_64-unknown-linux-gnu.tgz',
  );
  assert.equal(
    linux.proverSha256,
    '415ca205d4408f5d768b9e4d623f2aac6b869329a6cf965f0c57a88a6dbb5871',
  );

  // prover_missing stub reports install_configured=true and installs cleanly via start("install", "{}").
  const bridge = Stub.createStubBridge('prover_missing');
  const before = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(before.prover.ready, false);
  assert.equal(before.prover.install_configured, true);
  assert.match(before.prover.message, /Install them once/);

  const started = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'start', ['install', '{}']));
  assert.equal(started.ok, true);
  assert.ok(started.job_id);
  const job = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'job', [started.job_id]));
  assert.equal(job.state, 'done');

  const after = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(after.prover.ready, true);

  // Main.qml renders the Install proving tools button when proverInstallConfigured is true.
  const mainSrc = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(mainSrc.includes('label: "Install proving tools"'));
  assert.ok(mainSrc.includes('visible: root.proverInstallConfigured'));
  assert.ok(mainSrc.includes('onPressed: root.startInstallProver()'));
  assert.ok(mainSrc.includes('callModule(Ui.CORE_MODULE, "start", ["install", JSON.stringify(installArgs(false))],'));
});

test("0.5.6: Your Pioneer item card: number once, name once, labelled facts, one next step", () => {
  const steps = { number: 1, title: "Get test LEZ" };
  const none = Ui.pioneerItemView({ holds: false, entered: false, number: 0, nextStep: steps, publicBalance: "0", privateBalance: "0" });
  assert.equal(none.title, "Not claimed yet");
  assert.equal(none.privacy, "");
  assert.equal(none.next, "Next: 1. Get test LEZ, below.");
  assert.deepEqual(none.facts.map(f => f.label), ["Supply", "Claimed into", "The room", "Test LEZ"]);
  assert.equal(Ui.pioneerItemView({ holds: false, soldOut: true, nextStep: steps }).next, "");

  const held = Ui.pioneerItemView({ holds: true, entered: false, number: 0, nextStep: { number: 3, title: "Enter the room" }, publicBalance: "12000000", privateBalance: "500" });
  assert.equal(held.title, "Not numbered yet");
  assert.equal(held.privacy, Ui.ITEM_PRIVATE_LINE);
  assert.equal(held.next, "Next: 3. Enter the room, below.");
  assert.equal(held.facts.find(f => f.label === "Test LEZ").value, "12,000,500 LEZ");
  // Name hand-overs are paused: no "Sent after you enter" before entering, and none for an entrant after #14.
  assert.equal(held.facts.find(f => f.label === "LNS name").value, "Hand-overs paused");
  const later = Ui.pioneerItemView({ holds: true, entered: true, number: 31, firstLine: 111 });
  assert.equal(later.facts.find(f => f.label === "LNS name").value, "Hand-overs paused");
  assert.equal(Ui.pioneerItemView({ holds: true, entered: true, number: 14 }).facts.find(f => f.label === "LNS name").value, "pioneer0014");
  for (const v of [held, later]) assert.ok(!/Sent after|pioneer\d/.test(JSON.stringify(v)), JSON.stringify(v));
  assert.equal(Ui.pioneerItemView({ holds: true, roomFull: true }).next, Ui.ROOM_FULL_LINE);

  const one = Ui.pioneerItemView({ holds: true, entered: true, number: 1, blockId: 20900, date: "17 Dec 2026",
    message: "The future will be enciphered", firstLine: 111, publicBalance: "7000000", privateBalance: "0" });
  assert.equal(one.title, "#0001");
  assert.equal(one.entered, true);
  assert.equal(one.next, "");
  assert.deepEqual(one.facts, [
    { label: "LNS name", value: "pioneer0001" },
    { label: "Place", value: "One of the first 111" },
    { label: "Entered", value: "Block 20,900 · 17 Dec 2026" },
    { label: "Note", value: "\u201CThe future will be enciphered\u201D" },
    { label: "Test LEZ", value: "7,000,000 LEZ" },
  ]);
  // Review: "it says pioneer 4x and 0001 5x". The number shows once (the title), the name once.
  const all = [one.title, one.privacy, one.next].concat(one.facts.map(f => f.label + " " + f.value)).join(" | ");
  assert.equal((all.match(/0001/g) || []).length, 2, all);   // #0001 and pioneer0001
  assert.equal((all.match(/pioneer/gi) || []).length, 1, all);
  // Never the private account's id on the card (a screenshot must not tie it to the room entry).
  assert.ok(!/Private\//.test(all));

  const late = Ui.pioneerItemView({ holds: false, entered: true, number: 1111, firstLine: 111 });
  assert.equal(late.title, "#1111");
  assert.equal(late.facts[0].value, "Hand-overs paused");   // #1111 was never handed its name
  assert.equal(late.facts[1].value, "After the first 111");
  assert.ok(!late.facts.some(f => f.label === "Entered" || f.label === "Note" || f.label === "Test LEZ"));

  const qml = readFileSync(new URL("../basecamp/qml/Main.qml", import.meta.url), "utf8");
  assert.ok(!qml.includes('"PIONEER " + root.itemView'), "no badge under the picture");
  assert.ok(qml.includes("model: root.itemView.facts"));
  assert.ok(qml.includes("onPressed: root.showOwnEntry()"));
  assert.ok(qml.includes('root.copyPost("card-share")'));
});

// ── 0.5.7: the built-in wallet answers at once while it syncs (2026-12-18) ──

test('0.5.7: sync view, address line, sync line, room line and "has it landed"', () => {
  const older = Ui.coreSyncView({ ok: true });
  assert.equal(older.known, true);
  assert.equal(older.fresh, true);
  assert.equal(older.running, false);
  // New install, no proving tools, no wallet: nothing to check, so balances count as known zeros.
  const noTools = Ui.coreSyncView({ wallet_ready: false, prover: { helper_installed: false }, sync: { running: false, known: false, fresh: false } });
  assert.equal(noTools.known, true);
  assert.equal(noTools.fresh, true);
  // With the helper in place, a wallet being made still reads as not known yet.
  const making = Ui.coreSyncView({ wallet_ready: false, prover: { helper_installed: true }, sync: { running: true, known: false, fresh: false } });
  assert.equal(making.known, false);
  const syncing = Ui.coreSyncView({ sync: { running: true, elapsed_seconds: 83.7, known: false, fresh: false } });
  assert.deepEqual(syncing, { known: false, fresh: false, running: true, seconds: 83, busy: false, error: '', finishedMs: 0 });

  // Unknown keeps what the screen has; an old status only adds a yes; a fresh one decides.
  assert.equal(Ui.mergeStatusFlag(true, false, syncing), true);
  assert.equal(Ui.mergeStatusFlag(false, true, syncing), false);
  const stale = { known: true, fresh: false };
  assert.equal(Ui.mergeStatusFlag(true, false, stale), true);
  assert.equal(Ui.mergeStatusFlag(false, true, stale), true);
  const fresh = { known: true, fresh: true };
  assert.equal(Ui.mergeStatusFlag(true, false, fresh), false);
  assert.equal(Ui.mergeStatusFlag(false, true, fresh), true);

  // "Creating wallet…" only when the core answered, has the helper, and no wallet exists.
  assert.equal(Ui.walletAddressLine({ account: 'BVi17q', answered: false }), 'BVi17q');
  assert.equal(Ui.walletAddressLine({ account: '', answered: false }), 'Reading your wallet…');
  assert.equal(Ui.walletAddressLine({ account: '', answered: true, helperInstalled: true }), 'Creating wallet…');
  assert.match(Ui.walletAddressLine({ account: '', answered: true, helperInstalled: false }), /proving tools/);
  assert.match(Ui.walletAddressLine({ account: '', answered: true, helperInstalled: true, error: 'boom' }), /boom/);
  assert.match(Ui.walletAddressLine({ account: '', namesWallet: true, answered: true }), /Connect Names Wallet/);

  assert.equal(Ui.walletSyncLine(syncing), 'Syncing with the testnet… 1:23');
  assert.equal(Ui.walletSyncLine(fresh), '');
  assert.equal(Ui.walletSyncLine(stale), 'Updating after your transaction…');
  assert.match(Ui.walletSyncLine({ known: true, fresh: true, error: 'sequencer down' }), /sequencer down/);
  assert.match(Ui.walletSyncLine({ known: true, fresh: true, busy: true }), /current transaction/);

  // The room says "Standing by" only on the core's word; before its first read it says so.
  assert.equal(Ui.roomEmptyLine({ deployed: true, deployedKnown: false, loaded: false }), '> READING THE ROOM…');
  assert.equal(Ui.roomEmptyLine({ deployed: true, deployedKnown: true, loaded: false }), '> READING THE ROOM…');
  assert.match(Ui.roomEmptyLine({ deployed: false, deployedKnown: true, loaded: false }), /STANDING BY/);
  assert.equal(Ui.roomEmptyLine({ deployed: true, deployedKnown: true, loaded: true }), '> NO ENTRIES YET. BE #0001.');

  const before = Ui.walletSnapshot({ publicBalance: '0', privateBalance: '0' });
  const snap = (o) => Ui.walletSnapshot(o);
  assert.equal(Ui.txLanded('faucet', before, snap({ publicBalance: '0' })), false);
  assert.equal(Ui.txLanded('faucet', before, snap({ publicBalance: '25000000', fresh: false })), false);
  assert.equal(Ui.txLanded('faucet', before, snap({ publicBalance: '25000000' })), true);
  assert.equal(Ui.txLanded('claim', before, snap({ holdsNft: false })), false);
  assert.equal(Ui.txLanded('claim', before, snap({ holdsNft: true, fresh: false })), false);
  assert.equal(Ui.txLanded('claim', before, snap({ holdsNft: true })), true);
  assert.equal(Ui.txLanded('enter', before, snap({ entered: false })), false);
  assert.equal(Ui.txLanded('enter', before, snap({ entered: true })), true);
  assert.equal(Ui.txLanded('shield', before, snap({ privateBalance: '5' })), true);
  assert.ok(Ui.TX_WATCH_LIMIT_MS >= 5 * 60 * 1000);

  // The item card says "…" for test LEZ until the first sync, not "0 LEZ".
  const fact = (v) => v.facts.find((f) => f.label === 'Test LEZ');
  assert.equal(fact(Ui.pioneerItemView({ publicBalance: '0', privateBalance: '0', balancesKnown: false })).value, '…');
  assert.equal(fact(Ui.pioneerItemView({ publicBalance: '0', privateBalance: '0', balancesKnown: true })).value, '0 LEZ');
  const unknown = Ui.pioneerItemView({ publicBalance: '0', privateBalance: '0', balancesKnown: false, nextStep: { number: 1, title: 'Get test LEZ' } });
  assert.equal(unknown.title, 'Checking your wallet…');
  assert.equal(unknown.next, '');
  assert.equal(Ui.pioneerItemView({ holds: true, balancesKnown: false }).title, 'Not numbered yet');
});

test('0.5.7: stub "syncing": the address shows with "Syncing…", room reads still pending', () => {
  const bridge = Stub.createStubBridge('syncing');
  let st = null;
  bridge.callModuleAsync('logos_pioneers_core', 'status', [], (raw) => { st = JSON.parse(raw); });
  assert.equal(st.network.deployed, true);
  assert.ok(st.accounts.public.length > 0);
  const view = Ui.coreSyncView(st);
  assert.equal(view.running, true);
  assert.equal(view.known, false);
  assert.equal(Ui.walletAddressLine({ account: st.accounts.public, answered: true, helperInstalled: true }), st.accounts.public);
  assert.match(Ui.walletSyncLine(view), /^Syncing with the testnet… \d+:\d\d$/);
  let answered = false;
  bridge.callModuleAsync('logos_pioneers_core', 'read', ['getAccountView', '[]'], () => { answered = true; });
  assert.equal(answered, false);
});

test('0.5.7: Main.qml wiring for sync, deployed, room and after-transaction polling', () => {
  const src = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(!src.includes(': "Creating wallet…"'), 'no bare "Creating wallet…" fallback');
  assert.ok(src.includes('Ui.walletAddressLine('));
  assert.ok(src.includes('Ui.walletSyncLine(root.coreSync)'));
  assert.ok(src.includes('visible: root.deployedKnown && !root.deployed'), 'not-deployed notice needs the core');
  assert.ok(src.includes('Ui.roomEmptyLine('));
  assert.ok(!src.includes('faucetPollTimer'));
  assert.ok(src.includes('id: walletPollTimer'));
  for (const kind of ['"faucet"', '"claim"', '"enter"']) assert.ok(src.includes('watchTx(' + kind), kind);
  assert.ok(src.includes('Ui.mergeStatusFlag(holdsNft'));
  assert.ok(src.includes('Ui.mergeStatusFlag(roomEntered'));
  // Copying the address needs only the address (from accounts.json), not a finished sync.
  assert.ok(src.includes('enabledNow: root.activePublicAccount !== ""'));
  assert.ok(src.includes('onPressed: root.copyToClipboard(root.activePublicAccount)'));
  // "Refresh balance" says "Checking…" until a sync after the press is in; "Claim test LEZ" rests until balances are known.
  assert.equal(src.split('onPressed: root.checkBalanceNow()').length - 1, 3);
  assert.equal(src.split('working: root.balanceCheckAskedMs > 0').length - 1, 3);
  assert.ok(src.includes('!root.faucetClaimedNow && root.balancesKnown'));
});

test('0.5.7: Share on X is optional; copying the post completes it, per account, after a restart too', () => {
  const entered = {
    faucetClaimed: true, publicBalance: '2050000', privateBalance: '4900000',
    holdsNft: true, roomOpen: true, roomEntered: true, entryNumber: 1,
  };
  // Before copy: all required steps done, nothing is "now", step 4 is open but optional.
  const before = Ui.pioneerSteps(entered);
  assert.equal(before.current, 'done');
  assert.ok(!before.steps.some((x) => x.state === 'now'), 'no step is "now" once entered');
  assert.deepEqual(before.steps.map((x) => x.state), ['done', 'done', 'done', 'optional']);
  assert.equal(before.steps[3].title, 'Share on X (optional)');
  assert.equal(before.steps[3].line, 'Copy a post for X');
  // After copy: step 4 done.
  const after = Ui.pioneerSteps({ ...entered, postCopied: true });
  assert.equal(after.current, 'done');
  assert.deepEqual(after.steps.map((x) => x.state), ['done', 'done', 'done', 'done']);
  assert.equal(after.steps[3].line, 'Post copied');
  // Still on the required path: step 4 waits ("later"), it is never the step to do now.
  const holding = Ui.pioneerSteps({ ...entered, roomEntered: false, entryNumber: 0 });
  assert.equal(holding.current, 'enter');
  assert.equal(holding.steps[3].state, 'later');

  // The core remembers it per account (stub stands in for the core; the core test covers the file).
  const bridge = Stub.createStubBridge('entered');
  const status = (b) => { let st = null; b.callModuleAsync('logos_pioneers_core', 'status', [], (raw) => { st = JSON.parse(raw); }); return st; };
  const st0 = status(bridge);
  assert.deepEqual(st0.post_copied, []);
  let res = null;
  bridge.callModuleAsync('logos_pioneers_core', 'mark_post_copied', [st0.accounts.public], (raw) => { res = JSON.parse(raw); });
  assert.equal(res.ok, true);
  assert.deepEqual(status(bridge).post_copied, [st0.accounts.public]);
  // After a restart (fresh app, same wallet): the status already lists the account.
  const restarted = status(Stub.createStubBridge('entered_copied'));
  assert.ok(restarted.post_copied.includes(restarted.accounts.public));

  // Main.qml: copying marks it (string param), the status list restores it, Copy keeps working when done.
  const src = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(src.includes('callModule(Ui.CORE_MODULE, "mark_post_copied", [String(acct)]'));
  assert.ok(src.includes('postCopied: postCopiedNow'));
  assert.ok(src.includes('st.post_copied'));
  assert.ok(src.includes('enabledNow: root.shareText !== ""'), 'Copy post stays enabled after it is done');
});

test('JOB-COL3: tools-outdated stub state, Main.qml Update proving tools card, and update flow', () => {
  const bridge = Stub.createStubBridge('tools-outdated');
  const before = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(before.helper_outdated, true);
  assert.equal(before.prover.helper_outdated, true);
  assert.equal(before.prover.helper_installed, true);
  assert.equal(before.prover.ready, false);
  assert.equal(before.prover.install_configured, true);
  assert.equal(before.prover.message, 'The Logos Pioneers helper is out of date. Press Update proving tools.');
  // Your Pioneer status reads still work as before for an upgraded 0.5.8 user.
  assert.equal(before.holding.holds_nft, true);
  assert.equal(before.room.entered, true);
  assert.equal(before.room.entry_number, 1);

  // Helper actions fail immediately with the exact outdated message.
  for (const op of ['claim', 'enter', 'collection_create', 'collection_claim']) {
    const res = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'start', [op, '{}']));
    assert.equal(res.ok, false, `op=${op}`);
    assert.equal(res.helper_outdated, true, `op=${op}`);
    assert.equal(res.error, 'The Logos Pioneers helper is out of date. Press Update proving tools.');
  }
  const prep = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'prepare_picture', ['/tmp/a.png']));
  assert.equal(prep.ok, false);
  assert.equal(prep.helper_outdated, true);
  assert.equal(prep.error, 'The Logos Pioneers helper is out of date. Press Update proving tools.');

  // Running install updates the helper and clears helper_outdated.
  const started = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'start', ['install', '{}']));
  assert.equal(started.ok, true);
  const job = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'job', [started.job_id]));
  assert.equal(job.state, 'done');
  assert.equal(job.words, 'Proving tools updated.');

  const after = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(after.helper_outdated, false);
  assert.equal(after.prover.helper_outdated, false);
  assert.equal(after.prover.ready, true);

  // Main.qml renders the Update proving tools card with "Updating…" feedback in place of the tools card.
  const mainSrc = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(mainSrc.includes('property bool helperOutdated: false'));
  assert.ok(mainSrc.includes('"The proving tools need an update for Collections."'));
  assert.ok(mainSrc.includes('label: "Update proving tools"'));
  assert.ok(mainSrc.includes('busyLabel: "Updating…"'));
  assert.ok(mainSrc.includes('visible: root.proverInstallConfigured && root.helperOutdated'));
});

test('0.7.0: the helper ships inside the package and the install job gets its path and checksum', () => {
  assert.equal(Ui.BUNDLED_HELPER.file, 'pioneers');
  // A dev tree (the build never wrote the checksum) sends no bundled helper.
  assert.equal(Ui.bundledHelperArgs('/x/qml/bundled/pioneers', '@HELPER_SHA256@'), null);
  assert.equal(Ui.bundledHelperArgs('', 'a'.repeat(64)), null);
  assert.equal(Ui.bundledHelperArgs('/x/qml/bundled/pioneers', 'abc'), null);
  assert.deepEqual(Ui.bundledHelperArgs('/x/qml/bundled/pioneers', 'A'.repeat(64)), {
    path: '/x/qml/bundled/pioneers',
    sha256: 'a'.repeat(64),
  });
  const main = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.match(main, /"install", JSON\.stringify\(installArgs\(false\)\)/);
  assert.match(main, /if \(st\.prover\) installBundledHelperQuietly\(\)/);
  assert.match(main, /Qt\.resolvedUrl\("bundled\/" \+ file\)/);
});

test("fees short: the wallet module's words get a number people can read (0.10.8)", () => {
  // The exact text of core/wallet.rs plan_shield.
  const core = "Not enough test LEZ yet: need 4600000 more in your private account (plus 5500000 move fee); short by 8050000. Claim test LEZ from the faucet first."
  assert.equal(Ui.feeShortWords(core), "The fees need 8,050,000 LEZ more than this wallet has.")
  assert.equal(Ui.feeShortWords("Something else 8050000"), "Something else 8050000")
  assert.match(readFileSync(new URL("../basecamp/core/rust-lib/core/src/wallet.rs", import.meta.url), "utf8"),
    /Not enough test LEZ yet: need \{min_shield\} more in your private account \(plus \{shield_fee\} move fee\); short by \{short\}\. Claim/)
})

test("a damaged wallet file is said as that, without its path (0.10.8)", () => {
  const raw = "Failed to load storage from /home/someone/x/wallet/storage.json: EOF while parsing"
  assert.equal(Ui.walletSyncLine({ error: raw }), Ui.WALLET_FILE_LINE)
  assert.equal(Ui.plainAnswer({ ok: false, error: raw }).error, Ui.WALLET_FILE_LINE)
  assert.doesNotMatch(Ui.WALLET_FILE_LINE, /\/|testnet/)
})
