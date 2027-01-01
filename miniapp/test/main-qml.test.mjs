// SPDX-License-Identifier: MIT OR Apache-2.0
// Main.qml's own functions, run in node with a fake module bridge (see main-qml-harness.mjs).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as ColUi from '../basecamp/qml/collections_ui.mjs';
import * as Ui from '../basecamp/qml/pioneers_ui.mjs';
import * as Stub from '../basecamp/qml/StubModule.mjs';
import * as Codec from '../basecamp/qml/pioneers_codec.mjs';
import * as Verify from '../basecamp/qml/verify.mjs';
import { loadMain } from './main-qml-harness.mjs';

const MAIN_QML = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
const PIXEL = { width: 1, height: 1, rgba_b64: 'AAAA/w==' };

test('review #41: a status refresh keeps a faucet address being typed', () => {
  const def = 'https://lez.itsremi.app/faucet/pioneers';
  const h = loadMain({ faucetUrl: def, faucetSettingDraft: 'https://my-own-faucet.example/pio' });
  const refresh = (url, custom) => {
    h.main.refreshCoreStatus(null);
    h.take('status').reply({ ok: true, faucet_url: url, faucet_default_url: def, faucet_custom: custom });
  };
  refresh(def, false);
  assert.equal(h.main.faucetSettingDraft, 'https://my-own-faucet.example/pio');
  // A cleared field stays clear while the user types a new one.
  h.main.faucetSettingDraft = '';
  refresh(def, false);
  assert.equal(h.main.faucetSettingDraft, '');
  // An untouched field follows the address in use.
  h.main.faucetSettingDraft = def;
  refresh('https://saved.example/f', true);
  assert.equal(h.main.faucetSettingDraft, 'https://saved.example/f');
});

test('review #40: a late picture check never touches an address typed since', () => {
  const h = loadMain();
  const m = h.main;
  m.cidTextEdited('jimoneer');
  m.verifyPastedCid();
  assert.equal(m.addCidChecking, true);
  // Enter while it checks asks nothing more.
  m.verifyPastedCid();
  assert.equal(h.waiting('verify_cid'), 1);
  const late = h.take('verify_cid', 'jimoneer');
  m.cidTextEdited('wokenbeasts');
  assert.equal(m.addCidChecking, false, 'the new text can be checked at once');
  late.reply({ ok: true, uri: 'cid://zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9', name: 'jimoneer', ...PIXEL });
  assert.equal(m.addCidInput, 'wokenbeasts');
  assert.equal(m.addCidVerified, false);
  assert.equal(m.addCidFromName, '');
  assert.equal(m.addCidPreview, null);

  // A late refusal of the old name isn't shown under the new one either.
  m.verifyPastedCid();
  const lateError = h.take('verify_cid', 'wokenbeasts');
  m.cidTextEdited('jimoneer');
  lateError.reply({ ok: false, error: 'There is no LNS name wokenbeasts.' });
  assert.equal(m.addCidError, '');

  // The check of what the field still holds counts.
  m.verifyPastedCid();
  h.take('verify_cid', 'jimoneer').reply({ ok: true, uri: 'cid://zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9', name: 'jimoneer', ...PIXEL });
  assert.equal(m.addCidVerified, true);
  assert.equal(m.addCidChecking, false);
  assert.ok(MAIN_QML.includes('onTextChanged: root.cidTextEdited(text)'));
});

test('review #40: a late local picture reply never replaces a newer choice', () => {
  const h = loadMain();
  const m = h.main;
  m.loadLocalPicturePreview('/p/old.png');
  const old = h.take('prepare_picture', '/p/old.png');
  m.loadLocalPicturePreview('/p/new.png');
  h.take('prepare_picture', '/p/new.png').reply({ ok: true, filename: 'new.png', ...PIXEL });
  old.reply({ ok: true, filename: 'old.png', ...PIXEL });
  assert.equal(m.addPictureInfo.filename, 'new.png');
  m.loadLocalPicturePreview('/p/bad.png');
  const bad = h.take('prepare_picture', '/p/bad.png');
  m.loadLocalPicturePreview('/p/new.png');
  bad.reply({ ok: false, error: 'not a picture' });
  assert.equal(m.addPictureError, '');
});

test('review #21: a proof that is ready without its slot ends as a failure in plain words', () => {
  const pending = { request: 'proof-1', status: { state: 'waiting-for-block' } };
  const h = loadMain({ enterBusy: true, activeProofReq: pending });
  const m = h.main;
  m.ensureSdk().current = { module: Ui.CORE_MODULE };
  m.pollMembershipProof();
  h.take('membership_proof_status').reply({ success: true, value: { request: 'proof-1', status: { state: 'ready' } } });
  assert.equal(m.enterBusy, false);
  assert.equal(m.enterIsProblem, true);
  assert.equal(m.enterLine, Ui.PROOF_WITHOUT_SLOT_LINE);
  assert.equal(h.waiting('propose_call'), 0);
  assert.equal(m.enterPartsList[0].state, 'failed');
  assert.equal(m.enterPartsList[0].line, Ui.PROOF_WITHOUT_SLOT_LINE);

  // With its slot, the entry is sent as before.
  const ok = loadMain({ enterBusy: true, activeProofReq: pending });
  ok.main.ensureSdk().current = { module: Ui.CORE_MODULE };
  let sent = '';
  ok.main.submitRoomEnterCall = (slot) => { sent = slot; };
  ok.main.pollMembershipProof();
  ok.take('membership_proof_status').reply({ success: true, value: { request: 'proof-1', status: { state: 'ready', proof: { slot: 'ab'.repeat(32) } } } });
  assert.equal(sent, 'ab'.repeat(32));
  assert.equal(ok.main.enterBusy, true);
});

test('0.7.2: a proof refused as already in the room, or for a full one, reads the page again', () => {
  for (const [code, reads] of [['ALREADY_ENTERED', 1], ['ROOM_FULL', 1], ['ENTRY_ON_ITS_WAY', 0], ['FEE_RESERVE', 0]]) {
    const h = loadMain({ enterBusy: true, activeProofReq: { request: 'proof-1', status: { state: 'checking' } } });
    const m = h.main;
    m.ensureSdk().current = { module: Ui.CORE_MODULE };
    let status = 0, room = 0;
    m.refreshCoreStatus = () => { status++; };
    m.refreshRoomList = () => { room++; };
    m.pollMembershipProof();
    h.take('membership_proof_status').reply({ success: true, value: { request: 'proof-1', state: 'failed', status: { state: 'failed', code, plain_message: 'Plain words.' } } });
    assert.deepEqual([status, room], [reads, reads], code);
    assert.equal(m.enterBusy, false);
    assert.equal(m.enterLine, 'Plain words.');
  }
});

test('0.7.2: an entry sent before the app was closed is followed until it lands', () => {
  const h = loadMain({ holdsNft: true });
  const m = h.main;
  let room = 0;
  m.refreshRoomList = () => { room++; };
  m.applyRoomEntry({ on_its_way: true, error: null });
  assert.equal(m.entryOnItsWay, true);
  assert.equal(Ui.enterPrereqLine({ deployed: true, holdsNft: true, proverReady: true, publicBal: '0', privateBal: '0', entryOnItsWay: true }), Ui.ENTRY_ON_ITS_WAY_LINE);
  m.roomEntered = true;
  m.applyRoomEntry({ on_its_way: false, error: null });
  assert.deepEqual([m.entryOnItsWay, room, m.enterLine], [false, 1, '']);

  const r = loadMain({ holdsNft: true }).main;
  r.applyRoomEntry({ on_its_way: true, error: null });
  r.applyRoomEntry({ on_its_way: false, error: 'It did not go through.' });
  assert.deepEqual([r.entryOnItsWay, r.enterIsProblem, r.enterLine], [false, true, 'It did not go through.']);
  assert.equal(r.activeEnterReq.error, 'It did not go through.');
  r.applyRoomEntry(undefined);
  assert.equal(r.entryOnItsWay, false);

  // It ended while the app was closed: the reason shows on the first read, but not over a new try.
  const c = loadMain({ holdsNft: true }).main;
  c.applyRoomEntry({ on_its_way: false, error: 'It did not go through.' });
  assert.deepEqual([c.enterIsProblem, c.enterLine, c.activeEnterReq.state], [true, 'It did not go through.', 'failed']);
  const n = loadMain({ holdsNft: true }).main;
  n.activeProofReq = { state: 'failed' };
  n.enterLine = 'Newer words';
  n.applyRoomEntry({ on_its_way: false, error: 'It did not go through.' });
  assert.equal(n.enterLine, 'Newer words');
});

// A room of `total` entries read through the stub, failing `fails(number, tries)` reads.
function roomRpc(fails) {
  const bridge = Stub.createStubBridge('entered');
  const status = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'status', []));
  const tries = {};
  const numberOf = {};
  for (let n = 1; n <= 9; n++) numberOf[Verify.b58encode(Codec.roomEntryPda(status.programs.room_program, n))] = n;
  const read = Ui.makeModuleRpcTransport((m, p, cb) => cb(bridge.callModule(Ui.CORE_MODULE, 'read', [m, p])));
  const rpc = (method, params, done) => {
    const n = numberOf[params[0].account_id] || 0;
    if (n > 0) {
      tries[n] = (tries[n] || 0) + 1;
      if (fails(n, tries[n])) { done('timeout', null); return; }
    }
    read(method, params, done);
  };
  return { rpc, tries, program: status.programs.room_program };
}
const readRoom = (room) => {
  let res = null;
  Ui.loadRoomEntries(room.rpc, room.program, (r) => { res = r; });
  return res;
};

test('review #45: room entries that fail to load are retried once, counted and kept on screen', () => {
  const all = readRoom(roomRpc(() => false));
  assert.ok(all.total >= 2);
  assert.deepEqual(all.unread, []);

  // One failure each: the second read brings them back, in order.
  const once = roomRpc((n, t) => t === 1);
  const healed = readRoom(once);
  assert.deepEqual(healed.entries.map((e) => e.number), all.entries.map((e) => e.number));
  assert.deepEqual(healed.unread, []);

  // Always failing: read twice, then reported.
  const bad = roomRpc((n) => n === 2);
  const short = readRoom(bad);
  assert.equal(bad.tries[2], 2);
  assert.equal(short.ok, true);
  assert.deepEqual(short.unread, [2]);
  assert.ok(!short.entries.some((e) => e.number === 2));

  // The room on screen keeps an entry this read missed.
  const kept = Ui.keepUnreadEntries(all.entries, short.entries, short.unread);
  assert.deepEqual(kept.map((e) => e.number), all.entries.map((e) => e.number));
  assert.deepEqual(Ui.keepUnreadEntries([], short.entries, short.unread).map((e) => e.number), short.entries.map((e) => e.number));

  assert.equal(Ui.roomUnreadLine(0), '');
  assert.equal(Ui.roomUnreadLine(1), '1 entry could not be read. Refresh to try again.');
  assert.equal(Ui.roomUnreadLine(14), '14 entries could not be read. Refresh to try again.');
  // Never "be the first" beside a room that has entries.
  assert.ok(!Ui.roomEmptyLine({ deployed: true, deployedKnown: true, loaded: true, total: 14 }).includes('NO ENTRIES'));
  assert.match(Ui.roomEmptyLine({ deployed: true, deployedKnown: true, loaded: true, total: 0 }), /NO ENTRIES YET/);
});

test('review #45: Refresh keeps the room on screen and says how many entries failed', () => {
  const h = loadMain();
  const m = h.main;
  const good = roomRpc(() => false);
  m.roomProgram = good.program;
  m.moduleRpcCall = good.rpc;
  m.refreshRoomList();
  const numbers = m.roomEntries.map((e) => e.number);
  assert.equal(m.roomUnread, 0);
  m.moduleRpcCall = roomRpc(() => true).rpc;
  m.refreshRoomList();
  assert.deepEqual(m.roomEntries.map((e) => e.number), numbers);
  assert.equal(m.roomUnread, numbers.length);
  assert.ok(MAIN_QML.includes('Ui.roomUnreadLine(root.roomUnread)'));
});

test('review #45: a sequencer that stops answering during the load does not hold the room for minutes', () => {
  const total = readRoom(roomRpc(() => false)).total;
  assert.ok(total >= 4, `${total} entries`);
  // Reads `room` with a clock on which every failed read takes 15 s (the read's own limit).
  const timed = (fails) => {
    const room = roomRpc(fails);
    const realNow = Date.now;
    let now = realNow();
    let waited = 0;
    Date.now = () => now;
    try {
      const rpc = (method, params, done) => room.rpc(method, params, (err, acc) => {
        if (err) { now += 15000; waited += 15; }
        done(err, acc);
      });
      return { res: readRoom({ rpc, program: room.program }), waited, tries: room.tries };
    } finally {
      Date.now = realNow;
    }
  };
  const hung = timed((n) => n > 1);
  assert.equal(hung.waited, 45);
  assert.deepEqual(hung.res.entries.map((e) => e.number), [1]);
  assert.deepEqual(hung.res.unread, Array.from({ length: total - 1 }, (_, i) => i + 2));
  // Slow reads with good ones between them: all are tried again.
  const slow = timed((n, t) => n % 2 === 0 && t === 1);
  assert.deepEqual(slow.res.unread, []);
  assert.equal(slow.res.entries.length, total);
});

const OFFER = {
  available: true,
  create_per_picture: '1000000', create_max_paid_pictures: '100',
  create_overhead: '6000000', create_per_byte: '21', create_amount: '15000000',
};

test('review #2: the cost line says this account pays when its balance covers the whole cost', () => {
  const split = ColUi.perCopyCost(OFFER, Array(104).fill(30000));
  const full = split.faucetNeed + split.creatorShare;
  const own = ColUi.perCopyCostLine(split, String(full));
  assert.equal(own.short, false);
  assert.equal(own.line, `Your Pioneers account pays for all of it, about ${ColUi.formatNumber(full)} LEZ: it already holds enough, so the faucet isn't asked.`);
  assert.match(ColUi.perCopyCostLine(split, String(full - 1)).line, /^The faucet pays for 100 pictures/);
  const all = ColUi.perCopyCost(OFFER, [1000, 1000]);
  assert.match(ColUi.perCopyCostLine(all, '500000000').line, /^Your Pioneers account pays for all of it, about 15,000,000 LEZ/);
  assert.match(ColUi.perCopyCostLine(all, '').line, /^Paid by the Logos Pioneers faucet/);

  // One picture: the flat amount, or more for a big file; a picture already on chain stores nothing.
  assert.equal(ColUi.singleCostLine(OFFER, 0, '14999999'), ColUi.COST_FAUCET_LINE);
  assert.match(ColUi.singleCostLine(OFFER, 0, '15000000'), /^Your Pioneers account pays for all of it, about 15,000,000 LEZ/);
  assert.equal(ColUi.singleCostLine(OFFER, 1000000, '15000000'), ColUi.COST_FAUCET_LINE);
  assert.match(ColUi.singleCostLine(OFFER, 1000000, '27000000'), /about 27,000,000 LEZ/);
  assert.equal(ColUi.singleCostLine(null, 0, ''), ColUi.COST_FAUCET_LINE);

  const h = loadMain({ perCopyOffer: OFFER, publicBalance: '500000000' });
  assert.equal(h.main.addCostLine, ColUi.COST_FAUCET_LINE, 'balance not known yet');
  h.main.coreSync = { known: true };
  assert.match(h.main.addCostLine, /^Your Pioneers account pays/);
  h.main.addPictureMode = 'files';
  h.main.addPictures = Array(104).fill({ stored: 30000 });
  assert.match(h.main.addCostLine, /^Your Pioneers account pays/);
});

// Three listed collections and a held copy, as the core replies.
function listed() {
  const bridge = Stub.createStubBridge('collections-list-3');
  const list = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'collections_list', []));
  const state = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'collections_state', []));
  return { list, state };
}
const configs = (m) => m.mergedCollections.map((c) => c.config);

test('review #39/#43: an unreachable network keeps the list on screen and says so', () => {
  const { list, state } = listed();
  const h = loadMain();
  const m = h.main;
  const refresh = (l, s) => {
    let done = 0;
    m.refreshCollections(() => { done += 1; });
    h.take('collections_list').reply(l);
    h.take('collections_state').reply(s);
    assert.equal(done, 1);
    assert.equal(m.collectionsLoading, false);
  };
  refresh({ ...list, unreachable: 0 }, state);
  const all = configs(m);
  assert.equal(all.length, 3);
  assert.equal(m.collectionsNotice, '');

  // Nothing could be read: the list stays, with the core's words.
  refresh({ ok: false, error: 'Could not reach the network. Your list may be out of date.' }, state);
  assert.deepEqual(configs(m), all);
  assert.equal(m.collectionsError, 'Could not reach the network. Your list may be out of date.');

  // Some could not be read: the shown ones stay, in place, with the count.
  refresh({ ...list, collections: [list.collections[2]], unreachable: 2 }, state);
  assert.deepEqual(configs(m), all);
  assert.equal(m.collectionsError, '');
  assert.equal(m.collectionsNotice, '2 collections could not be checked. Press Refresh to try again.');

  // All read: an entry that is really gone goes.
  refresh({ ...list, collections: [list.collections[2]], unreachable: 0 }, state);
  assert.deepEqual(configs(m), [all[2]]);
  assert.equal(m.collectionsNotice, '');

  // A slow core never shows the raw word "timeout".
  refresh('{"error":"timeout"}', state);
  assert.ok(!/timeout/i.test(m.collectionsError));
  assert.match(m.collectionsError, /Press Refresh to try again\.$/);
  assert.ok(MAIN_QML.includes('root.collectionsError === "" && root.collectionsNotice === "" && root.mergedCollections.length === 0'));
});

