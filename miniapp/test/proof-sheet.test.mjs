// SPDX-License-Identifier: MIT OR Apache-2.0
// 0.9 (LP-0001 T4): the sheet for other apps' membership proof requests, and Get a top-up.
// The words and the core adapter in pioneers_ui.mjs, then Main.qml's own sheet functions run in
// node with a fake core (main-qml-harness.mjs): poll, Approve, Not now, progress, Back, expiry.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as Ui from '../basecamp/qml/pioneers_ui.mjs';
import { loadMain } from './main-qml-harness.mjs';

const NOW = 1_800_000_000_000;
const COL = 'BbxXG4eshE44L9CyyRfvGp9Cf8RucgEMoaNBWgDJk4mb';
const NFT = 'DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w';
const OTHER_COL = '9XuNhcevJC8jh14aaHavtwVJPfGCKdWdpu62m5DEqE6b';
const env = (v) => JSON.stringify({ success: true, value: v, error: null });
const envErr = (e) => JSON.stringify({ success: false, value: null, error: e });

function pending(id, app, o = {}) {
  return {
    id, app, kind: o.kind || 'membership_proof', state: o.state || 'pending',
    created: o.created || NOW - 60_000, expires: o.expires || NOW + 540_000, summary: 'Open the lounge',
    sheet: { title: 'Prove you hold a Logos Pioneers NFT', app, mode: o.mode || 'offchain', program: NFT,
      collection: o.collection || COL, purpose: o.purpose === undefined ? "Open the members' lounge" : o.purpose,
      what_becomes_public: ['A pass showing you hold an NFT of collection ' + COL, 'A proof slot on chain'],
      ...(o.ttl ? { ttl: o.ttl } : {}) },
  };
}

const ctx = {
  collection: COL, program: NFT, publicBalance: '3500000', privateBalance: '9500000', pendingPrivate: '0',
  balancesKnown: true, proverReady: true, holdsNftKnown: true, holdsNft: true, nowMs: NOW,
};

// ── The adapter ──

test('adapter: every sheet call is in PROOF_SHEET_API, with text arguments; the top-up placeholder is marked', () => {
  assert.deepEqual(Object.keys(Ui.PROOF_SHEET_API).sort(), ['approve', 'pending', 'progress', 'reject', 'topup']);
  assert.deepEqual(Ui.proofSheetCall('pending'), { module: 'logos_pioneers_core', method: 'pending_requests', args: [] });
  assert.deepEqual(Ui.proofSheetCall('approve', 'r1'), { module: 'logos_pioneers_core', method: 'approve_request', args: ['r1', ''] });
  assert.deepEqual(Ui.proofSheetCall('reject', 'r1').args, ['r1']);
  assert.deepEqual(Ui.proofSheetCall('progress', 7).args, ['7']);
  assert.deepEqual(Ui.proofSheetCall('topup').args, []);
  assert.equal(Ui.proofSheetCall('nope'), null);
  for (const name of Object.keys(Ui.PROOF_SHEET_API)) {
    for (const a of Ui.proofSheetCall(name, 'x').args) assert.equal(typeof a, 'string');
  }
  // In the core's lidl today: pending, approve, reject, progress (membership_proof_status). Not yet:
  // topup (a placeholder name until the 0.9 core has it).
  const lidl = readFileSync(new URL('../basecamp/core/lidl/logos_pioneers_core.lidl', import.meta.url), 'utf8');
  for (const [name, c] of Object.entries(Ui.PROOF_SHEET_API)) {
    assert.equal(lidl.includes(`method ${c.method}(`), c.live, `${name}: live must say whether the lidl has ${c.method}`);
  }
  assert.equal(Ui.proofSheetCallable('pending', false), true);
  assert.equal(Ui.PROOF_SHEET_API.progress.method, 'membership_proof_status');
  assert.equal(Ui.proofSheetCallable('topup', false), false);
  assert.equal(Ui.proofSheetCallable('topup', true), true);
  assert.equal(Ui.proofSheetCallable('nope', true), false);
});