test('review #39/#43: a held or unchecked copy never shows Claim', () => {
  const { list, state } = listed();
  const h = loadMain();
  const m = h.main;
  const heldConfig = state.copies[0].config;
  const unchecked = { ...state, copies: [{ ...state.copies[0], unchecked: true, verified_on_chain: false }] };
  m.refreshCollections(null);
  h.take('collections_list').reply(list);
  const row = () => m.mergedCollections.find((c) => c.config === heldConfig);
  // Until the copies were read once, nothing says this one isn't held.
  assert.equal(ColUi.showsClaim(row(), m.heldCopiesKnown), false);
  h.take('collections_state').reply('{"error":"timeout"}');
  assert.equal(ColUi.showsClaim(row(), m.heldCopiesKnown), false);
  assert.equal(m.collectionsError, 'Could not check your copies right now. Press Refresh to try again.');

  m.refreshCollections(null);
  h.take('collections_list').reply(list);
  h.take('collections_state').reply(unchecked);
  assert.equal(ColUi.showsClaim(row(), m.heldCopiesKnown), false);
  assert.match(ColUi.heldLine(row()), /^You hold copy #1 \(not checked just now\)$/);
  const other = m.mergedCollections.find((c) => c.heldCopy === null && !c.soldOut);
  assert.equal(ColUi.showsClaim(other, m.heldCopiesKnown), true);
  assert.equal(ColUi.showsClaim({ ...other, soldOut: true }, true), false);
  assert.ok(MAIN_QML.includes('visible: ColUi.showsClaim(modelData, root.heldCopiesKnown)'));
});

test('review #1: the 101+ picture form can check the balance again', () => {
  const h = loadMain({ perCopyOffer: OFFER, addPictureMode: 'files', publicBalance: '0', coreAnswered: true });
  const m = h.main;
  const status = (balance, syncedAt) => ({
    ok: true, faucet_url: '', sync: { known: true, fresh: true, running: false }, synced_at_ms: syncedAt, balances: { public: balance, private: '0' },
  });
  // Not synced yet: no "It holds 0 LEZ".
  m.addPictures = Array(104).fill({ stored: 30000 });
  assert.equal(m.addPerCopyCostInfo.short, false);
  assert.ok(!m.addCostLine.includes('It holds'));

  h.main.refreshCoreStatus(null);
  h.take('status').reply(status('1000', h.clock.now));
  assert.equal(m.addPerCopyCostInfo.short, true);
  assert.equal(m.addBalanceShort, true);

  // Refresh asks for the balance too, and keeps asking until a newer sync answers.
  answerCollections(h);
  assert.ok(m.balanceCheckAskedMs > 0);
  h.take('status').reply(status('1000', h.clock.now - 60000));
  assert.ok(m.balanceCheckAskedMs > 0);
  m.pollWallet();
  h.take('status').reply(status('50000000', h.clock.now + 1000));
  assert.equal(m.balanceCheckAskedMs, 0);
  assert.equal(m.addPerCopyCostInfo.short, false);
  assert.equal(m.addBalanceShort, false);

  // So does a finished picture check.
  m.checkCollectionPictures(['/p/1.png']);
  h.take('prepare_picture').reply({ ok: true, path: '/p/1.png', stored_size: 10, ...PIXEL });
  assert.equal(h.waiting('status'), 1);

  // The stub's status ends a check too (as the core's does).
  const stub = Stub.createStubBridge('add-form-multi');
  h.main.balanceCheckAskedMs = h.clock.now = Date.now();
  h.take('status').reply(stub.callModule(Ui.CORE_MODULE, 'status', []));
  assert.equal(m.balanceCheckAskedMs, 0);

  // And the button beside the cost line.
  const cost = MAIN_QML.slice(MAIN_QML.indexOf('text: root.addCostLine'));
  assert.match(cost.slice(0, 1600), /visible: root\.addBalanceShort[\s\S]*label: "Refresh balance"[\s\S]*onPressed: root\.checkBalanceNow\(\)/);
});

// One whole Refresh, answered.
function answerCollections(h) {
  const { list, state } = listed();
  h.main.refreshCollections(null);
  h.take('collections_list').reply({ ...list, per_copy: OFFER });
  h.take('collections_state').reply(state);
}

test('review #44: a refresh asks for the list and the copies before any status', () => {
  const { list, state } = listed();
  // An earlier balance check is still being polled for.
  const h = loadMain({ balanceCheckAskedMs: 1 });
  const m = h.main;
  m.refreshCollections(null);
  m.pollWallet();
  assert.deepEqual(h.calls.map((c) => c.method), ['collections_list']);
  h.take('collections_list').reply(list);
  m.pollWallet();
  assert.deepEqual(h.calls.map((c) => c.method), ['collections_state']);
  h.take('collections_state').reply(state);
  assert.equal(h.waiting('status'), 1);

  // Polls never pile up behind a slow status.
  h.take('status').reply('{"error":"timeout"}');
  m.pollWallet();
  m.pollWallet();
  assert.equal(h.waiting('status'), 1);
  h.take('status').reply('{"error":"timeout"}');
  m.pollWallet();
  assert.equal(h.waiting('status'), 1);
});

test('review #44: the Claim button stays short while the banner says the rest', () => {
  const label = (line, jobId = '', sent = []) => {
    const expr = /busyLabel: (root\.colClaimLine .*)/.exec(MAIN_QML)[1];
    return new Function('root', 'ColUi', 'modelData', `return ${expr}`)({ colClaimLine: line, colClaimJobId: jobId, colSentClaims: sent }, ColUi, { config: 'Cfg2' });
  };
  assert.equal(label(ColUi.LOST_CLAIM_LINE), 'Checking…');
  assert.equal(label('Sent. Waiting for the chain to show it…'), 'Claiming…');
  assert.equal(label(''), 'Claiming…');
  // 0.8.0: following this collection's claim that was already sent is checking, not claiming.
  const sent = [{ config: 'Cfg2', job_id: 'col-claim-sent' }];
  assert.equal(label('Sent. Waiting for the chain to show it…', 'col-claim-sent', sent), 'Checking…');
  assert.equal(label(ColUi.SENT_CLAIM_CHECK_LINE, 'col-claim-sent', sent), 'Checking…');
  assert.equal(label('Claiming…', 'col-claim-new', sent), 'Claiming…');
  assert.equal(label('Claiming…', '', [{ config: 'Cfg2', job_id: '' }]), 'Claiming…');
  assert.ok(MAIN_QML.includes('text: root.colClaimLine\n'));
});

test('review #39: on a narrow window the held line wraps under the name', () => {
  const row = MAIN_QML.slice(MAIN_QML.indexOf('id: colRow'), MAIN_QML.indexOf('id: bigArtCol'));
  // 0.10.5: one column when words don't fit beside the picture (290 px, a 390 px Basecamp window).
  assert.match(row, /columns: oneColumn \? 1 : \(narrow \? 2 : 3\)/);
  assert.match(row, /Layout\.columnSpan: colRow\.narrow && !colRow\.oneColumn \? 2 : 1/);
  assert.match(row, /Layout\.fillWidth: true\s+wrapMode: Text\.Wrap\s+text: ColUi\.heldLine\(modelData\)/);
});

const TIMEOUT = '{"error":"timeout"}';
// Answers what one refreshCollections asks, with this list and these copies.
function answerRefresh(h, list, state) {
  h.take('collections_list').reply(list);
  h.take('collections_state').reply(state);
}

test('review #44: a claim whose start timed out is found and followed', () => {
  const { list } = listed();
  const item = list.collections[1];
  const h = loadMain({ balanceCheckAskedMs: 0 });
  const m = h.main;
  m.startCollectionClaim(item);
  h.take('start').reply(TIMEOUT);
  assert.equal(m.colClaimBusy, true, 'unknown is not refused');
  assert.equal(m.colClaimError, '');
  assert.ok(!/timeout/i.test(m.colClaimLine));
  // The core still works off the list: status times out too, and is asked again.
  h.take('status').reply(TIMEOUT);
  h.fireTimers();
  // Another collection's job is not this one.
  h.take('status').reply({ ok: true, active_job: { id: 'col-claim-0', op: 'collection_claim', state: 'running', result: { config: 'other' } } });
  assert.equal(m.colClaimJobId, '');
  h.fireTimers();
  h.take('status').reply({ ok: true, active_job: { id: 'col-claim-1', op: 'collection_claim', state: 'running', result: { config: item.config } } });
  assert.equal(m.colClaimJobId, 'col-claim-1');
  assert.equal(m.colClaimBusy, true);
  m.pollCollectionClaimJob();
  h.take('job', 'col-claim-1').reply({ ok: true, state: 'done', words: 'You hold copy #2 of Midnight Relay.', result: { copy_number: 2 } });
  assert.equal(m.colClaimBusy, false);
  assert.equal(m.colClaimLine, 'You hold copy #2 of Midnight Relay.');
});

test('review #44: a claim that already finished, or never started, ends in plain words', () => {
  const { list, state } = listed();
  const item = list.collections[1];
  const run = (copies) => {
    const h = loadMain();
    h.main.startCollectionClaim(item);
    h.take('start').reply(TIMEOUT);
    for (let i = 0; i < 3; i++) {
      h.take('status').reply({ ok: true, active_job: null });
      h.fireTimers();
    }
    assert.equal(h.main.colClaimBusy, true, 'busy until the copies are read');
    answerRefresh(h, list, { ...state, copies });
    assert.equal(h.main.colClaimBusy, false);
    return h.main;
  };
  const done = run([{ ...state.copies[0], config: item.config, copy_number: 2 }]);
  assert.equal(done.colClaimLine, 'You hold copy #2 of Midnight Relay.');
  assert.equal(done.colClaimError, '');
  const none = run([]);
  assert.equal(none.colClaimLine, '');
  assert.equal(none.colClaimError, ColUi.CLAIM_NOT_STARTED_LINE);
  assert.ok(!/timeout/i.test(ColUi.CLAIM_NOT_STARTED_LINE));

  // A real refusal still ends at once.
  const h = loadMain();
  h.main.startCollectionClaim(item);
  h.take('start').reply({ ok: false, error: 'You already hold a copy of this collection.' });
  assert.equal(h.main.colClaimBusy, false);
  assert.equal(h.main.colClaimError, 'You already hold a copy of this collection.');
});

test('review #44: Add and Resume whose start timed out never look like a failure while they run', () => {
  const { list, state } = listed();
  const own = list.collections[0].creator;
  const lost = (shownMeanwhile) => {
    const h = loadMain({
      addName: 'Orbit Postcards', addCopies: '12', addPicturePath: '/p/orbit.png', addPictureInfo: { stored_size: 10 },
      activePublicAccount: own, collectionsRaw: list.collections, addFormOpen: true,
    });
    h.main.submitAddCollection();
    if (shownMeanwhile) h.main.collectionsRaw = [...list.collections, shownMeanwhile];
    h.take('start').reply(TIMEOUT);
    assert.equal(h.main.addBusy, true);
    assert.equal(h.main.addError, '');
    return h;
  };
  const settle = (h, l, s) => {
    for (let i = 0; i < 3; i++) { h.take('status').reply({ ok: true, active_job: null }); h.fireTimers(); }
    answerRefresh(h, l, s);
    assert.equal(h.main.addBusy, false);
    return h.main;
  };
  const found = lost();
  found.take('status').reply({ ok: true, active_job: { id: 'col-create-1', op: 'collection_create', state: 'running', result: null } });
  assert.equal(found.main.addJobId, 'col-create-1');
  assert.equal(found.main.addBusy, true);

  // Finished meanwhile: it is listed now, so the form closes instead of offering a second one.
  const mine = { ...list.collections[0], config: list.collections[1].config.slice(0, -1) + 'x', name: 'Orbit Postcards' };
  // (Also when a refresh showed it before the timeout was up.)
  const done = settle(lost(mine), { ...list, collections: [...list.collections, mine] }, state);
  assert.equal(done.addDoneLine, 'Orbit Postcards is now listed.');
  assert.equal(done.addError, '');
  assert.equal(done.addFormOpen, false);

  // Stopped half way: Resume shows.
  const half = settle(lost(), list, { ...state, pending_create: { name: 'Orbit Postcards', step: 'upload' } });
  assert.equal(half.addError, ColUi.CREATE_UNFINISHED_LINE);
  assert.notEqual(half.pendingCreate, null);

  const none = settle(lost(), list, state);
  assert.equal(none.addError, ColUi.CREATE_NOT_STARTED_LINE);
  assert.equal(none.addFormOpen, true);

  const h = loadMain({ pendingCreate: { name: 'Orbit Postcards', step: 'upload' }, activePublicAccount: own });
  h.main.startResumeCreate();
  h.take('start').reply(TIMEOUT);
  assert.equal(h.main.addBusy, true);
  h.take('status').reply({ ok: true, active_job: { id: 'col-create-2', op: 'collection_create', state: 'running', result: null } });
  assert.equal(h.main.addJobId, 'col-create-2');
});

test('review #44: a core that stays silent does not hold the button for ever', () => {
  const h = loadMain();
  h.main.startCollectionClaim(listed().list.collections[1]);
  h.take('start').reply(TIMEOUT);
  let asked = 0;
  while (h.waiting('collections_list') === 0 && asked < 500) {
    asked += 1;
    h.clock.now += 20000;
    h.take('status', undefined).reply(TIMEOUT);
    h.fireTimers();
  }
  answerRefresh(h, TIMEOUT, TIMEOUT);
  assert.equal(h.main.colClaimBusy, false);
  assert.equal(h.main.colClaimError, ColUi.CLAIM_NOT_STARTED_LINE);
});

test('review #39: a failed account check is tried again by itself, and Refresh waits for a new check', () => {
  const h = loadMain();
  const m = h.main;
  const status = (sync) => ({ ok: true, faucet_url: '', synced_at_ms: sync.synced_at_ms || 0, sync: { known: false, fresh: false, running: false, ...sync } });
  const failed = (at) => status({ error: 'Could not reach the network to check your account.', finished_ms: at });
  assert.equal(m.walletPollMs, 0);
  m.refreshCoreStatus(null);
  h.take('status').reply(failed(h.clock.now));
  assert.match(Ui.walletSyncLine(m.coreSync), /Trying again shortly/);
  assert.equal(m.walletPollMs, 20000, 'it does try again, slowly');
  assert.ok(/interval: Math\.max\(1000, root\.walletPollMs\)[\s\S]{0,60}running: root\.walletPollMs > 0/.test(MAIN_QML));

  // Refresh 5 s later: the core still answers with the old error for a moment.
  const failedAt = h.clock.now;
  h.clock.now += 5000;
  m.checkBalanceNow();
  h.take('status').reply(failed(failedAt));
  assert.ok(m.balanceCheckAskedMs > 0, 'an error from before the press does not answer it');
  assert.equal(m.walletPollMs, 3000);
  h.clock.now += 6000;
  m.pollWallet();
  h.take('status').reply(status({ running: true, finished_ms: failedAt }));
  m.pollWallet();
  h.take('status').reply(failed(h.clock.now));
  assert.equal(m.balanceCheckAskedMs, 0, 'a new failure does');
  assert.equal(m.walletPollMs, 20000);

  // The network is back: the next try clears the line and the polling stops.
  h.clock.now += 20000;
  m.pollWallet();
  h.take('status').reply(status({ known: true, fresh: true, synced_at_ms: h.clock.now, finished_ms: h.clock.now }));
  assert.equal(Ui.walletSyncLine(m.coreSync), '');
  assert.equal(m.walletPollMs, 0);

  // Names Wallet does its own syncing.
  m.coreSync = { ...m.coreSync, error: 'x' };
  m.usingNamesWallet = true;
  assert.equal(m.walletPollMs, 0);
});

test('review #43: switching tabs while collections load does not start a second load', () => {
  const { list, state } = listed();
  const h = loadMain();
  const m = h.main;
  for (const tab of ['collections', 'pioneer', 'collections', 'pioneer', 'collections']) m.switchTab(tab);
  assert.equal(h.waiting('collections_list'), 1);
  answerRefresh(h, list, state);
  assert.equal(h.waiting('collections_list'), 0);
  assert.equal(m.collectionsLoading, false);
  m.switchTab('pioneer');
  m.switchTab('collections');
  assert.equal(h.waiting('collections_list'), 1, 'a later visit reads again');

  // A finished claim or add still gets a read of its own, after the one that runs.
  const done = [];
  m.refreshCollections(() => done.push('a'));
  m.refreshCollections(null);
  m.refreshCollections(() => done.push('b'));
  assert.equal(h.waiting('collections_list'), 1);
  answerRefresh(h, list, state);
  assert.deepEqual(done, []);
  assert.equal(h.waiting('collections_list'), 1);
  answerRefresh(h, list, state);
  assert.deepEqual(done, ['a', 'b']);
  assert.equal(h.waiting('collections_list'), 0);
  assert.equal(m.collectionsLoading, false);
});

test('review #44: a claim ends in its own row, beside the button that was pressed', () => {
  const { list, state } = listed();
  const h = loadMain();
  const m = h.main;
  answerRefreshed(h, list, state);
  const note = (item) => {
    const expr = /property string claimNote: (.*\n.*)\n/.exec(MAIN_QML)[1];
    return new Function('root', 'modelData', `return ${expr}`)(m, item);
  };
  const [first, item] = m.mergedCollections;
  assert.equal(m.colClaimInList, false);
  m.startCollectionClaim(item);
  assert.equal(m.colClaimInList, true);
  assert.equal(note(item), m.colClaimLine);
  assert.notEqual(note(item), '');
  h.take('start').reply({ ok: false, error: 'You already hold a copy of this collection.' });
  assert.equal(note(item), 'You already hold a copy of this collection.');
  assert.equal(note(first), '');
  // Above the list only when the collection isn't in it.
  assert.ok(MAIN_QML.includes('visible: root.colClaimRefused && root.colClaimError !== "" && !root.colClaimInList\n'));
  assert.ok(MAIN_QML.includes('visible: root.colClaimLine !== "" && !root.colClaimInList\n'));
  const row = MAIN_QML.slice(MAIN_QML.indexOf('id: colRow'), MAIN_QML.indexOf('id: bigArtCol'));
  assert.match(row, /visible: colCard\.claimNote !== ""\s+Layout\.fillWidth: true[\s\S]*?text: colCard\.claimNote[\s\S]*?label: root\.colClaimAskConfig === modelData\.config \? "Claim again" : "Claim"/);
  m.collectionsRaw = [];
  assert.equal(m.colClaimInList, false);
});

test('review #44: an add ends beside the button that started it', () => {
  const { list } = listed();
  const form = {
    addName: 'Orbit Postcards', addCopies: '12', addPicturePath: '/p/orbit.png', addPictureInfo: { stored_size: 10 },
    activePublicAccount: list.collections[0].creator, collectionsRaw: list.collections, addFormOpen: true,
  };
  const h = loadMain(form);
  const m = h.main;
  m.submitAddCollection(true);
  assert.equal(m.addShownAtForm, true);
  h.take('start').reply({ ok: false, error: 'The faucet is not answering.' });
  assert.equal(m.addError, 'The faucet is not answering.');
  assert.equal(m.addShownAtForm, true);
  // Hidden with the form, it shows at the top of the card.
  m.addFormOpen = false;
  assert.equal(m.addShownAtForm, false);
  m.addFormOpen = true;

  // The Resume above the form is answered up there.
  m.pendingCreate = { name: 'Orbit Postcards', step: 'upload' };
  m.startResumeCreate();
  assert.equal(m.addShownAtForm, false);
  h.take('start').reply({ ok: false, error: 'No.' });
  m.startResumeCreate(true);
  assert.equal(m.addShownAtForm, true);

  const card = MAIN_QML.slice(MAIN_QML.indexOf('id: addCard'), MAIN_QML.indexOf('// Listed collections'));
  assert.match(card, /visible: root\.addLine !== "" && root\.addShownAtForm[\s\S]*visible: root\.addError !== "" && root\.addShownAtForm[\s\S]*label: "Add collection"\n[\s\S]*submitAddCollection\(true\)/);

  // Done: the form closes, so the card's top, with the result, comes into view.
  const done = (contentY) => {
    const d = loadMain({ ...form, addAtForm: true, activeTab: ColUi.TAB_COLLECTIONS });
    Object.assign(d.main, { look: { edge: 20 }, mainCol: { y: 20 }, flick: { contentY }, addCard: { height: 900, mapToItem: () => ({ y: 400 }) } });
    d.main.finishAddForm('Orbit Postcards is now listed.');
    return d.main.flick.contentY;
  };
  assert.equal(done(800), 400);
  assert.equal(done(100), 100, 'already in view');
  assert.equal(done(2000), 2000, 'reading further down');
});

function answerRefreshed(h, list, state) {
  h.main.refreshCollections(null);
  answerRefresh(h, list, state);
}

test('review #39: on a narrow window the add button stays short and its card title wraps', () => {
  const expr = /busyLabel: (root\.addLine .*)/.exec(MAIN_QML)[1];
  const label = (line) => new Function('root', 'ColUi', `return ${expr}`)({ addLine: line }, ColUi);
  assert.equal(label(ColUi.LOST_CREATE_LINE), 'Checking…');
  assert.equal(label(ColUi.addStatusLine('upload', 'Orbit Postcards', '')), 'Adding…');
  assert.equal(label(''), 'Adding…');
  const title = MAIN_QML.slice(MAIN_QML.indexOf('text: "Add a collection"'));
  assert.match(title.slice(0, title.indexOf('Action {')), /Layout\.fillWidth: true\s+wrapMode: Text\.Wrap/);
});

// ── Finisher NFTs (0.7.2 fixes after the first live claim) ─────────────────

import * as FinUi from '../basecamp/qml/finisher_ui.mjs';

function finMain(props = {}) {
  // The proving tools are ready unless a test says otherwise (only Pioneer and collection steps need them).
  const h = loadMain({ stubMode: '', collectionsLoaded: true, proverReady: true, ...props });
  const answers = [];
  h.main.respondIntent = (id, data) => { answers.push({ id, data }); h.main.finLastAnswer = data; };
  return { h, m: h.main, answers };
}

const FIN_QUOTE = {
  ok: true, already: false, game_id: Stub.stubFinisherParams('finisher-sheet').game_id, title: 'Gauntlet Run',
  account: 'BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH', balance: '25000000', enough: true,
  costs: { storage: '3100000', holding: '2000000', total: '5100000' }, reuse_replay: false, replay_bytes: 4000,
};

function openSheet(f) {
  f.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  f.h.take('finisher', 'quote').reply(FIN_QUOTE);
  assert.ok(f.m.finSheet, 'the sheet shows');
}

function startClaim(f) {
  f.m.approveFinisher();
  f.h.take('start').reply({ ok: true, job_id: 'job-1' });
  assert.equal(f.m.finClaimBusy, true);
}

test('0.7.2: a second request for the claim that runs answers working at once and starts nothing', () => {
  const f = finMain();
  openSheet(f);
  // The same game again while the sheet waits for Claim: nothing started, so ok: false.
  f.m.finisherIntentArrived('req-2', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [] });
  assert.deepEqual([f.answers[0].id, f.answers[0].data.ok, f.answers[0].data.state, f.answers[0].data.message],
    ['req-2', false, 'refused', FinUi.ALREADY_SHOWING_LINE]);
  startClaim(f);
  f.m.finisherIntentArrived('req-3', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  const third = f.answers[1];
  assert.equal(third.id, 'req-3');
  assert.deepEqual([third.data.ok, third.data.state, third.data.message], [true, 'working', FinUi.ALREADY_WORKING_LINE]);
  assert.equal(f.h.waiting('start') + f.h.waiting('finisher'), 0, 'no second quote or claim');
  assert.equal(f.m.finIntent.id, 'req-1', 'the first request keeps its sheet');
  assert.equal(f.m.finIntent.answered, false);
  // Another game while it runs: refused, nothing started.
  const other = { ...Stub.stubFinisherParams('finisher-sheet'), game_id: '00112233445566778899aabbccddeeff' };
  f.m.finisherIntentArrived('req-4', other, 'LNS Browser');
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [] });
  assert.deepEqual([f.answers[2].data.ok, f.answers[2].data.message], [false, FinUi.BUSY_LINE]);
});

test('0.7.2c: while busy, a landed game answers landed and a paid game working; only an unpaid one is told to wait', () => {
  const A = Stub.stubFinisherParams('finisher-sheet').game_id;
  const LANDED = '00112233445566778899aabbccddeeff';
  const PAID = 'aabbccddeeff00112233445566778899';
  const NONE = '0123456789abcdef0123456789abcdef';
  const claims = [
    { game_id: LANDED, title: 'Sky Run', state: 'landed', number: 3, replay_cid: 'zsky',
      answer: { ok: true, state: 'landed', message: 'You hold it.', replay_cid: 'zsky', number: '3' } },
    { game_id: PAID, title: 'Cave Run', state: '', replay_cid: 'zcave', can_retry: true,
      answer: { ok: true, state: 'working', message: FinUi.LEFT_PAID_LINE, replay_cid: 'zcave', number: '' } },
    { game_id: NONE, title: 'Lake Run', state: '', replay_cid: '', can_retry: true, answer: null },
  ];
  const ask = (f, id, game) => f.m.finisherIntentArrived(id, { ...Stub.stubFinisherParams('finisher-sheet'), game_id: game }, 'LNS Browser');
  // A claim runs for game A.
  const f = finMain();
  openSheet(f);
  startClaim(f);
  ask(f, 'req-l', LANDED);
  f.h.take('finisher', 'claims').reply({ ok: true, claims });
  ask(f, 'req-p', PAID);
  f.h.take('finisher', 'claims').reply({ ok: true, claims });
  ask(f, 'req-n', NONE);
  f.h.take('finisher', 'claims').reply({ ok: true, claims });
  const by = (id) => f.answers.find((a) => a.id === id).data;
  assert.deepEqual([by('req-l').ok, by('req-l').state, by('req-l').number], [true, 'landed', '3']);
  assert.deepEqual([by('req-p').ok, by('req-p').state, by('req-p').replay_cid], [true, 'working', 'zcave']);
  assert.deepEqual([by('req-n').ok, by('req-n').state, by('req-n').message], [false, 'refused', FinUi.BUSY_LINE]);
  assert.equal(f.m.finIntent.id, 'req-1', 'the running sheet keeps its request');
  assert.equal(f.h.waiting('start'), 0, 'nothing started');
  // A sheet open (no claim running) for game A: the same holds for the others.
  const g = finMain();
  openSheet(g);
  ask(g, 'req-l2', LANDED);
  g.h.take('finisher', 'claims').reply({ ok: true, claims });
  assert.deepEqual([g.answers[0].id, g.answers[0].data.state], ['req-l2', 'landed']);
  assert.equal(g.m.finIntent.id, 'req-1');
  // An older core's rows (no answer of their own): what they show is enough.
  const o = finMain();
  openSheet(o);
  startClaim(o);
  ask(o, 'req-o', PAID);
  o.h.take('finisher', 'claims').reply({ ok: true, claims: [{ game_id: PAID, state: '', replay_cid: 'zcave' }] });
  assert.deepEqual([o.answers[0].data.ok, o.answers[0].data.state], [true, 'working']);
  // No reply about the claims: the claims last read decide.
  ask(o, 'req-o2', LANDED);
  o.h.take('finisher', 'claims').reply(null);
  assert.deepEqual([o.answers[1].id, o.answers[1].data.ok], ['req-o2', false]);
});

test('0.7.2: at 9 minutes a running claim answers ok: true working, and a sheet never pressed answers cancelled', () => {
  const f = finMain();
  openSheet(f);
  startClaim(f);
  f.h.clock.now += FinUi.ANSWER_BY_MS + 1000;
  f.m.finisherAnswerDeadline();
  assert.deepEqual([f.answers[0].data.ok, f.answers[0].data.state, f.answers[0].data.message], [true, 'working', FinUi.TIMED_OUT_LINE]);
  // The job ends later: the request was answered once, never twice.
  f.m.pollFinisherJob();
  f.h.take('job').reply({ ok: true, state: 'failed', error: 'x', result: { can_retry: true, answer: { ok: true, state: 'working', message: 'x', replay_cid: '', number: '' } } });
  assert.equal(f.answers.length, 1);

  const g = finMain();
  openSheet(g);
  g.h.clock.now += FinUi.ANSWER_BY_MS + 1000;
  g.m.finisherAnswerDeadline();
  assert.deepEqual([g.answers[0].data.ok, g.answers[0].data.state, g.answers[0].data.message], [false, 'cancelled', FinUi.SHEET_WAITED_LINE]);

  // A Try again of another game runs meanwhile: this sheet started nothing, so it is not "working".
  const o = finMain();
  openSheet(o);
  o.m.retryFinisherClaim('00112233445566778899aabbccddeeff');
  o.h.take('start').reply({ ok: true, job_id: 'job-other' });
  o.h.clock.now += FinUi.ANSWER_BY_MS + 1000;
  o.m.finisherAnswerDeadline();
  assert.deepEqual([o.answers[0].data.ok, o.answers[0].data.state], [false, 'cancelled']);
});

test('0.7.2: a claim that stops after paying answers ok: true working, re-reads the sheet, and never refused', () => {
  const f = finMain();
  openSheet(f);
  startClaim(f);
  const words = FinUi.HOLDING_STOPPED_LINE;
  f.m.pollFinisherJob();
  // The core's answer drops "Nothing was paid for it." once anything was paid (0.7.2d).
  const paidWords = "The network didn't answer while opening your NFT holding. Try again. Go on from Logos Pioneers → Collections: nothing is paid twice.";
  f.h.take('job').reply({ ok: true, state: 'failed', error: words, result: { game_id: FIN_QUOTE.game_id, can_retry: true, replay_cid: 'zrun',
    answer: { ok: true, state: 'working', message: paidWords, replay_cid: 'zrun', number: '' } } });
  const a = f.answers[0].data;
  assert.deepEqual([a.ok, a.state, a.replay_cid], [true, 'working', 'zrun']);
  assert.equal(a.message, paidWords);
  assert.ok(!a.message.includes('Nothing was paid'));
  assert.equal(f.m.finLine, words);
  assert.ok(!/helper|status None/.test(f.m.finLine));
  // The sheet stays for Try again, with what it costs now and what the account holds now.
  f.h.take('finisher', 'quote').reply({ ...FIN_QUOTE, balance: '21800000', reuse_replay: true, costs: { storage: '0', holding: '2000000', total: '2000000' } });
  assert.match(f.m.finSheet.accountLine, /holds 21,800,000 LEZ/);
  assert.equal(f.m.finSheet.lines[0].value, 'already stored: nothing to pay');

  // The network is still silent, so the refresh fails: the sheet keeps its costs and Try again.
  const s2 = finMain();
  openSheet(s2);
  startClaim(s2);
  s2.m.pollFinisherJob();
  s2.h.take('job').reply({ ok: true, state: 'failed', error: words, result: { can_retry: true, answer: { ok: true, state: 'working', message: words, replay_cid: 'zrun', number: '' } } });
  s2.h.take('finisher', 'quote').reply({ ok: false, message: 'Logos Pioneers could not check the referee just now.', answer: { ok: false, state: 'refused', message: 'x', replay_cid: '', number: '' } });
  assert.ok(s2.m.finSheet, 'the sheet still shows its costs');
  assert.equal(s2.m.finIntent.problem, '');
  assert.equal(s2.answers.length, 1, 'answered once, working');
  // A reply for a request that has gone since is dropped.
  const s3 = finMain();
  openSheet(s3);
  s3.m.quoteFinisher(0, true);
  const late = s3.h.take('finisher', 'quote');
  s3.m.closeFinisherSheet();
  s3.m.finisherIntentArrived('req-9', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  late.reply({ ok: false, message: 'old' });
  assert.equal(s3.m.finIntent.id, 'req-9');
  assert.equal(s3.m.finIntent.problem, '');

  // An older core with no answer object: a failure after Claim is still working, not refused.
  const g = finMain();
  openSheet(g);
  startClaim(g);
  g.m.pollFinisherJob();
  g.h.take('job').reply({ ok: true, state: 'failed', error: 'Could not store your run record.', result: { can_retry: true } });
  assert.deepEqual([g.answers[0].data.ok, g.answers[0].data.state], [true, 'working']);
});

test('0.7.2: refusals before paying are ok: false refused, Cancel is cancelled, and accepted ones carry their state', () => {
  const f = finMain();
  f.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-root-refused'), 'LNS Browser');
  const words = FinUi.ROOT_FORM_LINE;
  f.h.take('finisher', 'quote').reply({ ok: false, message: words, answer: { ok: false, state: 'refused', message: words, replay_cid: '', number: '' } });
  assert.deepEqual([f.answers[0].data.ok, f.answers[0].data.state, f.answers[0].data.message], [false, 'refused', words]);
  assert.equal(f.m.finIntent.problem, words);

  const g = finMain();
  openSheet(g);
  g.m.cancelFinisher();
  assert.deepEqual([g.answers[0].data.ok, g.answers[0].data.state], [false, 'cancelled']);

  const l = finMain();
  l.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  l.h.take('finisher', 'quote').reply({ ok: true, already: true, state: 'landed', number: 2, replay_cid: '', message: "You already claimed this game's Finisher NFT (#2).",
    answer: { ok: true, state: 'landed', message: "You already claimed this game's Finisher NFT (#2).", replay_cid: '', number: '2' } });
  assert.deepEqual([l.answers[0].data.ok, l.answers[0].data.state, l.answers[0].data.number], [true, 'landed', '2']);
  assert.equal(l.h.waiting('start'), 0, 'nothing to pay');

  const d = finMain();
  openSheet(d);
  startClaim(d);
  d.m.pollFinisherJob();
  d.h.take('job').reply({ ok: true, state: 'done', words: 'Verified.', result: { state: 'verified', number: 2, replay_cid: 'zrun',
    answer: { ok: true, state: 'verified', message: 'Verified.', replay_cid: 'zrun', number: '2' } } });
  assert.deepEqual([d.answers[0].data.ok, d.answers[0].data.state, d.answers[0].data.number], [true, 'verified', '2']);
});

test('0.7.2: the sheet balance is read again after each paid step, and the sheet is scrolled into view', () => {
  let scrolledTo = null;
  const card = { mapToItem: () => ({ y: 900 }) };
  const flick = { contentHeight: 3000, height: 800, set contentY(v) { scrolledTo = v; }, get contentY() { return scrolledTo; } };
  const f = finMain({ finSheetCard: card, flick, mainCol: { y: 20 }, look: { edge: 24 } });
  f.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  assert.equal(scrolledTo, 900 + 20 - 24, 'the sheet is in view');
  f.h.take('finisher', 'quote').reply(FIN_QUOTE);
  startClaim(f);
  f.m.pollFinisherJob();
  f.h.take('job').reply({ ok: true, state: 'running', step: 'storing' });
  assert.equal(f.h.waiting('finisher'), 0, 'no read before anything was paid');
  f.m.pollFinisherJob();
  f.h.take('job').reply({ ok: true, state: 'running', step: 'holding' });
  f.h.take('finisher', 'balance').reply({ ok: true, account: FIN_QUOTE.account, balance: '24828000' });
  assert.match(f.m.finSheet.accountLine, /holds 24,828,000 LEZ/);
  assert.equal(f.m.finSheet.needsMore, false, 'whether it holds enough stays the quote own');
  // A balance for another account is never shown.
  f.m.pollFinisherJob();
  f.h.take('job').reply({ ok: true, state: 'running', step: 'asking' });
  f.h.take('finisher', 'balance').reply({ ok: true, account: 'someone-else', balance: '1' });
  assert.match(f.m.finSheet.accountLine, /holds 24,828,000 LEZ/);
  // Without the window's items (node, or before the page is built) nothing breaks.
  const bare = finMain();
  bare.m.showFinisherSheet();
});

test('0.7.2: the sheet model shows a live balance only in the account line', () => {
  const sheet = FinUi.sheetModel(FIN_QUOTE, '24828000');
  assert.match(sheet.accountLine, /holds 24,828,000 LEZ/);
  assert.equal(sheet.needsMore, false);
  assert.match(FinUi.sheetModel(FIN_QUOTE).accountLine, /holds 25,000,000 LEZ/);
  assert.match(FinUi.sheetModel(FIN_QUOTE, '').accountLine, /holds 25,000,000 LEZ/);
  assert.match(FinUi.sheetModel(FIN_QUOTE, 'nonsense').accountLine, /holds 25,000,000 LEZ/);
  assert.match(FinUi.sheetModel({ ...FIN_QUOTE, balance: '' }, '7').accountLine, /holds 7 LEZ/);
});

test('0.7.2: every claim on its way is watched, and one landing does not stop the others', () => {
  const f = finMain();
  const A = 'fe1ceb2d5b6231c208f69ac7aabaf102';
  const B = '00112233445566778899aabbccddeeff';
  f.m.refreshFinisherClaims();
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [
    { game_id: A, title: 'Gauntlet Run', state: 'sent', number: 2 },
    { game_id: B, title: 'Sky Run', state: 'verified', number: 5 },
  ] });
  assert.equal(f.m.finWatchCount, 2);
  assert.ok(f.m.finWatching(A) && f.m.finWatching(B));
  // Asked in turn, one call at a time.
  f.m.watchFinisherCopy();
  const first = f.h.take('finisher', 'status');
  f.m.watchFinisherCopy();
  assert.equal(f.h.waiting('finisher'), 0, 'never two status calls at once');
  first.reply({ ok: true, claim: { game_id: JSON.parse(first.args[1]).game_id, state: 'landed', number: 2 } });
  const landed = JSON.parse(first.args[1]).game_id;
  assert.equal(f.m.finWatching(landed), false);
  const other = landed === A ? B : A;
  assert.equal(f.m.finWatching(other), true, 'the other claim is still watched');
  while (f.h.waiting('finisher') > 0) f.h.take('finisher').reply({ ok: true, claims: [] });
  f.m.watchFinisherCopy();
  const second = f.h.take('finisher', 'status');
  assert.equal(JSON.parse(second.args[1]).game_id, other);
  // The referee no longer has it and it was refused when sent again: watching stops, Try again shows.
  second.reply({ ok: true, claim: { game_id: other, state: '', code: 'BUSY', can_retry: true } });
  assert.equal(f.m.finWatchCount, 0);
  // A claim that finishes later starts its own watch beside any other.
  f.m.watchFinisherGame(A);
  f.m.watchFinisherGame(B);
  assert.equal(f.m.finWatchCount, 2);
  f.h.clock.now += FinUi.POLL_FOR_MS + 1;
  f.m.watchFinisherCopy();
  assert.equal(f.m.finWatchCount, 0, 'given up after POLL_FOR_MS');
  // The list then shows how each claim stands now.
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [] });
});

test('0.7.2c: a claim the referee lost is watched once more, long enough for the core to offer Try again', () => {
  const f = finMain();
  const A = 'fe1ceb2d5b6231c208f69ac7aabaf102';
  f.m.watchFinisherGame(A);
  f.h.clock.now += FinUi.POLL_FOR_MS - 1000;
  f.m.watchFinisherCopy();
  f.h.take('finisher', 'status').reply({ ok: true, claim: { game_id: A, state: 'verified', number: 2, lost: true } });
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [{ game_id: A, state: 'verified', number: 2, lost: true }] });
  assert.equal(f.m.finWatching(A), true);
  f.h.clock.now += 5000;
  f.m.watchFinisherCopy();
  assert.equal(f.m.finWatching(A), true, 'renewed: still watched after its first POLL_FOR_MS');
  f.h.take('finisher', 'status').reply({ ok: true, claim: { game_id: A, state: 'verified', number: 2, lost: true } });
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [] });
  // Renewed once only.
  f.h.clock.now += FinUi.POLL_FOR_MS + 1;
  f.m.watchFinisherCopy();
  assert.equal(f.m.finWatching(A), false);
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [] });
  // The core gave up: Try again shows and the watch stops.
  const g = finMain();
  g.m.watchFinisherGame(A);
  g.m.watchFinisherCopy();
  g.h.take('finisher', 'status').reply({ ok: true, claim: { game_id: A, state: '', can_retry: true,
    message: FinUi.REFEREE_UNREACHABLE_LINE } });
  assert.equal(g.m.finWatching(A), false);
  assert.ok(MAIN_QML.includes('visible: finClaimRow.row.onItsWay && (!root.finWatching(finClaimRow.row.gameId) || finClaimRow.row.unreachable)'));
  const row = FinUi.claimRow({ game_id: A, state: '', can_retry: true, message: FinUi.REFEREE_UNREACHABLE_LINE });
  assert.deepEqual([row.canRetry, row.line], [true, FinUi.REFEREE_UNREACHABLE_LINE]);
});