test('readProofRequests: only off-chain proofs from other apps, still waiting, oldest first', () => {
  const list = [
    pending('own', 'logos_pioneers', { mode: 'onchain' }),
    pending('own2', 'logos_pioneers'),
    pending('chain', 'other_ui', { mode: 'onchain' }),
    { ...pending('acc', 'other_ui'), kind: 'connect' },
    pending('late', 'quiz_ui', { created: NOW - 1000 }),
    pending('early', 'my_club_ui', { created: NOW - 90_000, purpose: 'Line\none\u0007' }),
    pending('gone', 'my_club_ui', { expires: NOW - 1 }),
    pending('bad', 'my club; rm'),
    pending('done', 'my_club_ui', { state: 'running' }),
  ];
  const r = Ui.readProofRequests(env(list), NOW, 'logos_pioneers');
  assert.equal(r.ok, true);
  assert.deepEqual(r.items.map((i) => i.id), ['early', 'late']);
  assert.equal(r.items[0].app, 'my_club_ui');
  assert.equal(r.items[0].purpose, 'Line one');
  assert.equal(r.items[0].collection, COL);
  assert.equal(Ui.hasProofRequest(r.items, 'late'), true);
  assert.equal(Ui.hasProofRequest(r.items, 'own'), false);
  // A refused or unreadable read changes nothing.
  assert.equal(Ui.readProofRequests(envErr('only the Logos Pioneers app can do this'), NOW).ok, false);
  assert.equal(Ui.readProofRequests('', NOW).ok, false);
  assert.equal(Ui.readProofRequests(JSON.stringify(JSON.stringify({ success: true, value: [pending('a', 'x_ui')] })), NOW).items.length, 1);
});

// ── The sheet's words ──

function allText(m) {
  return [m.title, m.askedBy, m.askedByNote, m.collection, m.purpose, m.learns, ...m.publicList, ...m.hiddenList,
    m.cost, m.have, m.time, m.replace, m.endsLine, m.blocker].join('\n');
}