test('0.7.2c: a sheet short of LEZ reads the balance again by itself and turns Claim on once it is enough', () => {
  const short = { ...FIN_QUOTE, balance: '1200000', enough: false };
  const f = finMain();
  f.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  f.h.take('finisher', 'quote').reply(short);
  assert.equal(f.m.finSheet.needsMore, true);
  assert.equal(f.m.finShortWaiting, true, 'its timer runs while it shows');
  assert.ok(/id: finShortTimer[\s\S]{0,200}running: root\.stubMode === "" && root\.finShortWaiting/.test(MAIN_QML));
  assert.equal(FinUi.SHORT_CHECK_MS >= 10000 && FinUi.SHORT_CHECK_MS <= 15000, true);
  // Still short: the line says what it holds now.
  f.m.checkFinisherShort();
  f.m.checkFinisherShort();
  f.h.take('finisher', 'balance').reply({ ok: true, account: FIN_QUOTE.account, balance: '3000000' });
  assert.equal(f.h.waiting('finisher'), 0, 'one read at a time, no quote while short');
  assert.match(f.m.finSheet.shortLine, /holds 3,000,000 LEZ; this needs about 5,100,000 LEZ\. Get test LEZ first/);
  assert.equal(f.m.finSheet.needsMore, true);
  // Enough now: the sheet is checked again, and Claim turns on.
  f.m.checkFinisherShort();
  f.h.take('finisher', 'balance').reply({ ok: true, account: FIN_QUOTE.account, balance: '9000000' });
  f.h.take('finisher', 'quote').reply({ ...FIN_QUOTE, balance: '9000000' });
  assert.equal(f.m.finSheet.needsMore, false);
  assert.equal(f.m.finShortWaiting, false, 'its timer stops');
  // Closed: it stops, and a late reply changes nothing.
  const g = finMain();
  g.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  g.h.take('finisher', 'quote').reply(short);
  g.m.checkFinisherShort();
  const late = g.h.take('finisher', 'balance');
  g.m.closeFinisherSheet();
  assert.equal(g.m.finShortWaiting, false);
  late.reply({ ok: true, account: FIN_QUOTE.account, balance: '9000000' });
  assert.equal(g.h.waiting('finisher'), 0);
  g.m.checkFinisherShort();
  assert.equal(g.h.waiting('finisher'), 0);
});

test('0.7.2c: a sheet answered ok: false ends, so a later Claim can never pay unheard', () => {
  const f = finMain();
  openSheet(f);
  startClaim(f);
  const words = "Could not reach the referee's list of games. Check your connection and try again.";
  f.m.pollFinisherJob();
  f.h.take('job').reply({ ok: true, state: 'failed', error: words, result: { game_id: FIN_QUOTE.game_id, can_retry: true,
    answer: { ok: false, state: 'refused', message: words, replay_cid: '', number: '' } } });
  assert.deepEqual([f.answers[0].data.ok, f.answers[0].data.state], [false, 'refused']);
  assert.equal(f.m.finIntent.done, true);
  assert.equal(f.m.finIntent.answeredOk, false);
  while (f.h.waiting('finisher') > 0) f.h.take('finisher').reply({ ok: true, claims: [] });
  assert.equal(f.h.waiting('finisher'), 0, 'no new quote for Try again');
  f.m.approveFinisher();
  assert.equal(f.h.waiting('start'), 0, 'Claim does nothing on it');
  assert.ok(MAIN_QML.includes('text: FinUi.ENDED_LINE'));
  // Try again from its row: the ended sheet goes (it was answered), and the claim runs there.
  f.m.retryFinisherClaim(FIN_QUOTE.game_id);
  assert.equal(f.m.finIntent, null);
  assert.equal(JSON.parse(f.h.take('start').args[1]).resume, 'true');
  assert.equal(f.answers.length, 1, 'answered once');
  // The start itself refused: the same.
  const g = finMain();
  openSheet(g);
  g.m.approveFinisher();
  g.h.take('start').reply({ ok: false, error: 'No.', answer: { ok: false, state: 'refused', message: 'No.', replay_cid: '', number: '' } });
  assert.equal(g.m.finIntent.done, true);
  // The 9 minutes on a sheet never pressed: cancelled, and it says so.
  const d = finMain();
  openSheet(d);
  d.h.clock.now += FinUi.ANSWER_BY_MS + 1;
  d.m.finisherAnswerDeadline();
  assert.deepEqual([d.answers[0].data.state, d.m.finIntent.done, d.m.finIntent.line], ['cancelled', true, FinUi.SHEET_WAITED_LINE]);
  // Answered working (paid in part): the sheet goes on.
  const w = finMain();
  openSheet(w);
  startClaim(w);
  w.m.pollFinisherJob();
  w.h.take('job').reply({ ok: true, state: 'failed', error: 'x', result: { game_id: FIN_QUOTE.game_id, can_retry: true,
    answer: { ok: true, state: 'working', message: 'x', replay_cid: 'z', number: '' } } });
  assert.equal(w.m.finIntent.done, false);
});

test('0.7.2c: a quote the core never answered still says working for a game paid for in part', () => {
  const f = finMain();
  f.m.finClaims = [{ game_id: Stub.stubFinisherParams('finisher-sheet').game_id, state: '', replay_cid: 'zrun',
    answer: { ok: true, state: 'working', message: FinUi.LEFT_PAID_LINE, replay_cid: 'zrun', number: '' } }];
  f.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  f.h.take('finisher', 'quote').reply(null);
  // The saved claims are read again first (0.7.2d); no answer to that either: the ones last read decide.
  assert.equal(f.answers.length, 0, 'not answered before the claims are read');
  assert.equal(f.m.finAnswerWaiting, true, 'no Close meanwhile');
  f.h.take('finisher', 'claims').reply(null);
  assert.deepEqual([f.answers[0].data.ok, f.answers[0].data.state, f.answers[0].data.replay_cid], [true, 'working', 'zrun']);
  // Nothing paid (the claims read say so): refused as before.
  const g = finMain();
  g.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  g.h.take('finisher', 'quote').reply(null);
  g.h.take('finisher', 'claims').reply({ ok: true, claims: [] });
  assert.deepEqual([g.answers[0].data.ok, g.answers[0].data.state], [false, 'refused']);
  // Neither the quote nor the claims answered, none ever read: it may have been paid for, so
  // never refused.
  const u = finMain();
  u.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  u.h.take('finisher', 'quote').reply(null);
  u.h.take('finisher', 'claims').reply(null);
  assert.deepEqual([u.answers[0].data.ok, u.answers[0].data.state, u.answers[0].data.message], [true, 'working', FinUi.UNSURE_LINE]);
  // The core's own "working" for a paid game: the sheet shows it too.
  const w = finMain();
  w.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  w.h.take('finisher', 'quote').reply({ ok: false, message: 'Could not reach the list.', answer: { ok: true, state: 'working', message: FinUi.LEFT_PAID_LINE, replay_cid: 'zrun', number: '' } });
  assert.deepEqual([w.answers[0].data.state, w.m.finIntent.line, w.m.finIntent.problem], ['working', FinUi.LEFT_PAID_LINE, 'Could not reach the list.']);
  // A refusal the core gave itself is answered as it is, at once.
  const r = finMain();
  r.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  r.h.take('finisher', 'quote').reply({ ok: false, message: 'No.', answer: { ok: false, state: 'refused', message: 'No.', replay_cid: '', number: '' } });
  assert.deepEqual([r.answers[0].data.ok, r.answers[0].data.state, r.h.waiting('finisher')], [false, 'refused', 0]);
  assert.equal(r.m.finIntent.line, '', 'a refusal shows its reason only');
});

test('0.7.2c: a run that cannot be read, of a game paid for in part, still answers working', () => {
  const p = Stub.stubFinisherParams('finisher-too-long');
  const f = finMain();
  f.m.finisherIntentArrived('req-1', p, 'LNS Browser');
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [{ game_id: p.game_id, state: '', replay_cid: 'zrun',
    answer: { ok: true, state: 'working', message: FinUi.LEFT_PAID_LINE, replay_cid: 'zrun', number: '' } }] });
  assert.deepEqual([f.answers[0].data.ok, f.answers[0].data.state], [true, 'working']);
  assert.match(f.m.finIntent.problem, /over the 65,536/);
  // Nothing paid: refused with its reason.
  const g = finMain();
  g.m.finisherIntentArrived('req-1', p, 'LNS Browser');
  g.h.take('finisher', 'claims').reply({ ok: true, claims: [] });
  assert.deepEqual([g.answers[0].data.ok, g.answers[0].data.state], [false, 'refused']);
  assert.match(g.answers[0].data.message, /over the 65,536/);
});

test('0.7.2c: a sheet with no price is named by the core, never the asking app', () => {
  const f = finMain();
  f.m.finisherIntentArrived('req-1', { ...Stub.stubFinisherParams('finisher-root-refused'), title: 'Evil Title' }, 'LNS Browser');
  assert.equal(f.m.finIntent.title, '');
  f.h.take('finisher', 'quote').reply({ ok: false, title: 'Gauntlet Run', message: FinUi.ROOT_FORM_LINE,
    answer: { ok: false, state: 'refused', message: FinUi.ROOT_FORM_LINE, replay_cid: '', number: '' } });
  assert.equal(f.m.finIntent.title, 'Gauntlet Run');
  assert.equal(FinUi.sheetTitle(f.m.finIntent.title), 'Claim your Finisher NFT for Gauntlet Run');
});

test('0.7.2: the sheet names the game as the referee does, and the asking app without direction controls', () => {
  assert.equal(FinUi.sheetTitle('Gauntlet‮nur‬ Run'), 'Claim your Finisher NFT for Gauntletnur Run');
  assert.equal(FinUi.askedByLine('‏LNS⁦ Browser⁩'), 'Asked by LNS Browser in Basecamp');
  assert.equal(FinUi.claimRow({ title: '‮evil' }).title, 'evil');
  assert.equal(FinUi.sheetTitle(''), 'Claim your Finisher NFT for this game');
  // Before the quote, the headline never shows the asking app's title: only the core's.
  // Before the run is read the title names no NFT (0.8.1): Finisher or Completion isn't known yet.
  assert.ok(MAIN_QML.includes('text: root.finSheet !== null ? root.finSheet.title : FinUi.checkingTitle(root.finIntent !== null ? root.finIntent.title : "")'));
  assert.equal(FinUi.checkingTitle('Gauntlet‮nur‬ Run'), 'Claim your NFT for Gauntletnur Run');
  assert.equal(FinUi.checkingTitle(''), 'Claim your NFT for this game');
  assert.ok(!/(sheetTitle|checkingTitle)\([^)]*params\.title/.test(MAIN_QML));
  // The sheet's buttons wrap on a narrow window.
  assert.ok(/Wraps on narrow windows \(390 px[^\n]*\n\s*Flow \{\n\s*visible: finSheetCard\.showsCost/.test(MAIN_QML));
});

test('0.7.2: leaving a sheet whose claim was paid for in part answers working, never cancelled', () => {
  const paidQuote = Object.assign({}, FIN_QUOTE, { costs: { storage: '0', holding: '0', total: '0' }, reuse_replay: true,
    left_answer: { ok: true, state: 'working', message: FinUi.LEFT_PAID_LINE, replay_cid: 'zrun', number: '' } });
  const open = () => {
    const f = finMain();
    f.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
    f.h.take('finisher', 'quote').reply(paidQuote);
    return f;
  };
  for (const leave of ['cancelFinisher', 'closeFinisherSheet']) {
    const f = open();
    f.m[leave]();
    assert.equal(f.answers.length, 1, leave);
    assert.equal(f.answers[0].data.ok, true, leave);
    assert.equal(f.answers[0].data.state, 'working', leave);
    assert.equal(f.answers[0].data.replay_cid, 'zrun', leave);
  }
  // Nine minutes with no press.
  const d = open();
  d.h.clock.now += FinUi.ANSWER_BY_MS + 1;
  d.m.finisherAnswerDeadline();
  assert.equal(d.answers[0].data.state, 'working');
  // The same game asked again while it shows: working, and the sheet stays.
  const dup = open();
  dup.m.finisherIntentArrived('req-2', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  assert.equal(dup.answers[0].id, 'req-2');
  assert.equal(dup.answers[0].data.ok, true);
  assert.equal(dup.answers[0].data.state, 'working');
  assert.equal(dup.m.finIntent.id, 'req-1');
  // Nothing paid yet: Cancel stays "cancelled".
  const plain = finMain();
  openSheet(plain);
  plain.m.cancelFinisher();
  assert.equal(plain.answers[0].data.state, 'cancelled');
});

test('0.7.2: a request that arrives while an older quote is out is quoted when that reply comes', () => {
  const f = finMain();
  openSheet(f);
  f.m.quoteFinisher(0, true);
  const late = f.h.take('finisher', 'quote');
  f.m.closeFinisherSheet();
  f.m.finisherIntentArrived('req-9', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  assert.equal(f.h.waiting('finisher'), 0, 'its own quote waited for the one out');
  late.reply({ ok: false, message: 'old', title: 'Old Game' });
  assert.equal(f.m.finIntent.title, '', 'a late reply never names the newer sheet');
  const mine = f.h.take('finisher', 'quote');
  mine.reply(FIN_QUOTE);
  assert.equal(f.m.finIntent.id, 'req-9');
  assert.ok(f.m.finSheet, 'the newer request has its sheet');
});

// ── Second round of Finisher fixes (0.7.2d) ────────────────────────────────

test('0.7.2d: a sheet with no price answers from the saved claims, and has no Close until then', () => {
  const p = Stub.stubFinisherParams('finisher-too-long');
  const f = finMain();
  f.m.finisherIntentArrived('req-1', p, 'LNS Browser');
  assert.equal(f.m.finAnswerWaiting, true);
  // Close at once while the core is busy: nothing is answered yet, and the sheet stays.
  f.m.closeFinisherSheet();
  assert.equal(f.answers.length, 0);
  assert.equal(f.m.finIntent.id, 'req-1');
  assert.ok(MAIN_QML.includes('visible: !root.finClaimBusy && !root.finQuoting && !root.finAnswerWaiting && !finSheetCard.showsCost'));
  assert.ok(MAIN_QML.includes('visible: root.finQuoting || root.finAnswerWaiting'));
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [{ game_id: p.game_id, title: 'Gauntlet Run', state: '', replay_cid: 'zrun',
    answer: { ok: true, state: 'working', message: FinUi.LEFT_PAID_LINE, replay_cid: 'zrun', number: '' } }] });
  assert.deepEqual([f.answers[0].data.ok, f.answers[0].data.state], [true, 'working']);
  assert.equal(f.m.finAnswerWaiting, false);
  assert.equal(f.m.finIntent.title, 'Gauntlet Run', 'named from its saved claim');
  // The sheet says what LNS Browser hears, under the reason the run can't be used.
  assert.deepEqual([f.m.finIntent.line, f.m.finIntent.done], [FinUi.LEFT_PAID_LINE, false]);
  assert.match(f.m.finIntent.problem, /over the 65,536/);
  f.m.closeFinisherSheet();
  assert.equal(f.m.finIntent, null);
  assert.equal(f.answers.length, 1, 'answered once');
  // The core never answers and no claims were ever read: never refused.
  const g = finMain();
  g.m.finisherIntentArrived('req-1', p, 'LNS Browser');
  g.h.take('finisher', 'claims').reply(null);
  assert.deepEqual([g.answers[0].data.ok, g.answers[0].data.state, g.answers[0].data.message], [true, 'working', FinUi.UNSURE_LINE]);
  // At 9 minutes with the claims still out: never "cancelled" for a game that may be paid for.
  const d = finMain();
  d.m.finisherIntentArrived('req-1', p, 'LNS Browser');
  d.h.clock.now += FinUi.ANSWER_BY_MS + 1;
  d.m.finisherAnswerDeadline();
  assert.deepEqual([d.answers[0].data.ok, d.answers[0].data.state], [true, 'working']);
  d.h.take('finisher', 'claims').reply({ ok: true, claims: [] });
  assert.equal(d.answers.length, 1, 'answered once');
  // Landed already: the sheet ends with its own state, named from the referee's list.
  const l = finMain();
  l.m.finisherIntentArrived('req-1', p, 'LNS Browser');
  l.h.take('finisher', 'claims').reply({ ok: true, titles: { [p.game_id]: 'Gauntlet Run' }, claims: [{ game_id: p.game_id, state: 'landed', number: 2,
    answer: { ok: true, state: 'landed', message: 'You hold it.', replay_cid: 'zrun', number: '2' } }] });
  assert.deepEqual([l.answers[0].data.state, l.m.finIntent.done, l.m.finIntent.line], ['landed', true, 'You hold it.']);
  assert.equal(l.m.finIntent.title, 'Gauntlet Run');
  assert.equal(FinUi.knownTitle([], { [p.game_id]: 'Sky‮ Run' }, p.game_id.toUpperCase()), 'Sky Run');
  assert.equal(FinUi.knownTitle(null, null, p.game_id), '');
});

test('0.7.2d: an ended sheet keeps its own line while another game is tried again', () => {
  const f = finMain();
  openSheet(f);
  startClaim(f);
  const words = "Could not reach the referee's list of games. Check your connection and try again.";
  f.m.pollFinisherJob();
  f.h.take('job').reply({ ok: true, state: 'failed', error: words, result: { game_id: FIN_QUOTE.game_id, can_retry: true,
    answer: { ok: false, state: 'refused', message: words, replay_cid: '', number: '' } } });
  assert.deepEqual([f.m.finIntent.done, f.m.finIntent.line, f.m.finIntent.lineTone], [true, words, 'bad']);
  while (f.h.waiting('finisher') > 0) f.h.take('finisher').reply({ ok: true, claims: [] });
  // Game B tried again from its row: the ended sheet for A stays with A's line.
  const B = '00112233445566778899aabbccddeeff';
  f.m.retryFinisherClaim(B);
  assert.ok(f.m.finIntent, "another game's ended sheet stays");
  f.h.take('start').reply({ ok: true, job_id: 'job-b' });
  assert.equal(f.m.finIntent.line, words);
  f.m.pollFinisherJob();
  const verified = 'Verified. Your Finisher NFT is on its way.';
  f.h.take('job').reply({ ok: true, state: 'done', words: verified, result: { state: 'verified', number: 0 } });
  assert.deepEqual([f.m.finIntent.line, f.m.finIntent.lineTone], [words, 'bad'], "never B's line");
  assert.equal(f.m.finLine, verified, "B's row has its line");
  assert.equal(f.answers.length, 1, 'A answered once');
  // A watch landing B never writes on A's sheet either.
  f.m.showSheetLine(B, 'You hold it.', 'good');
  assert.equal(f.m.finIntent.line, words);
  assert.ok(MAIN_QML.includes('text: finSheetCard.line'));
  assert.ok(MAIN_QML.includes('label: finSheetCard.lineTone === "bad" ? "Try again" : "Claim"'));
});

test('0.7.2d: a claim the referee lost is watched again from Check now and the list, until Try again shows', () => {
  const A = 'fe1ceb2d5b6231c208f69ac7aabaf102';
  const lost = { game_id: A, state: 'verified', number: 2, lost: true };
  // Watched once this session, and its watch ended: the list still says lost, so it is watched again.
  const f = finMain();
  f.m.watchFinisherGame(A);
  f.h.clock.now += FinUi.POLL_FOR_MS + 1;
  f.m.watchFinisherCopy();
  assert.equal(f.m.finWatching(A), false);
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [lost] });
  assert.equal(f.m.finWatching(A), true, 'a lost claim is watched again');
  // Each turn of the watch asks the core, which sends it again and gives up after about 9 minutes.
  f.m.watchFinisherCopy();
  assert.equal(JSON.parse(f.h.take('finisher', 'status').args[1]).game_id, A);
  // Check now on it while not watched: its status says lost, so it is watched again.
  const g = finMain();
  g.m.finWatchedOnce = { [A]: true };
  g.m.checkFinisherNow(A);
  g.h.take('finisher', 'status').reply({ ok: true, claim: lost });
  assert.equal(g.m.finWatching(A), true);
  g.h.take('finisher', 'claims').reply({ ok: true, claims: [lost] });
  assert.equal(g.m.finWatchCount, 1);
  // One on its way and not lost is still watched once a session.
  const h = finMain();
  h.m.finWatchedOnce = { [A]: true };
  h.m.takeFinisherClaims([{ game_id: A, state: 'verified', number: 2 }]);
  assert.equal(h.m.finWatching(A), false);
  // The core gave up: no longer on its way, so no watch; the row offers Try again.
  h.m.takeFinisherClaims([{ game_id: A, state: '', can_retry: true, message: FinUi.REFEREE_UNREACHABLE_LINE }]);
  assert.equal(h.m.finWatching(A), false);
});

test('0.7.2d: Get test LEZ on the sheet asks the faucet as the first steps do, by the initial key', () => {
  const KEY = '02' + 'ab'.repeat(32);
  const short = { ...FIN_QUOTE, balance: '1200000', enough: false };
  const ask = (props) => {
    const f = finMain({ faucetUrl: 'https://faucet.example/faucet/pioneers', builtinPublicAccount: FIN_QUOTE.account,
      builtinPublicInitialKey: KEY, ...props });
    f.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
    f.h.take('finisher', 'quote').reply(short);
    assert.equal(f.m.finSheet.needsMore, true);
    f.m.finisherFaucet();
    const call = f.h.take('faucet');
    return { f, call, sent: JSON.parse(call.args[0]) };
  };
  const a = ask({});
  assert.equal(a.sent.account, KEY, 'an account never used on chain is paid by its initial key');
  assert.equal(a.sent.account, Ui.defaultFaucetAccount(false, FIN_QUOTE.account, KEY, FIN_QUOTE.account), 'as the first steps name it');
  assert.equal(a.sent.url, 'https://faucet.example/faucet/pioneers');
  a.call.reply({ ok: false, error: 'The faucet is busy. Try again shortly.' });
  assert.equal(a.f.m.finFaucetLine, 'The faucet is busy. Try again shortly.');
  // With Names Wallet connected the sheet still pays from the main Pioneers account.
  const n = ask({ usingNamesWallet: true, activePublicAccount: 'Public/9xNamesWalletAccountNotTheSheets' });
  assert.equal(n.sent.account, KEY);
  // The app doesn't know the sheet's account yet: the core pays it by its own default.
  const u = ask({ builtinPublicAccount: '', builtinPublicInitialKey: '' });
  assert.equal(u.sent.account, undefined);
  // The account known but not its key: never the plain account (the failing case), the core's default.
  const k = ask({ builtinPublicInitialKey: '' });
  assert.equal(k.sent.account, undefined);
  // The core names the account with its prefix: still the same account, asked by its key.
  const pre = ask({ builtinPublicAccount: 'Public/' + FIN_QUOTE.account });
  assert.equal(pre.sent.account, KEY);
  assert.ok(!MAIN_QML.includes('account: finSheet.account'));
});

test("0.7.2d: a sheet that finishes an earlier run's upload says so", () => {
  const sheet = FinUi.sheetModel({ ...FIN_QUOTE, finish_earlier: true, costs: { storage: '3100000', holding: '0', total: '3100000' } });
  assert.equal(sheet.lines[0].value, 'about 3,100,000 LEZ at most, to finish storing your earlier run');
});

test('0.7.2: a page opened again goes on with the room proof already being made', () => {
  const proof = { request: 'p1', state: 'running', message: 'gm all', status: { state: 'proving', elapsed_seconds: 9 } };
  const h = loadMain({ holdsNft: true });
  const m = h.main;
  m.connectWalletForAction = (why, ok) => ok();
  m.applyRoomEntry({ on_its_way: false, error: 'An older entry failed.', proof });
  assert.deepEqual([m.enterBusy, m.enterIsProblem, m.activeProofReq.request], [true, false, 'p1']);
  // Followed once, whatever later status reads say.
  const attempt = m.enterAttempt;
  m.applyRoomEntry({ on_its_way: false, error: null, proof });
  assert.equal(m.enterAttempt, attempt);

  // Ready: the entry goes out with the note written before, and once.
  const sent = [];
  m.submitRoomEnterCall = (slot, note) => { sent.push([slot, note]); };
  m.ensureSdk().current = { module: Ui.CORE_MODULE };
  m.pollMembershipProof();
  h.take('membership_proof_status', 'p1').reply({ success: true, value: { request: 'p1', state: 'done', status: { state: 'ready', proof: { slot: 'ab' } } } });
  assert.deepEqual(sent, [['ab', 'gm all']]);
  m.enterBusy = false;
  m.applyRoomEntry({ on_its_way: false, error: null, proof });
  assert.equal(m.enterBusy, false, 'this page already used that proof');

  for (const props of [{ roomEntered: true }, { roomFull: true }, { usingNamesWallet: true }]) {
    const o = loadMain({ holdsNft: true, ...props }).main;
    o.refreshRoomList = () => {};
    o.connectWalletForAction = () => assert.fail('nothing to go on with');
    o.applyRoomEntry({ on_its_way: false, error: null, proof });
    assert.equal(o.enterBusy, false);
  }
});

test('0.7.2: a refused entry is not shown as posted', () => {
  const parts = Ui.enterParts({ proofReq: null, callReq: { state: 'failed', phase: 'post', error: "It wasn't posted." } });
  assert.deepEqual(parts.map((p) => p.state), ['done', 'failed', 'waiting']);
});

// ── Game NFT claims without the proving tools (0.8.2) ─────────────────────────

const NO_PROVER = { coreAnswered: true, proverReady: false, proverInstallConfigured: true, helperAutoTried: true };
const proverStatus = (ready) => ({ ok: true, prover: { ready, install_configured: true, helper_outdated: false,
  message: ready ? 'Prover installed and ready.' : "The proving tools aren't installed yet. Install them once before claiming or proving." } });

test('0.8.2: Claim on the sheet starts without the proving tools, Names Wallet or not', () => {
  for (const props of [NO_PROVER, { ...NO_PROVER, usingNamesWallet: true }, { ...NO_PROVER, helperOutdated: true }]) {
    const f = finMain(props);
    openSheet(f);
    assert.equal(f.h.waiting('status'), 0, 'their state is not read for a game claim');
    assert.ok(Number(f.m.finSheet.total) > 0, 'it pays for its run record and holding');
    f.m.approveFinisher();
    const started = f.h.take('start');
    assert.equal(started.args[0], 'finisher_claim');
    assert.equal(f.m.finClaimBusy, true);
  }
  // The sheet has no proving-tools line or button, and Claim waits only for LEZ and the quote.
  const sheet = MAIN_QML.slice(MAIN_QML.indexOf('id: finSheetCard'), MAIN_QML.indexOf('// ── Item view (0.8.1)'));
  assert.ok(!/startInstallProver|proving tools|installLine|proverReady|helperOutdated/.test(sheet));
  assert.ok(sheet.includes('enabledNow: !root.finClaimBusy && !root.finQuoting && root.finSheet !== null && !root.finSheet.needsMore\n'));
  assert.ok(!/finProverWaiting|finRetryProverGame|finClaimsNeedProver|finProverRecheckTimer|PROVER_RECHECK_MS|SHEET_WAITED_PROVER_LINE/.test(MAIN_QML));
  assert.ok(!/finisher-(sheet|retry)-prover/.test(MAIN_QML));
});

test('0.8.2: a sheet left 9 minutes without the proving tools answers the usual words', () => {
  const f = finMain(NO_PROVER);
  openSheet(f);
  f.h.clock.now += FinUi.ANSWER_BY_MS + 1;
  f.m.finisherAnswerDeadline();
  assert.deepEqual([f.answers[0].data.ok, f.answers[0].data.state, f.answers[0].data.message],
    [false, 'cancelled', FinUi.SHEET_WAITED_LINE]);
  assert.deepEqual([f.m.finIntent.done, f.m.finIntent.line], [true, FinUi.SHEET_WAITED_LINE]);
});

test('0.8.2: Try again in the claims card starts without the proving tools', () => {
  const A = 'fe1ceb2d5b6231c208f69ac7aabaf102';
  const B = '00112233445566778899aabbccddeeff';
  const upload = 'Could not store your run record just now. Press Try again in a minute: what was sent is checked first, so nothing is paid twice.';
  // Its run record isn't stored and its holding isn't open: it still sends both.
  const sends = { game_id: A, state: '', replay_cid: '', holding: '', holding_open: false, can_retry: true, message: upload,
    answer: { ok: true, state: 'working', message: upload, replay_cid: '', number: '' } };
  const refereeOnly = { game_id: B, state: '', replay_cid: 'zrun', holding: 'H', holding_open: true, can_retry: true, code: 'BUSY',
    message: 'The referee is busy.', answer: null };
  for (const props of [NO_PROVER, { ...NO_PROVER, usingNamesWallet: true }]) {
    const f = finMain(props);
    f.m.takeFinisherClaims([sends, refereeOnly]);
    assert.equal(FinUi.claimRow(f.m.finClaimsShown[0]).line, upload, 'its own line, nothing about the tools');
    f.m.retryFinisherClaim(A);
    const a = f.h.take('start');
    assert.deepEqual([a.args[0], JSON.parse(a.args[1])], ['finisher_claim', { game_id: A, resume: 'true' }]);
    assert.equal(f.m.finClaimBusy, true);
    assert.equal(f.h.waiting('status'), 0);
    a.reply({ ok: false, error: 'No.' });
    f.m.retryFinisherClaim(B);
    assert.deepEqual(JSON.parse(f.h.take('start').args[1]), { game_id: B, resume: 'true' });
  }
  // The card has no proving-tools line or button.
  const card = MAIN_QML.slice(MAIN_QML.indexOf('text: FinUi.claimsHeading(root.finClaimsShown)'), MAIN_QML.indexOf('// Add a collection (room entrants only)'));
  assert.ok(!/startInstallProver|proving tools|installLine|proverReady|proverWait/.test(card));
  assert.ok(card.includes('readonly property bool showsRunLine: root.finRowShowsRunLine(row)'));
  assert.ok(card.includes('text: finClaimRow.showsRunLine ? root.finLine : finClaimRow.row.line'));
});

test('0.8.2: a failed claim reads no proving-tools state, with Names Wallet too', () => {
  const f = finMain({ usingNamesWallet: true, walletConnected: false, coreAnswered: true, helperAutoTried: true });
  openSheet(f);
  startClaim(f);
  f.m.pollFinisherJob();
  const words = 'The network didn\'t answer while opening your NFT holding. Nothing was paid for it. Try again.';
  // An older core still marked it prover_missing: nothing more is read for it.
  f.h.take('job').reply({ ok: true, state: 'failed', error: words, result: { game_id: FIN_QUOTE.game_id, can_retry: true, prover_missing: true,
    answer: { ok: false, state: 'refused', message: words, replay_cid: '', number: '' } } });
  assert.deepEqual([f.answers[0].data.ok, f.answers[0].data.state, f.answers[0].data.message], [false, 'refused', words]);
  assert.equal(f.h.waiting('status'), 0);
  assert.ok(!/prover_missing/.test(MAIN_QML.slice(MAIN_QML.indexOf('    function pollFinisherJob()'), MAIN_QML.indexOf('    function watchFinisherGame('))));
});

// The core's words for a helper older than the one this version comes with (prover.rs).
const PINNED_HELPER_WORDS = (() => {
  const src = readFileSync(new URL('../basecamp/core/rust-lib/core/src/prover.rs', import.meta.url), 'utf8');
  const m = /pub const PINNED_HELPER_MESSAGE: &str =\s*"([^"]+)";/.exec(src);
  assert.ok(m, 'PINNED_HELPER_MESSAGE in prover.rs');
  return m[1];
})();

test('0.8.2: an old helper refused at the quote: asked again shortly, then the core\'s words as they are', () => {
  assert.equal(PINNED_HELPER_WORDS, 'This claim needs Logos Pioneers 0.8.2. Update or reopen Logos Pioneers, then try again.');
  const f = finMain(NO_PROVER);
  f.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  const refused = { ok: false, retry_soon: true, title: 'Gauntlet Run', message: PINNED_HELPER_WORDS,
    answer: { ok: false, state: 'refused', message: PINNED_HELPER_WORDS, replay_cid: '', number: '' } };
  // Asked again every 5 s, six times (the helper may be being put in place); Checking shows meanwhile.
  for (let i = 0; i < 6; i++) {
    f.h.take('finisher', 'quote').reply(refused);
    assert.equal(f.m.finQuoting, true, `retry ${i}`);
    assert.equal(f.m.finIntent.problem, '');
    const t = f.h.timers.pop();
    assert.equal(t.ms, 5000);
    t.fire();
  }
  f.h.take('finisher', 'quote').reply(refused);
  assert.equal(f.m.finQuoting, false);
  assert.equal(f.m.finIntent.problem, PINNED_HELPER_WORDS, 'the core\'s words, as they are');
  assert.equal(f.m.finSheet, null, 'no price, no Claim');
  assert.deepEqual([f.answers[0].data.ok, f.answers[0].data.message], [false, PINNED_HELPER_WORDS]);
  assert.equal(f.h.waiting('status'), 0);
});

// ── The claims card agrees with the sheet (0.8.2) ─────────────────────────────

const LANDED_WORDS = 'Your Finisher NFT #4 for Gauntlet Run is in Logos Pioneers → Collections.';
const ON_ITS_WAY_WORDS = 'Verified. Your Finisher NFT #4 is on its way: see Logos Pioneers → Collections.';
function finClaim(extra = {}) {
  return { game_id: FIN_QUOTE.game_id, title: 'Gauntlet Run', name: 'gauntletrun', state: 'sent', number: 4, code: '',
    message: ON_ITS_WAY_WORDS, note: '', completion: false, nft: 'Finisher', can_retry: false, lost: false, unreachable: false,
    replay_cid: 'zrun', holding: 'H', holding_open: true, answer: { ok: true, state: 'sent', message: ON_ITS_WAY_WORDS, replay_cid: 'zrun', number: '4' },
    updated_ms: 1, ...extra };
}
const onItsWay = (m, game) => FinUi.shownClaims(m.finClaims).filter((c) => FinUi.claimRow(c).onItsWay && c.game_id === game).length;

test('0.8.2: Try again refused at the start (an older helper) says why on its row, sheet or not', () => {
  const G = FIN_QUOTE.game_id;
  const busy = { game_id: G, title: 'Gauntlet Run', state: '', can_retry: true, code: 'BUSY', message: 'The referee is busy.', answer: null };
  const f = finMain(NO_PROVER);
  f.m.takeFinisherClaims([busy]);
  const row = () => FinUi.claimRow(f.m.finClaimsShown[0]);
  assert.equal(f.m.finRowShowsRunLine(row()), false, 'its saved line before');
  f.m.retryFinisherClaim(G);
  assert.equal(f.m.finRowShowsRunLine(row()), true, 'Starting… while it starts');
  assert.equal(f.m.finLine, FinUi.STARTING_LINE);
  // The core saves nothing on the claim for this refusal: the row is the only place it shows.
  f.h.take('start').reply({ ok: false, error: PINNED_HELPER_WORDS });
  assert.equal(f.m.finClaimBusy, false);
  assert.deepEqual([f.m.finRowShowsRunLine(row()), f.m.finLine, f.m.finLineTone], [true, PINNED_HELPER_WORDS, 'bad']);
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [busy] });
  assert.equal(f.m.finRowShowsRunLine(row()), true, 'still, after the list');
  // Another game's claim starting: this row is back on its own saved line.
  f.m.finJobGame = '00112233445566778899aabbccddeeff';
  assert.equal(f.m.finRowShowsRunLine(row()), false);
  // A claim that ended well never keeps its running line on the row.
  const g = finMain();
  g.m.takeFinisherClaims([busy]);
  g.m.retryFinisherClaim(G);
  g.h.take('start').reply({ ok: true, job_id: 'job-4' });
  g.m.pollFinisherJob();
  g.h.take('job').reply({ ok: true, state: 'done', words: ON_ITS_WAY_WORDS, result: { game_id: G, state: 'sent', number: 4, message: ON_ITS_WAY_WORDS } });
  assert.equal(g.m.finRowShowsRunLine(FinUi.claimRow(g.m.finClaimsShown[0])), false);
  assert.equal(FinUi.claimRow(g.m.finClaimsShown[0]).line, 'Verified. Finisher NFT #4 is on its way.');
});

test('0.8.2: once the sheet says the copy landed, its row is no longer "on its way", without waiting for the claims list', () => {
  const f = finMain();
  const G = FIN_QUOTE.game_id;
  openSheet(f);
  startClaim(f);
  f.m.pollFinisherJob();
  // The referee printed it; the chain doesn't show it yet: the job ends "sent", the copy is watched.
  f.h.take('job').reply({ ok: true, state: 'done', words: ON_ITS_WAY_WORDS, result: { game_id: G, state: 'sent', number: 4,
    replay_cid: 'zrun', message: ON_ITS_WAY_WORDS, answer: finClaim().answer } });
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [finClaim()] });
  assert.equal(onItsWay(f.m, G), 1);
  assert.equal(f.m.finWatching(G), true);
  // The watch's status: on chain now. The sheet says so from this answer...
  f.m.watchFinisherCopy();
  f.h.take('finisher', 'status').reply({ ok: true, claim: finClaim({ state: 'landed', message: LANDED_WORDS, answer: null, updated_ms: 2 }) });
  assert.deepEqual([f.m.finIntent.line, f.m.finIntent.lineTone], [LANDED_WORDS, 'good']);
  // ...and so does the card at once: the claims list asked after it waits behind the core's other
  // calls (collections_list is still out), and is dropped when it waits too long.
  assert.equal(onItsWay(f.m, G), 0, 'the row agrees with the sheet');
  assert.equal(f.h.waiting('finisher'), 1, 'the list is still read');
  f.h.take('finisher', 'claims').reply({ ok: false, error: 'timeout' });
  assert.equal(onItsWay(f.m, G), 0, 'a list that never came changes nothing');
  assert.deepEqual(f.m.finClaims.map((c) => c.state), ['landed']);
});