test('sheet: says who asks, the collection, why, what becomes public, what stays hidden, cost and time', () => {
  const req = Ui.readProofRequests(env([pending('r1', 'my_club_ui')]), NOW).items[0];
  const m = Ui.proofSheetModel(req, ctx);
  assert.equal(m.title, 'my_club_ui asks you to prove you hold a Logos Pioneers NFT');
  assert.equal(m.askedBy, 'my_club_ui · Not in the Registry');
  assert.match(m.askedByNote, /as Basecamp reports it/);
  assert.match(m.collection, /^Logos Pioneers · BbxXG4…/);
  assert.equal(m.purpose, "Open the members' lounge");
  assert.match(m.learns, /hold a Logos Pioneers NFT/);
  assert.match(m.publicList.join(' '), /short-lived pass/);
  assert.match(m.publicList.join(' '), /pass number is the same each time you prove with this NFT/);
  assert.match(m.publicList.join(' '), /two apps .* can tell the same holding proved to both/);
  assert.deepEqual(m.hiddenList, ['Which NFT you hold', 'Which account holds it', 'Your balances']);
  assert.match(m.cost, /About 4,600,000 LEZ/);
  assert.match(m.cost, /taken from this wallet's private account/);
  assert.doesNotMatch(m.cost, /move LEZ/);
  assert.equal(m.have, 'You have 13,000,000 test LEZ.');
  assert.match(m.time, /About 8 minutes on a Mac/);
  assert.match(m.replace, /replaces any pass you made before with this NFT/);
  assert.match(m.replace, /newer proof will replace this one/);
  assert.equal(m.endsLine, 'Waiting for your answer · this request ends in 9 minutes.');
  assert.equal(m.canApprove, true);
  assert.equal(m.blocker, '');
  // Never the core's own words (the collection is not public on chain; the pass is not new each time).
  const text = allText(m);
  assert.doesNotMatch(text, /fresh/i);
  assert.doesNotMatch(text, /NFT of collection/);
  // The collection is never listed as hidden.
  assert.doesNotMatch(m.hiddenList.join(' '), /collection/i);
  assert.equal(Ui.proofSheetModel(null, ctx), null);
});

test('sheet: a pass length when the request gives one; no reason given', () => {
  const req = Ui.readProofRequests(env([pending('r1', 'my_club_ui', { ttl: 21_600_000, purpose: '' })]), NOW).items[0];
  const m = Ui.proofSheetModel(req, ctx);
  assert.match(m.learns, /for 6 hours \(then the pass ends\)/);
  assert.equal(m.purpose, 'No reason given.');
});

test('sheet: blockers before Approve (another collection, no NFT, no proving tools, short of LEZ)', () => {
  const other = Ui.proofSheetModel(Ui.readProofRequests(env([pending('r', 'a_ui', { collection: OTHER_COL })]), NOW).items[0], ctx);
  assert.equal(other.canApprove, false);
  assert.equal(other.collectionOk, false);
  assert.match(other.collection, /^A collection this wallet can't prove · 9XuNhc…/);
  assert.match(other.blocker, /can only prove the Logos Pioneers collection.*Not now/);
  assert.equal(other.needsTopup, false);

  const req = Ui.readProofRequests(env([pending('r', 'a_ui')]), NOW).items[0];
  const noNft = Ui.proofSheetModel(req, { ...ctx, holdsNft: false });
  assert.equal(noNft.canApprove, false);
  assert.match(noNft.blocker, /holds no Logos Pioneers NFT yet. Claim one in Your Pioneer first, then ask again in a_ui/);
  // Not known yet (still reading the wallet): not a blocker.
  assert.equal(Ui.proofSheetModel(req, { ...ctx, holdsNft: false, holdsNftKnown: false }).canApprove, true);

  const noProver = Ui.proofSheetModel(req, { ...ctx, proverReady: false });
  assert.equal(noProver.canApprove, false);
  assert.equal(noProver.needsProver, true);
  assert.match(noProver.blocker, /Install proving tools, then Approve/);

  const short = Ui.proofSheetModel(req, { ...ctx, publicBalance: '2050000', privateBalance: '4900000' });
  assert.equal(short.canApprove, false);
  assert.equal(short.needsTopup, true);
  // Get a top-up is named only when its button can show (the core's top-up call is still a placeholder).
  assert.match(short.blocker, /Add test LEZ to this wallet, then Approve/);
  assert.match(Ui.proofSheetModel(req, { ...ctx, publicBalance: '2050000', privateBalance: '4900000', topupReady: true }).blocker,
    /Press Get a top-up, then Approve/);
  assert.equal(short.have, 'You have 6,950,000 test LEZ.');

  const shield = Ui.proofSheetModel(req, { ...ctx, publicBalance: '25000000', privateBalance: '0' });
  assert.equal(shield.canApprove, true);
  assert.match(shield.cost, /plus about 5,500,000 LEZ to move LEZ into it first/);

  const unknown = Ui.proofSheetModel(req, { ...ctx, balancesKnown: false, publicBalance: '0', privateBalance: '0' });
  assert.equal(unknown.canApprove, true);
  assert.equal(unknown.have, 'Reading your balance…');
});

test('sheet: the core\'s proving-tools check and the name Basecamp reported (0.9 core fields)', () => {
  const list = [
    { ...pending('a', 'my_club_ui'), check: 'needs_prover' },
    { ...pending('b', 'quiz_ui', { created: NOW }), sheet: { ...pending('b', 'quiz_ui').sheet, check: 'downloading_prover', caller: 'quiz_backend' } },
  ];
  const [a, b] = Ui.readProofRequests(env(list), NOW).items;
  assert.equal(a.check, 'needs_prover');
  const ma = Ui.proofSheetModel(a, ctx);
  assert.equal(ma.needsProver, true);
  assert.equal(ma.canApprove, false);
  const mb = Ui.proofSheetModel(b, ctx);
  assert.equal(mb.needsProver, false);
  assert.equal(mb.canApprove, false);
  assert.match(mb.blocker, /downloading its proving tools/);
  assert.equal(mb.askedBy, 'quiz_ui (Basecamp reports quiz_backend) · Not in the Registry');
  assert.equal(Ui.readApproveReply(envErr('PROVER_MISSING: x'), 'a').ended, true);
  assert.equal(Ui.readApproveReply(envErr('PROVER_MISSING: x'), 'a').code, 'PROVER_MISSING');
  // Another proof running: the request still waits (only PROOF_APPROVE_ENDS codes end it).
  const busy = Ui.readApproveReply(envErr('ACCOUNT_BUSY: A membership proof is already running. Wait for it to finish.'), 'a');
  assert.deepEqual([busy.ok, busy.ended === true, busy.gone], [false, false, false]);
  assert.match(busy.line, /Another proof is being made on this computer/);
});

test('proofFunding follows the core plan (9.5M reserve in private, else public moves the gap plus 5.5M)', () => {
  assert.equal(Ui.proofFunding('0', '9500000', '0'), 'enough');
  assert.equal(Ui.proofFunding('0', '9000000', '500000'), 'enough');
  assert.equal(Ui.proofFunding('15000000', '0', '0'), 'shield');
  assert.equal(Ui.proofFunding('14999999', '0', '0'), 'short');
  assert.equal(Ui.proofFunding('10000000', '5000000', '0'), 'shield');
  assert.equal(Ui.proofFunding('2050000', '4900000', '0'), 'short');
  assert.equal(Ui.canAffordProof('99999999999999999999999', '0', '0'), true);
  assert.equal(Ui.canAffordProof('', null, undefined), false);
});

test('approve replies: started, already running, gone, refused with plain words', () => {
  const ok = Ui.readApproveReply(env({ request: 'r', state: 'running', status: { state: 'checking' } }), 'my_club_ui');
  assert.equal(ok.ok, true);
  assert.equal(ok.status.state, 'checking');
  assert.equal(Ui.readApproveReply(envErr("Request is already 'running'."), 'a').started, true);
  const exp = Ui.readApproveReply(envErr("Request is already 'expired'."), 'my_club_ui');
  assert.equal(exp.gone, true);
  assert.match(exp.line, /nobody approved it within 10 minutes/);
  assert.match(Ui.readApproveReply(envErr("Request is already 'cancelled'."), 'my_club_ui').line, /withdrew its request/);
  assert.equal(Ui.readApproveReply(envErr('No such request.'), 'a').gone, true);
  // Today's core refuses off-chain proofs for other apps; the request still waits.
  const old = Ui.readApproveReply(envErr('Use an on-chain membership proof request for entering the Logos Pioneers room.'), 'my_club_ui');
  assert.equal(old.ok, false);
  assert.equal(old.gone, false);
  assert.match(old.line, /can't make proofs for other apps yet, so nothing was proved.*Not now to tell my_club_ui/);
  assert.match(Ui.readApproveReply(envErr('A membership proof is already running. Wait for it to finish; nothing new was sent.'), 'a').line, /Another proof is being made/);
  assert.match(Ui.readApproveReply(envErr("The proving tools aren't installed yet. Install them once before claiming or proving."), 'a').line, /Install proving tools/);
  assert.match(Ui.readApproveReply('', 'a').line, /didn't answer in time.*won't start twice/);
  assert.match(Ui.readApproveReply(envErr('weird'), 'a').line, /didn't start. Press Approve to try again/);
  assert.equal(Ui.readRejectReply(env({ state: 'rejected' }), 'my_club_ui').line, 'You said no. Nothing was proved, and my_club_ui has been told.');
  assert.equal(Ui.readRejectReply(envErr("Request is already 'expired'."), 'a').gone, true);
  assert.match(Ui.readRejectReply(envErr('x'), 'a').line, /Press Not now again/);
});

test('progress words: proving, the block, done, and each failure ends in what to do', () => {
  const p = (s) => Ui.proofSheetProgress(s, 'my_club_ui');
  assert.deepEqual(p({ state: 'checking' }), { phase: 'progress', line: 'Checking your wallet…', tone: '', detail: '' });
  assert.equal(p({ state: 'proving', elapsed_seconds: 20 }).line, 'Proving on this computer · about 8 min');
  assert.equal(p({ state: 'proving', elapsed_seconds: 190 }).line, 'Proving on this computer · 3 min of about 8');
  assert.equal(p({ state: 'proving', elapsed_seconds: 700 }).line, 'Proving on this computer · 11 min (it can take longer)');
  assert.equal(p({ state: 'sending' }).line, 'Sending the proof…');
  assert.equal(p({ state: 'waiting-for-block' }).line, 'Waiting for a block');
  assert.match(p({ state: 'waiting-for-block', sent: 'shield' }).line, /Moving LEZ into your private account/);
  assert.deepEqual(p({ state: 'ready', proof: {} }), { phase: 'done', line: 'Done. my_club_ui has its pass.', tone: 'good', detail: '' });
  const f = p({ state: 'failed', code: 'FEE_RESERVE', plain_message: 'Not enough\ntest LEZ' });
  assert.equal(f.phase, 'failed');
  assert.match(f.line, /Add test LEZ to this wallet, then try again in my_club_ui/);
  assert.match(Ui.proofSheetProgress({ state: 'failed', code: 'FEE_RESERVE' }, 'my_club_ui', true).line, /Press Get a top-up, then try again in my_club_ui/);
  assert.equal(f.detail, 'Not enough test LEZ');
  for (const code of ['PROVER_MISSING', 'NOT_A_MEMBER', 'UNSUPPORTED_COLLECTION', 'PROVER_OUT_OF_MEMORY', 'RPC_UNREACHABLE',
    'ACCOUNT_BUSY', 'PROOF_ON_ITS_WAY', 'OUT_OF_WINDOW', 'SOMETHING_NEW']) {
    const line = Ui.proofFailureLine(code, 'my_club_ui');
    assert.ok(line.length > 20 && /\.$/.test(line), code);
    assert.doesNotMatch(line, /fresh|undefined/);
  }
  assert.match(p({ state: 'expired' }).line, /within 10 minutes/);
  assert.match(p({ state: 'cancelled' }).line, /stopped the request/);
  const r = Ui.readProgressReply(env({ state: 'running', status: { state: 'proving', elapsed_seconds: 61 } }));
  assert.equal(r.ok, true);
  assert.equal(r.status.elapsed_seconds, 61);
  assert.equal(Ui.readProgressReply(env({ state: 'done' })).status.state, 'ready');
  assert.equal(Ui.readProgressReply('unknown method: membership_proof_status').missing, true);
  // Core 0.6.2 answers the owner this for another app's request: no read, so no progress.
  assert.equal(Ui.readProgressReply(envErr('No such membership proof request for this app.')).missing, true);
  assert.equal(Ui.readProgressReply(envErr('No such request.')).missing, false);
  assert.match(Ui.progressUnknownLine('my_club_ui'), /^Approved\..*my_club_ui shows how it goes\.$/);
});

test('request gone, more waiting, back', () => {
  assert.equal(Ui.requestGoneLine('my_club_ui', true), "my_club_ui's request ended: nobody approved it within 10 minutes. Nothing was proved.");
  assert.equal(Ui.requestGoneLine('my_club_ui', false), 'my_club_ui withdrew its request. Nothing was proved.');
  assert.equal(Ui.requestExpired({ expires: NOW }, NOW), true);
  assert.equal(Ui.requestExpired({ expires: NOW + 60_000 }, NOW), false);
  assert.equal(Ui.proofSheetMoreLine(0), '');
  assert.equal(Ui.proofSheetMoreLine(1), '1 more request is waiting after this one.');
  assert.equal(Ui.proofSheetMoreLine(3), '3 more requests are waiting after this one.');
  assert.equal(Ui.backLabel('my_club_ui'), 'Back to my_club_ui');
});

// ── Get a top-up ──

test('top-up: words for each refusal code, and for a top-up sent', () => {
  assert.match(Ui.topupRefusalLine('TOO_SOON', ''), /one a day\. Try again tomorrow\./);
  assert.match(Ui.topupRefusalLine('TOO_SOON', '2026-12-27 14:05 UTC'), /Try again after 2026-12-27 14:05 UTC\./);
  assert.match(Ui.topupRefusalLine('WINDOW_LIMIT', ''), /3 top-ups in the last 30 days/);
  assert.match(Ui.topupRefusalLine('NOT_A_PIONEER', ''), /only for accounts that got their first test LEZ from the Logos Pioneers faucet/);
  assert.match(Ui.topupRefusalLine('DAILY_LIMIT', ''), /all given out. Try again tomorrow/);
  assert.match(Ui.topupRefusalLine('PAUSED', ''), /paused for now/);
  assert.match(Ui.topupRefusalLine('BUSY', ''), /busy sending. Try again in a minute/);
  assert.match(Ui.topupRefusalLine('SEND_FAILED', ''), /couldn't send a top-up right now/);
  const sent = Ui.readTopupReply(JSON.stringify({ ok: true, amount: '20000000', tx: 'ab' }));
  assert.deepEqual([sent.ok, sent.line], [true, 'A top-up of 20,000,000 LEZ is on its way. It arrives in about a minute.']);
  assert.equal(Ui.readTopupReply(JSON.stringify({ ok: false, code: 'WINDOW_LIMIT', error: 'x', retry_after: '2027-01-12 09:00 UTC' })).line,
    "You've had 3 top-ups in the last 30 days, the most there is. Try again after 2027-01-12 09:00 UTC.");
  assert.equal(Ui.readTopupReply(envErr('TOO_SOON: This account had a top-up less than 24 hours ago.')).code, 'TOO_SOON');
  assert.equal(Ui.readTopupReply(JSON.stringify({ success: false, busy: true, error: 'busy' })).code, 'BUSY');
  assert.equal(Ui.readTopupReply(env({ ok: true, amount: '20000000' })).ok, true);
  assert.equal(Ui.readTopupReply('unknown method: faucet_topup').line, Ui.TOPUP_NOT_YET_LINE);
  assert.equal(Ui.readTopupReply(JSON.stringify({ ok: false, error: 'the faucet is busy sending', busy: true })).code, 'BUSY');
  assert.equal(Ui.topupOffered({ namesWallet: true, faucetClaimed: true }), false);
  assert.equal(Ui.topupOffered({ faucetClaimed: true }), true);
  assert.equal(Ui.topupOffered({ holdsNft: true }), true);
  assert.equal(Ui.topupOffered({}), false);
  assert.match(Ui.topupHintLine('2050000', '4900000', '0'), /^Not enough test LEZ for a membership proof/);
  assert.match(Ui.topupHintLine('0', '9500000', '0'), /^Enough test LEZ/);
});

// ── Main.qml's sheet functions, with a fake core ──

function app(extra = {}) {
  const launches = [];
  const h = loadMain({
    collectionId: COL, nftProgram: NFT, proverReady: true, holdsNft: true,
    publicBalance: '3500000', privateBalance: '9500000', pendingPrivateBalance: '0',
    coreSync: { known: true, fresh: true, running: false, seconds: 0, busy: false, error: '' },
    activeBridge: { request: (intent, payload, cb) => { launches.push({ intent, payload }); cb({ ok: true }); } },
    ...extra,
  });
  return { ...h, launches };
}

test('Main: a request from another app opens the sheet; its own room proof never does', () => {
  const { main, take } = app();
  main.pollProofRequests();
  // One read at a time.
  main.pollProofRequests();
  const c = take('pending_requests');
  assert.deepEqual(c.args, []);
  assert.throws(() => take('pending_requests'));
  c.reply(env([pending('own', 'logos_pioneers', { mode: 'onchain' }), pending('r1', 'my_club_ui'), pending('r2', 'quiz_ui', { created: NOW })]));
  assert.equal(main.sheetPhase, 'ask');
  assert.equal(main.sheetReq.id, 'r1');
  assert.equal(main.sheetMore, 1);
  assert.equal(main.proofSheet.title, 'my_club_ui asks you to prove you hold a Logos Pioneers NFT');
  assert.equal(main.proofSheet.canApprove, true);
});

test('Main: Approve gives feedback at once, follows the proof, ends done, and Back opens the app', () => {
  const { main, take, launches, clock } = app({ stubMode: 'sheet-done' });
  main.pollProofRequests();
  take('pending_requests').reply(env([pending('r1', 'my_club_ui')]));
  main.approveAppRequest();
  assert.equal(main.sheetPhase, 'approving');
  assert.equal(main.sheetLine, 'Starting the proof…');
  // A second press sends nothing more.
  main.approveAppRequest();
  const a = take('approve_request');
  assert.deepEqual(a.args, ['r1', '']);
  assert.throws(() => take('approve_request'));
  a.reply(env({ request: 'r1', state: 'running', status: { state: 'checking' } }));
  assert.equal(main.sheetPhase, 'progress');
  assert.equal(main.sheetLine, 'Checking your wallet…');
  // The request left the waiting list: not "withdrawn", and not shown again.
  main.pollProofRequests();
  take('pending_requests').reply(env([]));
  assert.equal(main.sheetPhase, 'progress');
  main.pollSheetProgress();
  take('membership_proof_status', 'r1').reply(env({ state: 'running', status: { state: 'proving', elapsed_seconds: 190 } }));
  assert.equal(main.sheetLine, 'Proving on this computer · 3 min of about 8');
  clock.now += 3000;
  main.pollSheetProgress();
  take('membership_proof_status', 'r1').reply(env({ state: 'sent', status: { state: 'waiting-for-block' } }));
  assert.equal(main.sheetLine, 'Waiting for a block');
  main.pollSheetProgress();
  take('membership_proof_status', 'r1').reply(env({ state: 'done', status: { state: 'ready', proof: {} } }));
  assert.equal(main.sheetPhase, 'done');
  assert.equal(main.sheetLine, 'Done. my_club_ui has its pass.');
  main.backToRequester();
  assert.equal(JSON.stringify(launches), JSON.stringify([{ intent: 'basecamp.apps.launch', payload: { app: 'my_club_ui' } }]));
  assert.match(main.sheetBackLine, /^Opening my_club_ui…/);
  // A new request may now take the sheet's place; the answered one never comes back.
  main.pollProofRequests();
  take('pending_requests').reply(env([pending('r1', 'my_club_ui'), pending('r3', 'quiz_ui')]));
  assert.equal(main.sheetReq.id, 'r3');
  assert.equal(main.sheetPhase, 'ask');
});

test('Main: when the core won\'t let this app read the proof, the sheet says the app shows the progress', () => {
  const { main, take } = app();
  main.pollProofRequests();
  take('pending_requests').reply(env([pending('r1', 'my_club_ui')]));
  main.approveAppRequest();
  take('approve_request').reply(env({ request: 'r1', state: 'running', status: { state: 'checking' } }));
  assert.equal(main.sheetPhase, 'progress');
  main.pollSheetProgress();
  take('membership_proof_status', 'r1').reply(envErr('No such membership proof request for this app.'));
  assert.equal(main.sheetPhase, 'progress');
  assert.equal(main.sheetProgressUnknown, true);
  assert.match(main.sheetLine, /^Approved\. .* my_club_ui shows how it goes\.$/);
  main.pollSheetProgress();
  assert.throws(() => take('membership_proof_status'));
});

test('Main: an Approve that ends the request with a code (no proving tools) ends the sheet failed', () => {
  const { main, take } = app();
  main.pollProofRequests();
  take('pending_requests').reply(env([pending('r1', 'my_club_ui')]));
  main.approveAppRequest();
  take('approve_request').reply(envErr("PROVER_MISSING: RISC Zero's prover isn't installed yet."));
  assert.equal(main.sheetPhase, 'failed');
  assert.equal(main.sheetFailCode, 'PROVER_MISSING');
  assert.match(main.sheetLine, /needs its proving tools, so nothing was proved/);
  // Its leaving the waiting list is no "withdrawn".
  main.pollProofRequests();
  take('pending_requests').reply(env([]));
  assert.equal(main.sheetPhase, 'failed');
});

test('Main: a refused Approve leaves the request waiting, with plain words and Try again', () => {
  const { main, take } = app();
  main.pollProofRequests();
  take('pending_requests').reply(env([pending('r1', 'my_club_ui')]));
  main.approveAppRequest();
  take('approve_request').reply(envErr('Use an on-chain membership proof request for entering the Logos Pioneers room.'));
  assert.equal(main.sheetPhase, 'ask');
  assert.equal(main.sheetLineTone, 'bad');
  assert.match(main.sheetLine, /can't make proofs for other apps yet/);
  // It still waits, so the next read keeps it on the sheet.
  main.pollProofRequests();
  take('pending_requests').reply(env([pending('r1', 'my_club_ui')]));
  assert.equal(main.sheetPhase, 'ask');
  assert.equal(main.sheetReq.id, 'r1');
});

test('Main: Not now says no at once, tells the app, and offers Back', () => {
  const { main, take, launches } = app();
  main.pollProofRequests();
  take('pending_requests').reply(env([pending('r1', 'my_club_ui')]));
  main.declineAppRequest();
  assert.equal(main.sheetPhase, 'declining');
  assert.equal(main.sheetLine, 'Saying no…');
  const r = take('reject_request');
  assert.deepEqual(r.args, ['r1']);
  r.reply(env({ request: 'r1', state: 'rejected', status: { state: 'rejected' } }));
  assert.equal(main.sheetPhase, 'declined');
  assert.equal(main.sheetLine, 'You said no. Nothing was proved, and my_club_ui has been told.');
  main.backToRequester();
  assert.equal(launches[0].payload.app, 'my_club_ui');
  main.closeProofSheet();
  assert.equal(main.sheetPhase, '');
  take('pending_requests').reply(env([pending('r1', 'my_club_ui')]));
  assert.equal(main.sheetPhase, '');
});

test('Main: a request that expires or is withdrawn leaves one short line', () => {
  for (const [expired, line] of [[true, /nobody approved it within 10 minutes/], [false, /withdrew its request/]]) {
    const { main, take, clock } = app();
    main.pollProofRequests();
    take('pending_requests').reply(env([pending('r1', 'my_club_ui', { expires: NOW + 30_000 })]));
    assert.equal(main.sheetPhase, 'ask');
    if (expired) clock.now += 31_000;
    main.pollProofRequests();
    take('pending_requests').reply(env(expired ? [pending('r1', 'my_club_ui', { expires: NOW + 30_000 })] : []));
    assert.equal(main.sheetPhase, 'gone');
    assert.match(main.sheetGoneLine, line);
    assert.equal(main.sheetReq, null);
    main.closeProofSheet();
    assert.equal(main.sheetPhase, '');
    assert.equal(main.sheetGoneLine, '');
  }
});

test('Main: Get a top-up is busy at once and ends in plain words', () => {
  const { main, take } = app({ stubMode: 'topup-too-soon' });
  main.requestTopup();
  assert.equal(main.topupBusy, true);
  assert.equal(main.topupLine, 'Asking the faucet for a top-up…');
  main.requestTopup();
  const c = take('faucet_topup');
  assert.throws(() => take('faucet_topup'));
  c.reply(JSON.stringify({ ok: false, code: 'TOO_SOON', retry_after: '2026-12-27 14:05 UTC' }));
  assert.equal(main.topupBusy, false);
  assert.equal(main.topupTone, 'bad');
  assert.match(main.topupLine, /one a day\. Try again after 2026-12-27 14:05 UTC\./);
  main.requestTopup();
  take('faucet_topup').reply(JSON.stringify({ ok: true, amount: '20000000' }));
  assert.equal(main.topupTone, 'good');
  assert.equal(main.txWatch.kind, 'faucet');
  // Without the core call (a core before 0.9), the press still ends in a line.
  const plain = app();
  plain.main.requestTopup();
  assert.equal(plain.main.topupBusy, false);
  assert.equal(plain.main.topupLine, Ui.TOPUP_NOT_YET_LINE);
  assert.equal(plain.main.topupOfferedNow, false);
});

test('Main: the sheet is placed above the tabs, and its file only lays out words', () => {
  const main = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  // Two root functions or properties with one name stop Main.qml loading in Qt (node can't tell).
  for (const re of [/^    function (\w+)\(/gm, /^    (?:readonly )?property \w+ (\w+):/gm]) {
    const names = [...main.matchAll(re)].map((m) => m[1]);
    assert.deepEqual(names.filter((n, i) => names.indexOf(n) !== i), []);
  }
  const sheet = readFileSync(new URL('../basecamp/qml/ProofRequestSheet.qml', import.meta.url), 'utf8');
  assert.ok(main.indexOf('ProofRequestSheet {') > main.indexOf('PageHeader {'));
  assert.ok(main.indexOf('ProofRequestSheet {') < main.indexOf('id: topTabBar'));
  for (const s of ['onApprove: root.approveAppRequest()', 'onDecline: root.declineAppRequest()', 'onBack: root.backToRequester()',
    'onTopup: root.requestTopup()', 'onInstall: root.startInstallProver()', 'onClose: root.closeProofSheet()']) {
    assert.ok(main.includes(s), s);
  }
  // Only Main.qml's adapter names reach the core for the sheet.
  for (const m of ['"pending_requests"', '"faucet_topup"']) assert.ok(!main.includes(m), m);
  assert.match(sheet, /label: "Approve"|"Approve"/);
  assert.ok(sheet.includes('label: "Not now"'));
  assert.ok(sheet.includes('"Back to " + sheet.appName'));
  assert.ok(sheet.includes('label: "Get a top-up"'));
});

test('the room step says what becomes public plainly: a proof slot on chain, never "fresh"', () => {
  const s = Ui.proofApprovalSummary('Public/BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH', '');
  assert.ok(s.whatBecomesPublic.includes('A proof slot on chain (not linked to your private account)'));
  for (const line of s.whatBecomesPublic) assert.doesNotMatch(line, /fresh/i);
});