test('0.8.2: a claim job that ends landed or on its way changes its row from the same answer', () => {
  const G = FIN_QUOTE.game_id;
  // Try again on a row the referee was too busy for: it lands at once.
  const f = finMain();
  f.m.takeFinisherClaims([finClaim({ state: '', number: 0, code: 'BUSY', can_retry: true, message: 'The referee is busy.', answer: null })]);
  assert.equal(FinUi.claimRow(f.m.finClaimsShown[0]).canRetry, true);
  f.m.retryFinisherClaim(G);
  f.h.take('start').reply({ ok: true, job_id: 'job-2' });
  f.m.pollFinisherJob();
  f.h.take('job').reply({ ok: true, state: 'done', words: LANDED_WORDS, result: { game_id: G, state: 'landed', number: 4,
    replay_cid: 'zrun', message: LANDED_WORDS, answer: { ok: true, state: 'landed', message: LANDED_WORDS, replay_cid: 'zrun', number: '4' } } });
  assert.equal(f.h.waiting('finisher'), 1, 'the claims list is still to come');
  assert.deepEqual(f.m.finClaimsShown, [], 'landed: in Your copies, not in the card');
  assert.equal(FinUi.savedAnswer(f.m.finClaims, G).state, 'landed', 'a second request hears landed too');
  // Accepted, not yet on chain: on its way, and no Try again beside it.
  const g = finMain();
  g.m.takeFinisherClaims([finClaim({ state: '', number: 0, code: 'BUSY', can_retry: true, message: 'The referee is busy.', answer: null })]);
  g.m.retryFinisherClaim(G);
  g.h.take('start').reply({ ok: true, job_id: 'job-3' });
  g.m.pollFinisherJob();
  g.h.take('job').reply({ ok: true, state: 'done', words: ON_ITS_WAY_WORDS, result: { game_id: G, state: 'sent', number: 4,
    replay_cid: 'zrun', message: ON_ITS_WAY_WORDS } });
  const row = FinUi.claimRow(g.m.finClaimsShown[0]);
  assert.deepEqual([row.onItsWay, row.canRetry, row.line], [true, false, 'Verified. Finisher NFT #4 is on its way.']);
  // A first claim has no row yet: it gets one from the sheet's game and this answer (0.9; 0.8.2
  // waited for the list, and the row was missing for a while).
  const h = finMain();
  openSheet(h);
  startClaim(h);
  h.m.pollFinisherJob();
  h.h.take('job').reply({ ok: true, state: 'done', words: LANDED_WORDS, result: { game_id: G, state: 'landed', number: 4, message: LANDED_WORDS } });
  assert.deepEqual([h.m.finClaims.length, h.m.finClaims[0].title, h.m.finClaims[0].state], [1, 'Gauntlet Run', 'landed']);
  assert.deepEqual(h.m.finClaimsShown, [], 'landed: in Your copies, not in the card');
});

test('0.8.2: Check now, a quote and a start that find the claim accepted change its row at once', () => {
  const G = FIN_QUOTE.game_id;
  const f = finMain();
  f.m.takeFinisherClaims([finClaim()]);
  f.m.stopWatchingFinisher(G);
  f.m.checkFinisherNow(G);
  f.h.take('finisher', 'status').reply({ ok: true, claim: finClaim({ state: 'landed', message: LANDED_WORDS }) });
  assert.equal(onItsWay(f.m, G), 0);
  // The referee's note while it prints: the row shows it as the sheet does.
  const n = finMain();
  n.m.takeFinisherClaims([finClaim()]);
  n.m.watchFinisherCopy();
  n.h.take('finisher', 'status').reply({ ok: true, claim: finClaim({ note: 'Printing: 2 ahead of yours.' }) });
  assert.equal(FinUi.claimRow(n.m.finClaimsShown[0]).line, 'Printing: 2 ahead of yours.');
  // A quote that finds it accepted already.
  const q = finMain();
  q.m.takeFinisherClaims([finClaim()]);
  q.m.finisherIntentArrived('req-1', Stub.stubFinisherParams('finisher-sheet'), 'LNS Browser');
  q.h.take('finisher', 'quote').reply({ ok: true, already: true, game_id: G, title: 'Gauntlet Run', state: 'landed', number: 4,
    replay_cid: 'zrun', message: LANDED_WORDS, answer: { ok: true, state: 'landed', message: LANDED_WORDS, replay_cid: 'zrun', number: '4' } });
  assert.equal(q.m.finIntent.line, LANDED_WORDS);
  assert.equal(onItsWay(q.m, G), 0);
  // A start that finds it accepted already (its full saved claim).
  const s = finMain();
  s.m.takeFinisherClaims([finClaim({ state: '', can_retry: true, code: 'BUSY', message: 'The referee is busy.' })]);
  s.m.retryFinisherClaim(G);
  s.h.take('start').reply({ ok: true, already: finClaim({ state: 'landed', message: LANDED_WORDS }), answer: null });
  assert.deepEqual(s.m.finClaimsShown, []);
});

// ── Collections wait for the proving tools (0.8.0) ───────────────────────────

const ADD_FORM = { addName: 'Orbit Postcards', addCopies: '12', addPicturePath: '/p/orbit.png', addPictureInfo: { stored_size: 10 }, addFormOpen: true };
const CREATE_REFUSED = "Logos Pioneers' proving tools aren't installed, so the collection can't be added. Nothing was paid or sent. Install them, then press Add collection in Logos Pioneers → Collections.";
const CLAIM_REFUSED = "Logos Pioneers' proving tools aren't installed, so the copy can't be claimed. Nothing was sent. Install them, then press Claim in Logos Pioneers → Collections.";
const ADD_CARD = MAIN_QML.slice(MAIN_QML.indexOf('id: addCard'), MAIN_QML.indexOf('// Listed collections'));
const LIST_CARD = MAIN_QML.slice(MAIN_QML.indexOf('id: listCardCol'), MAIN_QML.indexOf('id: bigArtCol'));

// A list refresh asks for the balance last (a status read): answer it, so the next read is ours.
function refreshedList(h, list, state, ready) {
  answerRefreshed(h, list, state);
  while (h.waiting('status') > 0) h.take('status').reply(proverStatus(ready));
}

// Installs on the card's button, as the Finisher sheet does, and answers the status read after it.
function installThere(h, ready) {
  h.main.startInstallProver();
  assert.equal(h.main.installingProver, true, 'it says so at once');
  assert.equal(h.main.installLine, 'Checking the proving tools…');
  h.take('start', 'install').reply({ ok: true, job_id: 'install-1' });
  h.main.pollInstallJob();
  h.take('job').reply({ ok: true, state: 'done', words: 'Proving tools installed.' });
  assert.equal(h.main.installingProver, false);
  h.take('status').reply(proverStatus(ready));
}

test('0.8.0: without the proving tools Add collection waits beside its line and Install button, and turns on by itself', () => {
  const h = loadMain({ ...NO_PROVER, ...ADD_FORM });
  const m = h.main;
  assert.equal(m.addProverWaiting, true);
  assert.equal(m.addFormProverShown, true);
  assert.equal(m.addFormCheck.ok, true, 'only the proving tools are missing');
  // A press anyway starts nothing; the form shows why, and their state is read again.
  m.addError = 'An older failure.';
  m.addFormOpen = false;
  m.submitAddCollection(true);
  assert.equal(h.waiting('start'), 0, 'nothing started, nothing paid');
  assert.equal(m.addBusy, false);
  assert.equal(m.addError, '');
  assert.equal(m.addFormOpen, true, 'the form opens on its line and Install button');
  h.take('status').reply(proverStatus(false));
  assert.equal(m.addProverWaiting, true);
  // Installed on the form: Add collection turns on by itself and adds.
  installThere(h, true);
  assert.equal(m.proverReady, true);
  assert.equal(m.addProverWaiting, false);
  assert.equal(m.addFormProverShown, false);
  m.submitAddCollection(true);
  const started = h.take('start', 'collection_create');
  assert.equal(JSON.parse(started.args[1]).name, 'Orbit Postcards');
  assert.equal(m.addBusy, true);

  // The form: the line and both buttons sit right above Add collection, which stays off meanwhile.
  assert.ok(MAIN_QML.includes('readonly property bool colProverWaiting: coreAnswered && !proverReady\n'));
  assert.ok(MAIN_QML.includes('readonly property bool addProverWaiting: colProverWaiting && ColUi.createNeedsProver(pendingCreate)\n'));
  assert.ok(MAIN_QML.includes('enabledNow: !root.addBusy && !root.colClaimBusy && root.pendingCreate === null && root.addFormCheck.ok && !root.addProverWaiting'));
  const form = ADD_CARD.slice(ADD_CARD.indexOf('visible: root.addFormProverShown\n'), ADD_CARD.indexOf('label: "Add collection"'));
  assert.ok(form.includes('text: ColUi.proverWaitLine("add", root.proverInstallConfigured, root.helperOutdated)'));
  assert.equal((form.match(/onPressed: root\.startInstallProver\(\)/g) || []).length, 2, 'Install and Update beside Add collection');
  assert.ok(form.includes('label: "Install proving tools"') && form.includes('label: "Update proving tools"'));
  assert.ok(form.includes('visible: root.addFormProverShown && root.proverInstallConfigured && !root.helperOutdated'));
  assert.ok(form.includes('visible: root.addFormProverShown && root.proverInstallConfigured && root.helperOutdated'));
  assert.ok(form.includes('visible: root.addFormProverShown && root.installLine !== ""'));
  assert.equal((form.match(/strong: true/g) || []).length, 1, 'only Add collection is the primary');
  // The form's Try again waits too, and the one above the form.
  assert.match(ADD_CARD, /label: root\.pendingCreate !== null \? "Resume" : "Try again"\n\s+enabledNow: !root\.colClaimBusy && !root\.addProverWaiting\n/);
  assert.match(ADD_CARD, /label: "Try again"\n(\s+\/\/[^\n]*\n)+\s+enabledNow: !root\.colClaimBusy && !root\.addProverWaiting\n\s+onPressed: \{\n\s+if \(root\.pendingCreate !== null\) root\.startResumeCreate\(\)\n/);
});

test('0.8.0: Add collection gates on the core prover check alone, Names Wallet or not, never before a status', () => {
  // Names Wallet in use: Collections still run on the Pioneers helper and wallet, so it waits.
  const n = loadMain({ ...NO_PROVER, ...ADD_FORM, usingNamesWallet: true, walletConnected: true });
  assert.equal(n.main.addProverWaiting, true);
  n.main.submitAddCollection(true);
  assert.equal(n.waiting('start'), 0);
  // Ready with Names Wallet: it adds.
  const r = loadMain({ ...ADD_FORM, coreAnswered: true, proverReady: true, usingNamesWallet: true });
  assert.equal(r.main.addProverWaiting, false);
  r.main.submitAddCollection(true);
  assert.equal(r.take('start').args[0], 'collection_create');
  // No status read yet: nothing is known, so nothing waits (the core checks at the start).
  const u = loadMain({ ...ADD_FORM, coreAnswered: false, proverReady: false });
  assert.equal(u.main.addProverWaiting, false);
  u.main.submitAddCollection(true);
  assert.equal(u.take('start').args[0], 'collection_create');
  // The words when the download isn't set up, or the helper needs an update.
  assert.match(ColUi.proverWaitLine('add', false, false), /download isn't set up/);
  assert.match(ColUi.proverWaitLine('add', true, true), /Update them here/);
  assert.ok(!/(colProverWaiting|addProverWaiting|claimProverShown|addFormProverShown):[^\n]*usingNamesWallet/.test(MAIN_QML));
});

test('0.8.0: Resume waits for the proving tools only while the collection still sends something', () => {
  const upload = { name: 'Orbit Postcards', step: 'upload', config: null, faucet_tx: 'aa' };
  const h = loadMain({ ...NO_PROVER, pendingCreate: upload, addError: 'Could not store the picture.' });
  const m = h.main;
  assert.equal(m.addProverWaiting, true);
  assert.equal(m.addFormProverShown, false, 'its own box shows the line, beside Resume');
  m.startResumeCreate();
  assert.equal(h.waiting('start'), 0, 'nothing started');
  assert.equal(m.addError, '', 'an earlier line goes');
  assert.equal(m.addBusy, false);
  assert.equal(h.waiting('status'), 1, 'their state is read again');
  h.take('status').reply(proverStatus(true));
  m.startResumeCreate(true);
  assert.deepEqual(JSON.parse(h.take('start', 'collection_create').args[1]), { resume: true });

  // On chain already: only its listing is left, which needs no prover.
  const listing = loadMain({ ...NO_PROVER, pendingCreate: { name: 'Orbit Postcards', step: 'list', config: 'Cfg1' } });
  assert.equal(listing.main.addProverWaiting, false);
  listing.main.startResumeCreate();
  assert.deepEqual(JSON.parse(listing.take('start', 'collection_create').args[1]), { resume: true });

  // The Resume box: Resume stays off, its line and both buttons under it.
  assert.ok(ADD_CARD.includes('enabledNow: !root.colClaimBusy && !root.addBusy && !root.discardBusy && !root.addProverWaiting'));
  const box = ADD_CARD.slice(ADD_CARD.indexOf('id: resumeCol'), ADD_CARD.indexOf('ColUi.DISCARD_WARNING_LINE'));
  assert.ok(box.includes('text: ColUi.proverWaitLine("resume", root.proverInstallConfigured, root.helperOutdated)'));
  assert.equal((box.match(/onPressed: root\.startInstallProver\(\)/g) || []).length, 2);
  assert.ok(box.includes('visible: root.addProverWaiting && root.installLine !== ""'));
  assert.equal((ADD_CARD.match(/onPressed: root\.startInstallProver\(\)/g) || []).length, 6, 'one line and its buttons per place');
});

test('0.8.0: Claim waits for the proving tools, also with Names Wallet; the list offers them once', () => {
  const { list, state } = listed();
  const h = loadMain({ ...NO_PROVER, roomEntered: true, usingNamesWallet: true });
  const m = h.main;
  refreshedList(h, list, state, false);
  const item = m.mergedCollections.find((c) => ColUi.showsClaim(c, true));
  assert.ok(item);
  assert.equal(m.colProverWaiting, true);
  assert.equal(m.claimProverShown, true);
  m.colClaimError = 'An older failure.';
  m.colClaimRefused = true;
  m.startCollectionClaim(item);
  assert.equal(h.waiting('start'), 0, 'nothing started, nothing asked of the faucet');
  assert.equal(m.colClaimBusy, false);
  assert.deepEqual([m.colClaimError, m.colClaimRefused, m.colClaimLine], ['', false, '']);
  assert.equal(h.waiting('status'), 1, 'their state is read again');
  h.take('status').reply(proverStatus(false));
  assert.equal(m.claimProverShown, true);
  installThere(h, true);
  assert.equal(m.colProverWaiting, false);
  assert.equal(m.claimProverShown, false, 'the line goes once they are ready');
  m.startCollectionClaim(item);
  assert.deepEqual(JSON.parse(h.take('start', 'collection_claim').args[1]), { config: item.config });
  assert.equal(m.colClaimBusy, true);

  // Not shown with no Claim button (not in the room yet, or nothing left to claim).
  const out = loadMain({ ...NO_PROVER, roomEntered: false });
  refreshedList(out, list, state, false);
  assert.equal(out.main.claimProverShown, false);

  // Each row's Claim (and the Try again above the list) stays off, unless that collection's
  // claim was already sent; one line for the whole list.
  assert.ok(MAIN_QML.includes('enabledNow: !root.colClaimBusy && !root.addBusy && !ColUi.claimWaitsForProver(modelData, root.colProverWaiting, root.colSentClaims)\n                                            onPressed: root.startCollectionClaim(modelData)'));
  assert.ok(MAIN_QML.includes('enabledNow: !root.colClaimBusy && !root.addBusy && !root.colClaimRetryWaits\n                                onPressed: root.startCollectionClaim(root.colClaimLastItem)'));
  assert.ok(MAIN_QML.includes('readonly property bool colClaimRetryWaits: ColUi.claimWaitsForProver(colClaimLastItem, colProverWaiting, colSentClaims)\n'));
  assert.ok(MAIN_QML.includes('readonly property bool claimProverShown: colProverWaiting && roomEntered && ColUi.anyClaimWaits(mergedCollections, heldCopiesKnown, colProverWaiting, colSentClaims)\n'));
  const before = LIST_CARD.slice(0, LIST_CARD.indexOf('Repeater {'));
  assert.ok(before.includes('text: ColUi.proverWaitLine("claim", root.proverInstallConfigured, root.helperOutdated)'));
  assert.equal((before.match(/onPressed: root\.startInstallProver\(\)/g) || []).length, 2, 'Install and Update, once above the rows');
  assert.equal((LIST_CARD.slice(LIST_CARD.indexOf('Repeater {')).match(/startInstallProver/g) || []).length, 0, 'not in each row');
});

test('0.8.0: a start refused for want of the proving tools reads their state again, and the card takes over', () => {
  // The app hadn't read the status yet: the core refuses; once the status says so, its line and
  // Install button replace the refusal's words.
  const h = loadMain({ ...ADD_FORM, coreAnswered: false, helperAutoTried: true });
  const m = h.main;
  m.submitAddCollection(true);
  h.take('start', 'collection_create').reply({ ok: false, prover_missing: true, helper_outdated: false, error: CREATE_REFUSED });
  assert.equal(m.addBusy, false);
  assert.equal(m.addError, CREATE_REFUSED, 'said at once');
  h.take('status').reply(proverStatus(false));
  assert.equal(m.addError, '');
  assert.equal(m.addFormProverShown, true);
  // Ready after all (installed meanwhile): the words stay, with Try again on.
  const r = loadMain({ ...ADD_FORM, coreAnswered: false, helperAutoTried: true });
  r.main.submitAddCollection(true);
  r.take('start').reply({ ok: false, prover_missing: true, helper_outdated: false, error: CREATE_REFUSED });
  r.take('status').reply(proverStatus(true));
  assert.equal(r.main.addError, CREATE_REFUSED);
  assert.equal(r.main.addProverWaiting, false);
  // Any other refusal reads nothing.
  const o = loadMain({ ...ADD_FORM, coreAnswered: false });
  o.main.submitAddCollection(true);
  o.take('start').reply({ ok: false, error: 'The faucet is not answering.' });
  assert.equal(o.waiting('status'), 0);

  // The same for a claim.
  const { list, state } = listed();
  const c = loadMain({ coreAnswered: false, roomEntered: true, helperAutoTried: true });
  answerRefreshed(c, list, state);
  // Its balance read is still on its way: the refusal comes first.
  const item = c.main.mergedCollections.find((x) => ColUi.showsClaim(x, true));
  c.main.startCollectionClaim(item);
  c.take('start', 'collection_claim').reply({ ok: false, prover_missing: true, helper_outdated: false, error: CLAIM_REFUSED });
  assert.equal(c.main.colClaimError, CLAIM_REFUSED);
  assert.equal(c.main.colClaimBusy, false);
  assert.equal(c.waiting('status'), 2);
  c.take('status').reply({ ...proverStatus(false), room: { entered: true } });
  c.take('status').reply({ ...proverStatus(false), room: { entered: true } });
  assert.deepEqual([c.main.colClaimError, c.main.colClaimRefused, c.main.claimProverShown], ['', false, true]);
});

test('0.8.0: a create or claim whose send failed for want of the proving tools reads their state again', () => {
  const words = "Logos Pioneers' proving tools are missing or out of date, so the collection can't be finished. Install them, then press Resume in Logos Pioneers → Collections: what was paid is kept, so nothing is paid twice.";
  // The Pioneers wallet: its balance read after the step reads their state too (one read, never two).
  const h = loadMain({ addBusy: true, addJobId: 'col-create-1', coreAnswered: true, proverReady: true, helperAutoTried: true,
    pendingCreate: { name: 'Orbit Postcards', step: 'upload', config: null } });
  h.main.pollCollectionCreateJob();
  h.take('job', 'col-create-1').reply({ ok: true, state: 'failed', error: words, result: { prover_missing: true } });
  assert.equal(h.main.addError, words);
  assert.equal(h.main.addBusy, false);
  assert.equal(h.waiting('status'), 1);
  h.take('status').reply(proverStatus(false));
  assert.equal(h.main.addProverWaiting, true, 'Resume now waits for them');
  // Names Wallet: only a step stopped for them reads their state.
  for (const [result, reads] of [[{ prover_missing: true }, 1], [null, 0]]) {
    const n = loadMain({ addBusy: true, addJobId: 'col-create-1', usingNamesWallet: true, walletConnected: false });
    n.main.pollCollectionCreateJob();
    n.take('job').reply({ ok: true, state: 'failed', error: 'x', result });
    assert.equal(n.waiting('status'), reads, JSON.stringify(result));
    const c = loadMain({ colClaimBusy: true, colClaimJobId: 'col-claim-1', usingNamesWallet: true, walletConnected: false });
    c.main.pollCollectionClaimJob();
    c.take('job', 'col-claim-1').reply({ ok: true, state: 'failed', error: 'x', result: result && { config: 'C', holding: 'H', ...result } });
    assert.equal(c.main.colClaimBusy, false);
    assert.equal(c.waiting('status'), reads, JSON.stringify(result));
  }
});

// ── 0.8.0 review: a claim already sent, and the Try again buttons, without the proving tools ──

const HELD_CHECK_FAILED = 'Could not check your copy of this collection on chain. Nothing was sent. Try again in a minute.';
const REVERTED = 'The claim of Midnight Relay was in block 77 but no copy reached your account (the last copies may have been taken). Claiming again uses the same account, so it can never make a second copy.';

// Midnight Relay's claim was sent and isn't on chain yet; Orbit Postcards' Claim waits.
function sentListed() {
  const bridge = Stub.createStubBridge('collections-sent-prover');
  const list = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'collections_list', []));
  const state = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'collections_state', []));
  return { list, state };
}

function sentMain(props = {}) {
  const { list, state } = sentListed();
  const h = loadMain({ ...NO_PROVER, roomEntered: true, ...props });
  refreshedList(h, list, state, props.proverReady === true);
  const relay = h.main.mergedCollections.find((c) => c.name === 'Midnight Relay');
  const orbit = h.main.mergedCollections.find((c) => c.name === 'Orbit Postcards');
  return { h, m: h.main, list, state, relay, orbit };
}

test('0.8.0 review: without the proving tools a claim already sent keeps its Claim on; it reads that claim, never starts one', () => {
  const { h, m, state, relay, orbit } = sentMain();
  assert.deepEqual(state.sent_claims, [{ config: relay.config, job_id: 'col-claim-sent' }]);
  assert.equal(m.colProverWaiting, true);
  assert.equal(ColUi.claimWaitsForProver(relay, m.colProverWaiting, m.colSentClaims), false, "Relay's Claim is on");
  assert.equal(ColUi.claimWaitsForProver(orbit, m.colProverWaiting, m.colSentClaims), true, "Orbit's waits");
  assert.equal(m.claimProverShown, true, 'the list says why, once, for Orbit');
  // Pressed: it says so at once and reads the sent claim's job. Nothing starts.
  m.startCollectionClaim(relay);
  assert.equal(m.colClaimBusy, true);
  assert.equal(m.colClaimLine, ColUi.SENT_CLAIM_CHECK_LINE);
  assert.equal(m.colClaimConfig, relay.config);
  assert.equal(m.colClaimJobId, 'col-claim-sent');
  m.pollCollectionClaimJob();
  h.take('job', 'col-claim-sent').reply({ ok: true, state: 'not_seen_yet', words: '', result: { config: relay.config } });
  assert.equal(m.colClaimLine, 'Sent. Waiting for the chain to show it…');
  assert.equal(m.colClaimBusy, true);
  // Still not shown after the wait: it says so, and the list is read again (has a new claim come
  // due, which needs the tools?).
  h.clock.now += 16 * 60 * 1000;
  m.pollCollectionClaimJob();
  h.take('job', 'col-claim-sent').reply({ ok: true, state: 'not_seen_yet', words: '', result: { config: relay.config } });
  assert.equal(m.colClaimBusy, false);
  assert.match(m.colClaimError, /^The claim was sent but the chain hasn't shown it yet\. Try again later/);
  const { list } = sentListed();
  answerRefresh(h, list, { ...state, sent_claims: [] });
  while (h.waiting('status') > 0) h.take('status').reply(proverStatus(false));
  assert.deepEqual(m.colSentClaims, []);
  assert.equal(ColUi.claimWaitsForProver(relay, m.colProverWaiting, m.colSentClaims), true, 'a new claim waits for the tools');
  assert.equal(h.waiting('start'), 0, 'nothing started, nothing asked of the faucet');
  m.startCollectionClaim(relay);
  assert.equal(h.waiting('start'), 0);
  assert.equal(h.waiting('job'), 0);
});

test('0.8.0 review: following a claim already sent shows that it landed, or that no copy came, without the proving tools', () => {
  // Landed: its copy shows (the list is read again).
  const a = sentMain();
  a.m.startCollectionClaim(a.relay);
  a.m.pollCollectionClaimJob();
  a.h.take('job', 'col-claim-sent').reply({ ok: true, state: 'done', words: 'You hold copy #2 of Midnight Relay.', result: { config: a.relay.config, copy_number: 2 } });
  assert.equal(a.m.colClaimBusy, false);
  assert.equal(a.m.colClaimLine, 'You hold copy #2 of Midnight Relay.');
  assert.equal(a.m.colClaimError, '');
  assert.equal(a.h.waiting('collections_list'), 1);
  assert.equal(a.h.waiting('start'), 0);

  // In a block with no copy: its words show, and its Claim (Try again) then waits for the tools,
  // beside the list's line and Install button.
  const r = sentMain();
  r.m.startCollectionClaim(r.relay);
  r.m.pollCollectionClaimJob();
  r.h.take('job', 'col-claim-sent').reply({ ok: true, state: 'failed', error: REVERTED, words: REVERTED, result: { config: r.relay.config, holding: 'H' } });
  assert.equal(r.m.colClaimBusy, false);
  assert.equal(r.m.colClaimError, REVERTED);
  assert.equal(r.m.colClaimRefused, true);
  assert.deepEqual(r.m.colSentClaims, []);
  assert.equal(ColUi.claimWaitsForProver(r.relay, r.m.colProverWaiting, r.m.colSentClaims), true);
  assert.equal(r.m.claimProverShown, true);
  r.m.startCollectionClaim(r.relay);
  assert.equal(r.h.waiting('start'), 0, 'a new claim waits for the tools');
  assert.equal(r.h.waiting('job'), 0);
});

test('0.8.0 review: with the proving tools, or with nothing sent, Claim works as before', () => {
  // Ready: the core's start follows the sent claim itself.
  const ready = sentMain({ proverReady: true });
  assert.equal(ready.m.colProverWaiting, false);
  ready.m.startCollectionClaim(ready.relay);
  assert.deepEqual(JSON.parse(ready.h.take('start', 'collection_claim').args[1]), { config: ready.relay.config });
  assert.equal(ready.m.colClaimLine, 'Asking the faucet…');
  // Nothing sent: Orbit's Claim starts nothing and reads the tools' state again.
  const off = sentMain();
  off.m.startCollectionClaim(off.orbit);
  assert.equal(off.m.colClaimBusy, false);
  assert.equal(off.h.waiting('start'), 0);
  assert.equal(off.h.waiting('job'), 0);
  assert.equal(off.h.waiting('status'), 1);
  // A collections_state that fails keeps the sent claims already known.
  off.h.take('status').reply(proverStatus(false));
  off.m.refreshCollections(null);
  off.h.take('collections_list').reply(sentListed().list);
  off.h.take('collections_state').reply({ ok: false, error: 'busy' });
  assert.deepEqual(off.m.colSentClaims, [{ config: off.relay.config, job_id: 'col-claim-sent' }]);

  // Each row: the line under a collection whose claim was sent, while the tools aren't ready.
  const row = MAIN_QML.slice(MAIN_QML.indexOf('id: colCard'), MAIN_QML.indexOf('id: bigArtCol'));
  assert.ok(row.includes('readonly property bool followsSent: root.colProverWaiting && root.roomEntered\n'));
  assert.ok(row.includes('&& ColUi.showsClaim(modelData, root.heldCopiesKnown) && ColUi.sentClaimJob(root.colSentClaims, modelData.config) !== ""\n'));
  assert.match(row, /visible: colCard\.followsSent && colCard\.claimNote === ""\n(\s+[^\n]*\n){2}\s+text: ColUi\.SENT_CLAIM_LINE\n/);
  assert.ok(MAIN_QML.includes('colSentClaims = ColUi.sentClaimsFrom(stRes)\n'));
});

test('0.8.0 review: the Try again above a closed Add form waits beside its own line and Install button', () => {
  const h = loadMain({ ...NO_PROVER, addError: ColUi.CREATE_NOT_STARTED_LINE, addFormOpen: false });
  const m = h.main;
  assert.equal(m.addProverWaiting, true);
  assert.equal(m.addErrorProverShown, true);
  // One line per card: with the form open the form's own line shows, with an unfinished
  // collection its box; and none without an error or while adding.
  m.addFormOpen = true;
  assert.deepEqual([m.addErrorProverShown, m.addFormProverShown], [false, true]);
  m.addFormOpen = false;
  m.pendingCreate = { name: 'Orbit Postcards', step: 'upload', config: null };
  assert.equal(m.addErrorProverShown, false);
  m.pendingCreate = null;
  m.addBusy = true;
  assert.equal(m.addErrorProverShown, false);
  m.addBusy = false;
  m.addError = '';
  assert.equal(m.addErrorProverShown, false);
  m.addError = ColUi.CREATE_NOT_STARTED_LINE;
  // Ready: no line, Try again on.
  installThere(h, true);
  assert.deepEqual([m.addProverWaiting, m.addErrorProverShown], [false, false]);

  // Right under that Try again: the line naming it, Install and Update, and the install's words.
  const top = ADD_CARD.slice(ADD_CARD.indexOf('visible: root.addError !== "" && !root.addShownAtForm'), ADD_CARD.indexOf('visible: root.addFormOpen || root.addBusy'));
  assert.ok(top.includes('text: ColUi.proverWaitLine("add", root.proverInstallConfigured, root.helperOutdated, "Try again")'));
  assert.equal((top.match(/onPressed: root\.startInstallProver\(\)/g) || []).length, 2);
  assert.ok(top.includes('visible: root.addErrorProverShown && root.proverInstallConfigured && !root.helperOutdated'));
  assert.ok(top.includes('visible: root.addErrorProverShown && root.proverInstallConfigured && root.helperOutdated'));
  assert.ok(top.includes('visible: root.addErrorProverShown && root.installLine !== ""'));
  assert.ok(top.indexOf('label: "Try again"') < top.indexOf('root.addErrorProverShown'), 'under the Try again row');
  assert.ok(MAIN_QML.includes('readonly property bool addErrorProverShown: addFormProverShown && !addFormOpen && addError !== ""\n'));
});

test('0.8.0 review: the claim refusal above the list says why its Try again waits when the list does not', () => {
  const { list, state } = listed();
  const h = loadMain({ ...NO_PROVER, roomEntered: true });
  const m = h.main;
  // The list could not be loaded: no Claim button shows, so the list has no line.
  m.refreshCollections(null);
  h.take('collections_list').reply({ ok: false });
  h.take('collections_state').reply(state);
  while (h.waiting('status') > 0) h.take('status').reply(proverStatus(false));
  m.colClaimRefused = true;
  m.colClaimError = HELD_CHECK_FAILED;
  m.colClaimLastItem = { config: list.collections[1].config, name: 'Midnight Relay' };
  assert.deepEqual([m.colClaimInList, m.claimProverShown, m.colClaimRetryWaits], [false, false, true]);
  assert.equal(m.claimBannerProverShown, true);
  // Pressed anyway: nothing starts; the tools' state is read again.
  m.startCollectionClaim(m.colClaimLastItem);
  assert.equal(h.waiting('start'), 0);
  assert.equal(h.waiting('status'), 1);
  h.take('status').reply(proverStatus(false));
  m.colClaimRefused = true;
  m.colClaimError = HELD_CHECK_FAILED;
  // Its claim was already sent: Try again follows it, so no line.
  m.colSentClaims = [{ config: list.collections[1].config, job_id: 'col-claim-sent' }];
  assert.deepEqual([m.colClaimRetryWaits, m.claimBannerProverShown], [false, false]);
  m.colSentClaims = [];
  // A Claim in the list: the list's own line says it, once.
  answerRefreshed(h, list, state);
  while (h.waiting('status') > 0) h.take('status').reply(proverStatus(false));
  m.colClaimConfig = '';
  assert.deepEqual([m.claimProverShown, m.claimBannerProverShown], [true, false]);
  // Ready: no line.
  installThere(h, true);
  assert.deepEqual([m.colClaimRetryWaits, m.claimBannerProverShown], [false, false]);

  const banner = MAIN_QML.slice(MAIN_QML.indexOf('id: faucetRefusedCol'), MAIN_QML.indexOf('// Claim progress or confirmation line'));
  assert.ok(banner.includes('enabledNow: !root.colClaimBusy && !root.addBusy && !root.colClaimRetryWaits'));
  assert.ok(banner.includes('text: ColUi.proverWaitLine("claim", root.proverInstallConfigured, root.helperOutdated, "Try again")'));
  assert.equal((banner.match(/onPressed: root\.startInstallProver\(\)/g) || []).length, 2);
  assert.ok(banner.includes('visible: root.claimBannerProverShown && root.installLine !== ""'));
  assert.ok(banner.indexOf('label: "Try again"') < banner.indexOf('visible: root.claimBannerProverShown'), 'under Try again');
});

test('0.8.0 review: a claim a status read finds on chain (after a reopen) says so once, in its row', () => {
  const failedJob = (config) => ({ id: 'col-claim-sent', op: 'collection_claim', state: 'failed', step: 'failed', words: REVERTED, error: REVERTED,
    result: { config, name: 'Midnight Relay', holding: 'H' } });
  // The first status read checks the waiting claim: in a block with no copy. Its words show in its
  // row, and its Claim then waits for the proving tools like any new claim.
  const { h, m, relay } = sentMain();
  m.refreshCoreStatus(null);
  h.take('status').reply({ ...proverStatus(false), active_job: failedJob(relay.config) });
  assert.deepEqual([m.colClaimConfig, m.colClaimError, m.colClaimRefused, m.colClaimInList], [relay.config, REVERTED, true, true]);
  assert.equal(m.colClaimLastItem.config, relay.config);
  assert.deepEqual(m.colSentClaims, []);
  assert.equal(ColUi.claimWaitsForProver(relay, m.colProverWaiting, m.colSentClaims), true);
  assert.equal(m.claimProverShown, true);
  assert.equal(h.waiting('start'), 0);
  // Dismissed, it stays gone: the next status reads (which don't name it again, or even if one
  // did) leave it gone.
  m.colClaimRefused = false; m.colClaimError = '';
  for (const job of [null, failedJob(relay.config)]) {
    m.refreshCoreStatus(null);
    h.take('status').reply({ ...proverStatus(false), active_job: job });
    assert.deepEqual([m.colClaimError, m.colClaimRefused], ['', false]);
  }
  // Landed instead: its line shows and the list is read again (the core recorded the copy).
  const l = sentMain();
  l.m.refreshCoreStatus(null);
  l.h.take('status').reply({ ...proverStatus(false), active_job: { id: 'col-claim-sent', op: 'collection_claim', state: 'done', words: 'You hold copy #2 of Midnight Relay.', result: { config: l.relay.config } } });
  assert.deepEqual([l.m.colClaimLine, l.m.colClaimError], ['You hold copy #2 of Midnight Relay.', '']);
  assert.equal(l.h.waiting('collections_list'), 1);
  l.m.refreshCoreStatus(null);
  l.h.take('status').reply({ ...proverStatus(false), active_job: { id: 'col-claim-sent', op: 'collection_claim', state: 'done', words: 'x', result: { config: l.relay.config } } });
  assert.equal(l.h.waiting('collections_list'), 1, 'one list read, not a loop');
  // While a claim is followed it says its own result; other jobs, or one still waiting, change nothing.
  const b = sentMain();
  b.m.startCollectionClaim(b.relay);
  b.m.refreshCoreStatus(null);
  b.h.take('status').reply({ ...proverStatus(false), active_job: failedJob(b.relay.config) });
  assert.deepEqual([b.m.colClaimLine, b.m.colClaimError, b.m.colClaimBusy], [ColUi.SENT_CLAIM_CHECK_LINE, '', true]);
  for (const job of [{ id: 'enter-1', op: 'enter', state: 'done', words: 'x', result: {} },
    { ...failedJob(relay.config), state: 'not_seen_yet' }, { ...failedJob(''), result: {} }]) {
    const o = sentMain();
    o.m.refreshCoreStatus(null);
    o.h.take('status').reply({ ...proverStatus(false), active_job: job });
    assert.deepEqual([o.m.colClaimLine, o.m.colClaimError, o.m.colSentClaims.length], ['', '', 1], JSON.stringify(job));
  }
});

test('0.9: a first claim gets its row the moment it is verified, kept through older claims lists', () => {
  const f = finMain();
  const G = FIN_QUOTE.game_id.toLowerCase();
  // The claims list read when the sheet opened knew nothing of this game.
  f.m.refreshFinisherClaims();
  const early = f.h.take('finisher', 'claims');
  openSheet(f);
  startClaim(f);
  f.m.pollFinisherJob();
  f.h.take('job').reply({ ok: true, state: 'done', words: 'Verified. Your Finisher NFT #2 is on its way.',
    result: { state: 'verified', number: 2, replay_cid: 'zrun', answer: { ok: true, state: 'verified', message: 'Verified.', replay_cid: 'zrun', number: '2' } } });
  assert.equal(f.m.finClaimsShown.length, 1, 'its row shows at once');
  const row = FinUi.claimRow(f.m.finClaimsShown[0]);
  assert.deepEqual([row.gameId, row.title, row.onItsWay], [G, 'Gauntlet Run', true]);
  assert.match(row.line, /Finisher NFT #2 is on its way/);
  // The list asked before the claim existed answers late: the row stays.
  early.reply({ ok: true, claims: [] });
  assert.equal(f.m.finClaimsShown.length, 1, 'an older list never takes the row away');
  // The list asked at once on the change: the core's own row (with the referee's note) replaces it.
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [{ game_id: G, title: 'Gauntlet Run', state: 'verified', number: 2,
    message: 'Verified.', note: 'You finished Gauntlet Run: your Finisher NFT is being printed on chain.' }] });
  assert.equal(FinUi.claimRow(f.m.finClaimsShown[0]).line, 'You finished Gauntlet Run: your Finisher NFT is being printed on chain.');
  // Past CLAIM_HOLD_MS the core's list decides alone.
  f.h.clock.now += FinUi.CLAIM_HOLD_MS + 1;
  f.m.takeFinisherClaims([]);
  assert.equal(f.m.finClaimsShown.length, 0);
});

test('0.9: a state change seen by the watch asks for the claims list at once', () => {
  const f = finMain();
  const A = 'fe1ceb2d5b6231c208f69ac7aabaf102';
  f.m.takeFinisherClaims([{ game_id: A, title: 'Gauntlet Run', state: 'verified', number: 2 }]);
  f.m.watchFinisherCopy();
  f.h.take('finisher', 'status').reply({ ok: true, claim: { game_id: A, title: 'Gauntlet Run', state: 'sent', number: 2 } });
  assert.equal(f.h.waiting('finisher'), 1, 'claims asked');
  // An older list (still "verified") doesn't move the row back.
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [{ game_id: A, title: 'Gauntlet Run', state: 'verified', number: 2 }] });
  assert.equal(f.m.finClaims[0].state, 'sent');
  // The same state again: no extra list.
  f.m.watchFinisherCopy();
  f.h.take('finisher', 'status').reply({ ok: true, claim: { game_id: A, title: 'Gauntlet Run', state: 'sent', number: 2 } });
  assert.equal(f.h.waiting('finisher'), 0);
});

test('0.9: upsertClaim and mergeClaims', () => {
  const A = 'aa';
  const added = FinUi.upsertClaim([], A, { state: 'verified', number: 3 }, { title: 'Santa Run', completion: true });
  assert.deepEqual([added[0].game_id, added[0].title, added[0].completion, added[0].state], [A, 'Santa Run', true, 'verified']);
  assert.deepEqual(FinUi.upsertClaim([], '', { state: 'verified' }), []);
  const patched = FinUi.upsertClaim([{ game_id: A, title: 'Santa Run', state: '', note: 'x' }], A, { state: 'sent' });
  assert.deepEqual([patched.length, patched[0].state, patched[0].note], [1, 'sent', 'x']);
  const held = { [A]: true };
  assert.equal(FinUi.mergeClaims(added, [], held).length, 1);
  assert.equal(FinUi.mergeClaims(added, [], {}).length, 0, 'not held: the list decides');
  assert.equal(FinUi.mergeClaims(added, [{ game_id: A, state: 'landed' }], held)[0].state, 'landed', 'a later state wins');
  assert.equal(FinUi.mergeClaims([{ game_id: A, state: '' }], [], held).length, 0, 'only accepted claims are kept');
  assert.equal(FinUi.claimStateChanged(added, { game_id: A, state: 'verified' }), false);
  assert.equal(FinUi.claimStateChanged(added, { game_id: A, state: 'sent' }), true);
  assert.equal(FinUi.claimStateChanged([], { game_id: A, state: 'verified' }), true);
});

test('0.9: the sheet shows one line for a claim on its way: the referee\'s newer note replaces "Verified"', () => {
  const f = finMain();
  const G = FIN_QUOTE.game_id.toLowerCase();
  openSheet(f);
  startClaim(f);
  f.m.pollFinisherJob();
  const verified = 'Verified. Your Completion NFT is on its way: see Logos Pioneers → Collections.';
  f.h.take('job').reply({ ok: true, state: 'done', words: verified,
    result: { state: 'verified', number: 0, replay_cid: 'zrun', answer: { ok: true, state: 'verified', message: verified, replay_cid: 'zrun', number: '' } } });
  assert.equal(f.m.finIntent.line, verified);
  f.h.take('finisher', 'claims').reply({ ok: true, claims: [] });
  const printing = 'You finished Santa Run: your Completion NFT is being printed on chain.';
  f.m.watchFinisherCopy();
  f.h.take('finisher', 'status').reply({ ok: true, claim: { game_id: G, state: 'sent', message: verified, note: printing } });
  assert.equal(f.m.finIntent.line, printing, 'one line, the newer state');
  assert.equal(FinUi.onItsWayLine({ message: verified, note: '' }), verified);
  assert.equal(FinUi.onItsWayLine({ state: 'verified', number: 3 }), 'Verified. Finisher NFT #3 is on its way.');
});

test('0.9: the game claim sheet says "about X (at most Y)" from the core 0.7.0 quote\'s likely costs', () => {
  // The core's names (jobs.rs): flat keys in `costs`, beside the caps.
  assert.deepEqual(FinUi.QUOTE_LIKELY, { object: 'costs', prefix: 'likely_', cap: 'at_most' });
  const jobs = readFileSync(new URL('../basecamp/core/rust-lib/core/src/jobs.rs', import.meta.url), 'utf8');
  for (const k of ['likely_storage', 'likely_holding', 'likely_total', 'at_most']) assert.ok(jobs.includes(`"${k}":`), k);
  // A quote without them (a core before 0.7.0): the caps alone, as in 0.8.2.
  const now = FinUi.sheetModel(FIN_QUOTE);
  assert.deepEqual(now.lines.map((l) => l.value), ['about 3,100,000 LEZ to store it (4,000 bytes)', 'about 2,000,000 LEZ to open it', 'about 5,100,000 LEZ']);
  assert.equal(now.likelyTotal, -1);
  const costs = { ...FIN_QUOTE.costs, at_most: '5100000', likely_storage: '1200000', likely_holding: '340000', likely_total: '1540000',
    base_fee_exec: 8, base_fee_stor: 8 };
  const m = FinUi.sheetModel({ ...FIN_QUOTE, costs });
  assert.deepEqual(m.lines.map((l) => l.value), [
    'about 1,200,000 LEZ (at most 3,100,000 LEZ) to store its 4,000 bytes',
    'about 340,000 LEZ (at most 2,000,000 LEZ) to open it',
    'about 1,540,000 LEZ (at most 5,100,000 LEZ)',
  ]);
  assert.equal(m.likelyTotal, 1540000);
  assert.equal(m.total, 5100000, 'enough or not is still judged on the cap');
  // The fees couldn't be read: the likely fields are null, and the sheet says today's line.
  const unread = { ...FIN_QUOTE.costs, at_most: '5100000', likely_storage: null, likely_holding: null, likely_total: null,
    base_fee_exec: null, base_fee_stor: null };
  assert.deepEqual(FinUi.sheetModel({ ...FIN_QUOTE, costs: unread }).lines.map((l) => l.value), now.lines.map((l) => l.value));
  assert.equal(FinUi.likelyCost({ costs: { likely_total: 'x' } }, 'total'), -1);
  assert.equal(FinUi.likelyCost({ costs: { likely_total: '-3' } }, 'total'), -1);
  assert.equal(FinUi.costWords(-1, '7'), 'about 7 LEZ');
});

test('0.9: the Room header stays inside the card at 390 px: the count goes under the title, Refresh keeps its size', () => {
  const at = MAIN_QML.indexOf('id: roomHead');
  const head = MAIN_QML.slice(at, MAIN_QML.indexOf('id: refreshMouse', at));
  assert.ok(at > MAIN_QML.indexOf('id: roomCol') && !head.includes('RowLayout'), 'the header is one grid, not the old row');
  assert.match(head, /columns: 4\n/);
  assert.match(head, /id: roomTitle\s+Layout\.row: 0\s+Layout\.column: 0\s/);
  assert.match(head, /id: roomCount\s+Layout\.row: roomHead\.narrow \? 1 : 0\s+Layout\.column: roomHead\.narrow \? 0 : 1\s+Layout\.columnSpan: roomHead\.narrow \? 4 : 1\s/);
  assert.match(head, /Item \{\s+Layout\.row: 0\s+Layout\.column: 2\s+Layout\.fillWidth: true\s+\}/);
  // Refresh stays top right at its own size: it is a touch target. Under the count (0.10.5) only
  // where the title and Refresh don't fit side by side.
  const btn = head.slice(head.indexOf('id: roomRefreshBtn'), head.indexOf('id: refreshLabel'));
  assert.match(btn, /Layout\.row: roomHead\.tight \? 2 : 0\s+Layout\.column: roomHead\.tight \? 0 : 3\s/);
  assert.match(head, /readonly property bool tight: roomCol\.width < roomTitle\.implicitWidth \+ roomRefreshBtn\.implicitWidth \+ 3 \* columnSpacing\n/);
  assert.match(btn, /implicitWidth: refreshLabel\.implicitWidth \+ 18\s+implicitHeight: refreshLabel\.implicitHeight \+ 10\s/);
  assert.doesNotMatch(btn, /Layout\.(fillWidth|preferredWidth|maximumWidth)/);
  // narrow is measured from the three items, not a fixed width: FULL and SYNCING fit at 390.
  const expr = /readonly property bool narrow: (.*)/.exec(head)[1];
  const isNarrow = new Function('roomCol', 'roomTitle', 'roomCount', 'roomRefreshBtn', 'columnSpacing', `return ${expr}`);
  const gap = Number(/columnSpacing: (\d+)/.exec(head)[1]);
  // Implicit widths from offscreen Qt 6.9.2 renders of the Room card (stub state topup-arrived): the room
  // column is 284 px wide in a 390 px window, 552 at 700 and 644 at 1000 or more.
  const title = 120.2;
  const counts = { '31 / 10,000': 93.4, 'FULL · 10,000 / 10,000': 172.8 };
  const buttons = { '[ REFRESH ]': 97.4, '[ SYNCING… ]': 104.6 };
  for (const [countText, count] of Object.entries(counts)) {
    for (const [btnText, button] of Object.entries(buttons)) {
      const narrow = (w) => isNarrow({ width: w }, { implicitWidth: title }, { implicitWidth: count }, { implicitWidth: button }, gap);
      const what = `${countText} with ${btnText}`;
      assert.equal(narrow(284), true, `${what}: two lines at 390`);
      assert.equal(narrow(552), false, `${what}: one line at 700`);
      assert.equal(narrow(644), false, `${what}: one line at 1000`);
      for (let w = 284; w <= 644; w++) {
        // One line: title, count, spacer, Refresh and their three gaps. Two: title, the empty
        // column's gap, spacer, Refresh; the count alone under them.
        const fits = narrow(w) ? title + 3 * gap + button <= w && count <= w : title + count + button + 3 * gap <= w;
        assert.ok(fits, `${what} fits at ${w}`);
      }
    }
  }
});

// ── A game copy's "Printed in block N" (0.9.0: the core finds it in the background) ──

const BLOCK_WAITS = { config: 'Cfg9', definition: 'Def9', holding: 'Hold9', copy_number: 1, tx: '', block: 0, block_pending: true };
const BLOCK_IN = { ...BLOCK_WAITS, block: 31637, block_pending: false };

test('0.9: after a game claim lands, the held copies are listed again, quietly, until its block shows', () => {
  const h = loadMain({ stubMode: '' });
  const m = h.main;
  m.checkFinisherNow('darts');
  h.take('finisher', 'status').reply({ ok: true, claim: { game_id: 'darts', state: 'landed', message: 'Landed.' } });
  assert.equal(h.waiting('collections_list'), 1, 'the landing lists the copies');
  // That list is on its way: a tick decides nothing and reads nothing.
  m.pollHeldBlocks();
  assert.equal(h.waiting('collections_state'), 0);
  answerRefresh(h, { ok: true, collections: [] }, { ok: true, copies: [BLOCK_WAITS] });
  assert.equal(m.blockPollSinceMs, h.clock.now, 'the list shows it waiting: started');
  assert.equal(ColUi.copyView(m.heldCopies[0]).blockLine, '');
  // A tick: one held-copies read, no list read.
  h.clock.now += 15000;
  m.pollHeldBlocks();
  assert.equal(h.waiting('collections_state'), 1);
  assert.equal(h.waiting('collections_list'), 0);
  m.pollHeldBlocks();
  assert.equal(h.waiting('collections_state'), 1, 'one read at a time');
  h.take('collections_state').reply({ ok: true, copies: [BLOCK_IN] });
  assert.equal(ColUi.copyView(m.heldCopies[0]).blockLine, 'Printed in block 31,637');
  assert.equal(m.collectionsError, '');
  // No copy waits: the next tick stops, with no read.
  h.clock.now += 15000;
  m.pollHeldBlocks();
  assert.equal(m.blockPollSinceMs, 0);
  assert.equal(h.waiting('collections_state'), 0);
});

test('0.9: the held copies are asked for at most 3 minutes after the list, and a failed read says nothing', () => {
  const h = loadMain({ stubMode: '' });
  const m = h.main;
  m.refreshCollections(null);
  answerRefresh(h, { ok: true, collections: [] }, { ok: true, copies: [BLOCK_WAITS] });
  const t0 = h.clock.now;
  assert.equal(m.blockPollSinceMs, t0);
  let reads = 0;
  for (let t = ColUi.BLOCK_POLL_MS; t < 10 * 60 * 1000; t += ColUi.BLOCK_POLL_MS) {
    h.clock.now = t0 + t;
    m.pollHeldBlocks();
    if (h.waiting('collections_state') === 0) break;
    reads += 1;
    // The quiet reads still show it waiting (or time out): they never move the 3 minutes.
    h.take('collections_state').reply(reads % 3 === 0 ? '{"error":"timeout"}' : { ok: true, copies: [BLOCK_WAITS] });
    assert.equal(m.blockPollSinceMs, t0);
  }
  assert.equal(reads, 11, 'every 15 s until 3 minutes after the list');
  assert.equal(m.blockPollSinceMs, 0);
  assert.equal(h.clock.now - t0, ColUi.BLOCK_POLL_FOR_MS);
  assert.equal(m.collectionsError, '');
  assert.equal(m.heldCopiesReading, false);
  // Refresh later, still waiting: 3 minutes more.
  m.refreshCollections(null);
  answerRefresh(h, { ok: true, collections: [] }, { ok: true, copies: [BLOCK_WAITS] });
  assert.equal(m.blockPollSinceMs, h.clock.now);
});

test('0.9: Collections opening starts it only while a copy waits, and an item view of a waiting copy asks once', () => {
  const kept = { ...BLOCK_IN, holding: 'Hold8' };
  const h = loadMain({ stubMode: '' });
  const m = h.main;
  m.switchTab('collections');
  answerRefresh(h, { ok: true, collections: [] }, { ok: true, copies: [kept] });
  assert.equal(m.blockPollSinceMs, 0, 'no copy waits');
  m.switchTab('pioneer');
  m.switchTab('collections');
  answerRefresh(h, { ok: true, collections: [] }, { ok: true, copies: [BLOCK_WAITS, kept] });
  assert.equal(m.blockPollSinceMs, h.clock.now);
  m.openCopyView('Hold8', 'copies');
  assert.equal(h.waiting('collections_state'), 0, 'its block is in');
  m.closeCopyView();
  m.openCopyView('Hold9', 'copies');
  assert.equal(h.waiting('collections_state'), 1);
  assert.equal(h.waiting('collections_list'), 0);
  h.take('collections_state').reply({ ok: true, copies: [BLOCK_IN, kept] });
  assert.equal(m.copyViewModel.blockLine, 'Printed in block 31,637');
  // The timer runs only while it is asked for, in the real app (not a stub screen).
  const timer = MAIN_QML.slice(MAIN_QML.indexOf('id: blockPollTimer'), MAIN_QML.indexOf('id: progressTickTimer'));
  assert.match(timer, /interval: ColUi\.blockPollEvery\(root\.heldCopies\)\s+repeat: true\s+running: root\.stubMode === "" && root\.blockPollSinceMs > 0\s+onTriggered: root\.pollHeldBlocks\(\)/);
});

// 0.10.7: the first payment from Names Wallet. Right after sharing an account Names goes back to
// Pioneers, on top of the payment page that opened meanwhile, so Pioneers brings Names forward again.
function payFromNamesWith(stateAtCheck, stateLater) {
  const src = readFileSync(new URL("../basecamp/qml/Main.qml", import.meta.url), "utf8")
  const from = src.indexOf("    function payFromNames(account, amount, tell) {")
  const body = src.slice(from, src.indexOf("\n    }\n", from) + 7)
  const forward = [], timers = [], said = []
  const watcher = { request: { state: "pending" }, withdraw() {} }
  const wallet = {
    current: { app: "names_ui" },
    check(_o, cb) { cb({ state: stateAtCheck }) },
    connect(_w, _o, h) { h.waiting({ state: "pending" }); h.done({ state: "approved" }) },
    proposeTransfer(_a, _n, _t, h) { h.sent(watcher.request, watcher) },
  }
  const root = { bringForward: (a) => forward.push(a), runLater: (f, ms) => timers.push([f, ms]), callModule() {} }
  const SDK = { create: () => wallet, requestLine: (r, t) => t + " " + r.state }
  const Ui = { CANDIDATE_WALLETS: [], NAMES_MODULE: "names", stripAccountPrefix: (a) => a }
  new Function("root", "SDK", "Ui", "MintUi", "let namesPayer = null, namesPayment = null;\n" + body + "\nreturn payFromNames")(root, SDK, Ui, { namesWords: (w) => w })("abc", 5, (w, s) => said.push([w, s]))
  watcher.request.state = stateLater
  timers.forEach(([f]) => f())
  return { forward, timers, said }
}

test("a first payment from Names Wallet brings Names forward again once it went back", () => {
  const first = payFromNamesWith("disconnected", "pending")
  assert.deepEqual(first.forward, ["names_ui"])
  assert.ok(first.timers[0][1] > 700, "after Names went back (0.7 s)")
  assert.deepEqual(payFromNamesWith("disconnected", "rejected").forward, [], "answered already: nobody is moved")
  assert.deepEqual(payFromNamesWith("connected", "pending").forward, [], "connected before: Names stays in front by itself")
})

test("test LEZ sent to another account leaves this wallet's own claim open (0.10.8)", () => {
  const own = "00" + "ab".repeat(32), addr = "5Vduukb2wW6ckNSvXmgApg9rmPJCRgU6UrnEAo99V2x2", other = "57z8PukAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
  const claim = (to) => {
    const h = loadMain({ faucetUrl: "https://lez.itsremi.app/faucet/pioneers", builtinPublicInitialKey: own, builtinPublicAccount: addr, faucetFieldAddress: to })
    h.main.requestTestLez(); h.take("faucet").reply({ ok: true, amount: "25000000" })
    return h.main
  }
  const sent = claim(other)
  assert.equal(sent.coreFaucetClaimed, false)
  assert.equal(sent.faucetState, "arrived")
  assert.equal(sent.faucetLine, "Sent to 57z8Pu…AAAAAA. It gets there in about a minute.")
  for (const to of [own, addr, "Public/" + addr]) {
    const mine = claim(to)
    assert.equal(mine.coreFaucetClaimed, true, to)
    assert.equal(mine.faucetState, "waiting")
  }
})

test("a refused game claim still gets the page under it its list of collections (0.10.8)", () => {
  const h = loadMain({ stubMode: "" })
  h.main.finisherIntentArrived("r1", {}, "lns_browser")
  h.take("finisher").reply({ ok: true, claims: [] })
  h.take("collections_list")
  assert.match(MAIN_QML, /visible: root\.collectionsLoaded && [^\n]*mergedCollections\.length === 0\n[^\n]*\n\s*text: ColUi\.EMPTY_COLLECTIONS_LINE/)
})
