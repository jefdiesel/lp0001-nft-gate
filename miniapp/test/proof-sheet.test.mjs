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

const SDK_RS = readFileSync(new URL('../basecamp/core/rust-lib/core/src/sdk.rs', import.meta.url), 'utf8');
const CONFIG_RS = readFileSync(new URL('../basecamp/core/rust-lib/core/src/config.rs', import.meta.url), 'utf8');

// The core 0.7.0 sheet's own facts (sdk.rs request_membership_proof), as pending_requests gives them.
const CORE_CHAIN_SEES = [
  "A pass at this NFT's pass number: a code bound to this app's request, and until when it is good",
  'A private transaction that pays the fee',
  'If the private account needs fee money: a move of test LEZ from your public account to your private account',
];
const CORE_NOBODY = ['Which Logos Pioneers NFT you hold', 'Which private account holds it', 'Your balances'];
const CORE_TIME = 'About 8 minutes of proving on this computer, using about 7.5 GB of memory.';

/** A pending request; `o.old`: as a core before 0.7.0 words it (none of the 0.7.0 fields). */
function pending(id, app, o = {}) {
  const sheet = { title: 'Prove you hold a Logos Pioneers NFT', app, mode: o.mode || 'offchain', program: NFT,
    collection: o.collection || COL, purpose: o.purpose === undefined ? "Open the members' lounge" : o.purpose,
    what_becomes_public: ['A pass showing you hold an NFT of collection ' + COL, 'A proof slot on chain'] };
  if (!o.old) {
    Object.assign(sheet, {
      title: `${app} asks you to prove you hold a Logos Pioneers NFT`, caller: o.caller || app,
      collection_name: 'Logos Pioneers', ttl: o.ttl || 3_600_000, what_becomes_public: CORE_CHAIN_SEES,
      this_app_learns: ['That this wallet holds a Logos Pioneers NFT',
        'Until when the pass is good: up to 1 hour from when you approve (a pass starts at the last whole 10 minutes)',
        'A pass number that stays the same each time this NFT is proven, for any app'],
      chain_sees: o.chainSees || CORE_CHAIN_SEES, nobody_learns: o.nobody || CORE_NOBODY,
      cost: 'About 5.4M test LEZ in fees (at most 9.5M). The wallet needs 9.5M on hand to start.', time: o.time || CORE_TIME,
      cost_likely: o.likely === undefined ? '5400000' : o.likely, cost_at_most: '9500000', cost_on_hand: '9500000',
      pass_ms: Ui.passLengthMs(o.ttl || 3_600_000), pass_quant_ms: 600_000, pass_skew_ms: 30_000,
      note: "A new proof replaces this NFT's earlier pass, also one made for the room.",
    });
    if (o.displayName !== undefined) sheet.display_name = o.displayName;
  } else if (o.ttl) {
    sheet.ttl = o.ttl;
  }
  return {
    id, app, kind: o.kind || 'membership_proof', state: o.state || 'pending',
    created: o.created || NOW - 60_000, expires: o.expires || NOW + 540_000, summary: 'Open the lounge', sheet,
  };
}

const ctx = {
  collection: COL, program: NFT, publicBalance: '3500000', privateBalance: '9500000', pendingPrivate: '0',
  balancesKnown: true, proverReady: true, holdsNftKnown: true, holdsNft: true, nowMs: NOW,
};

// ── The adapter ──

test('adapter: every sheet call is in PROOF_SHEET_API, with text arguments, and in the core\'s lidl', () => {
  assert.deepEqual(Object.keys(Ui.PROOF_SHEET_API).sort(), ['approve', 'pending', 'progress', 'reject', 'topup', 'topupInfo']);
  assert.deepEqual(Ui.proofSheetCall('pending'), { module: 'logos_pioneers_core', method: 'pending_requests', args: [] });
  assert.deepEqual(Ui.proofSheetCall('approve', 'r1'), { module: 'logos_pioneers_core', method: 'approve_request', args: ['r1', ''] });
  assert.deepEqual(Ui.proofSheetCall('reject', 'r1').args, ['r1']);
  assert.deepEqual(Ui.proofSheetCall('progress', 7).args, ['7']);
  // The core's topup(action): "request" asks for one, "info" reads the route's limits.
  assert.deepEqual(Ui.proofSheetCall('topup'), { module: 'logos_pioneers_core', method: 'topup', args: ['request'] });
  assert.deepEqual(Ui.proofSheetCall('topupInfo'), { module: 'logos_pioneers_core', method: 'topup', args: ['info'] });
  assert.equal(Ui.proofSheetCall('nope'), null);
  for (const name of Object.keys(Ui.PROOF_SHEET_API)) {
    for (const a of Ui.proofSheetCall(name, 'x').args) assert.equal(typeof a, 'string');
  }
  const lidl = readFileSync(new URL('../basecamp/core/lidl/logos_pioneers_core.lidl', import.meta.url), 'utf8');
  for (const [name, c] of Object.entries(Ui.PROOF_SHEET_API)) {
    assert.equal(c.live, true, name);
    assert.ok(lidl.includes(`method ${c.method}(`), `${name}: the lidl has ${c.method}`);
  }
  assert.ok(lidl.includes('method topup(action: tstr)'));
  assert.equal(Ui.proofSheetCallable('pending', false), true);
  assert.equal(Ui.PROOF_SHEET_API.progress.method, 'membership_proof_status');
  assert.equal(Ui.proofSheetCallable('topup', false), true);
  assert.equal(Ui.proofSheetCallable('topupInfo', false), true);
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
  // A refused or unreadable read changes nothing (the core's one owner-only answer, 0.7.0).
  const ownerOnly = JSON.stringify({ ok: false, success: false, value: null, code: 'OWNER_ONLY', error: 'OWNER_ONLY: Only the Logos Pioneers app can do this.' });
  assert.equal(Ui.readProofRequests(ownerOnly, NOW).ok, false);
  assert.equal(Ui.readProofRequests(envErr('only the Logos Pioneers app can do this'), NOW).ok, false);
  assert.equal(Ui.readProofRequests('', NOW).ok, false);
  assert.equal(Ui.readProofRequests(JSON.stringify(JSON.stringify({ success: true, value: [pending('a', 'x_ui')] })), NOW).items.length, 1);
});

// ── The sheet's words ──

function allText(m) {
  return [m.title, m.askedBy, m.askedByNote, m.collection, m.purpose, ...m.learnsList, ...m.publicList, ...m.hiddenList,
    m.cost, m.have, m.time, m.replace, m.endsLine, m.blocker].join('\n');
}

function assertSheetRules(m) {
  const text = allText(m);
  // The pass is not new each time, and the chain never sees the collection.
  assert.doesNotMatch(text, /fresh/i);
  assert.doesNotMatch(text, /NFT of collection/);
  // The collection is never listed as hidden.
  assert.doesNotMatch(m.hiddenList.join(' '), /collection/i);
}

test('sheet (core 0.7.0): who asks, the collection, why, what the app learns, what the chain sees, what stays hidden, cost and time', () => {
  const req = Ui.readProofRequests(env([pending('r1', 'my_club_ui')]), NOW).items[0];
  assert.equal(req.collectionName, 'Logos Pioneers');
  assert.equal(req.ttlMs, 3_600_000);
  const m = Ui.proofSheetModel(req, ctx);
  assert.equal(m.title, 'my_club_ui asks you to prove you hold a Logos Pioneers NFT');
  assert.equal(m.askedBy, 'my_club_ui · Not in the Registry');
  assert.match(m.askedByNote, /as Basecamp reports it/);
  assert.match(m.collection, /^Logos Pioneers · BbxXG4…/);
  assert.equal(m.purpose, "Open the members' lounge");
  // The app learns: the holding, until when the pass is good, and the stable pass number. NOW is a
  // whole 10 minutes, so a pass made now starts 10 minutes back (30 s guard) and ends 50 minutes on.
  assert.deepEqual(m.learnsList, ['That you hold a Logos Pioneers NFT.',
    `That the pass is good until about ${Ui.clockTime(NOW + 3_000_000, NOW)} (up to 1 hour from when you approve).`,
    Ui.PROOF_SHEET_PASS_NUMBER_LINE]);
  assert.match(Ui.PROOF_SHEET_PASS_NUMBER_LINE, /two apps that compare notes can tell the same holding proved to both/);
  // The core's facts: what the chain sees (the fee and the move too) and what nobody learns.
  assert.deepEqual(m.publicList, CORE_CHAIN_SEES);
  assert.deepEqual(m.hiddenList, CORE_NOBODY);
  // The core's quote (likely at the base fees now, at most), with the reserve it needs on hand.
  assert.equal(m.cost, "About 5,400,000 LEZ in network fees (at most 9,500,000), taken from this wallet's private account, which needs about 9,500,000 LEZ in it for the proof.");
  assert.equal(m.have, 'You have 13,000,000 test LEZ.');
  // The core's time, and keep Basecamp open.
  assert.equal(m.time, CORE_TIME + " Keep Basecamp open until it's done.");
  assert.match(m.replace, /replaces any pass you made before with this NFT/);
  assert.match(m.replace, /newer proof will replace this one/);
  assert.equal(m.endsLine, 'Waiting for your answer · this request ends in 9 minutes.');
  assert.equal(m.canApprove, true);
  assert.equal(m.blocker, '');
  assertSheetRules(m);
  assert.equal(Ui.proofSheetModel(null, ctx), null);
});

test('sheet: the core\'s lines are the ones sdk.rs writes; the app\'s numbers are core/config.rs\'s', () => {
  for (const line of [...CORE_CHAIN_SEES, ...CORE_NOBODY, CORE_TIME]) assert.ok(SDK_RS.includes(`"${line}"`), line);
  assert.ok(SDK_RS.includes('"About {} test LEZ in fees (at most {}). The wallet needs {} on hand to start."'));
  assert.ok(SDK_RS.includes('Until when the pass is good: up to {} from when you approve'));
  // The app's fallback is the core's likely fee at 8/8 (sdk.rs PROOF_GAS_*), and its window rule.
  const gas = (name) => Number((new RegExp(`pub const ${name}: u128 = ([0-9_]+);`).exec(SDK_RS) || [])[1].replace(/_/g, ''));
  assert.equal(Ui.COST_ESTIMATE.proveNet, String(Math.ceil((gas('PROOF_GAS_EXEC') + gas('PROOF_GAS_STOR')) * 8 / 100_000) * 100_000));
  assert.ok(Number(Ui.COST_ESTIMATE.proveNet) >= 5_288_392, 'covers the first real proof');
  const ms = (name) => Number((new RegExp(`pub const ${name}: u64 = ([0-9_]+);`).exec(SDK_RS) || [])[1].replace(/_/g, ''));
  assert.deepEqual([Ui.PASS_QUANT_MS, Ui.PASS_SKEW_MS], [ms('PASS_QUANT_MS'), ms('PASS_SKEW_MS')]);
  const num = (name) => (new RegExp(`pub const ${name}: u128 = ([0-9_]+);`).exec(CONFIG_RS) || [])[1].replace(/_/g, '');
  assert.equal(Ui.PROOF_RESERVE, num('DEFAULT_PROVE_FEE_RESERVE'));
  assert.equal(Ui.SHIELD_FEE, num('DEFAULT_SHIELD_FEE_RESERVE'));
});

test('sheet (a core before 0.7.0): the app\'s own lists, never the old core\'s words', () => {
  const req = Ui.readProofRequests(env([pending('r1', 'my_club_ui', { old: true })]), NOW).items[0];
  assert.deepEqual([req.collectionName, req.chainSees, req.nobodyLearns, req.time], ['', [], [], '']);
  const m = Ui.proofSheetModel(req, ctx);
  assert.equal(m.title, 'my_club_ui asks you to prove you hold a Logos Pioneers NFT');
  assert.deepEqual(m.publicList, Ui.PROOF_SHEET_PUBLIC_LIST);
  assert.deepEqual(m.hiddenList, Ui.PROOF_SHEET_HIDDEN_LIST);
  assert.equal(m.learnsList[1], 'When the pass ends.');
  assert.equal(m.time, Ui.PROOF_SHEET_TIME_LINE + " Keep Basecamp open until it's done.");
  assertSheetRules(m);
});

test('sheet: a core list with a line the sheet can\'t show is replaced whole by the app\'s own', () => {
  const bad = Ui.readProofRequests(env([pending('r1', 'my_club_ui', {
    chainSees: ['A fresh pass on chain'], nobody: ['Which collection you hold'], time: 'Proving makes a fresh slot.' })]), NOW).items[0];
  assert.deepEqual([bad.chainSees, bad.nobodyLearns, bad.time], [[], [], '']);
  const m = Ui.proofSheetModel(bad, ctx);
  assert.deepEqual(m.publicList, Ui.PROOF_SHEET_PUBLIC_LIST);
  assert.deepEqual(m.hiddenList, Ui.PROOF_SHEET_HIDDEN_LIST);
  assertSheetRules(m);
  const odd = Ui.readProofRequests(env([pending('r2', 'my_club_ui', { chainSees: 'not a list' })]), NOW).items[0];
  assert.deepEqual(Ui.proofSheetModel(odd, ctx).publicList, Ui.PROOF_SHEET_PUBLIC_LIST);
});

test('sheet: the pass length the helper makes (1, 6 or 24 hours, rounded up); no reason given', () => {
  const learns = (ttl) => Ui.proofSheetModel(Ui.readProofRequests(env([pending('r1', 'my_club_ui', { ttl, purpose: '' })]), NOW).items[0], ctx).learnsList[1];
  const until = (h) => Ui.clockTime(NOW - 600_000 + h * 3_600_000, NOW);
  assert.equal(learns(21_600_000), `That the pass is good until about ${until(6)} (up to 6 hours from when you approve).`);
  assert.equal(learns(7_200_000), `That the pass is good until about ${until(6)} (up to 6 hours from when you approve).`, 'a 2-hour ask makes a 6-hour pass');
  assert.equal(learns(600_000), `That the pass is good until about ${until(1)} (up to 1 hour from when you approve).`);
  assert.equal(learns(86_400_000), `That the pass is good until about ${until(24)} (up to 24 hours from when you approve).`);
  assert.deepEqual([Ui.passLengthMs(0), Ui.passLengthMs(3_600_001), Ui.passLengthMs(21_600_001)], [0, 21_600_000, 86_400_000]);
  const req = Ui.readProofRequests(env([pending('r1', 'my_club_ui', { purpose: '' })]), NOW).items[0];
  assert.equal(Ui.proofSheetModel(req, ctx).purpose, 'No reason given.');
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
  // Get a top-up is named only when its button can show (Main.qml passes topupReady).
  assert.match(short.blocker, /Add test LEZ to this wallet, then Approve/);
  assert.match(Ui.proofSheetModel(req, { ...ctx, publicBalance: '2050000', privateBalance: '4900000', topupReady: true }).blocker,
    /Press Get a top-up, then Approve/);
  assert.equal(short.have, 'You have 6,950,000 test LEZ.');

  const shield = Ui.proofSheetModel(req, { ...ctx, publicBalance: '25000000', privateBalance: '0' });
  assert.equal(shield.canApprove, true);
  assert.match(shield.cost, /\. Moving LEZ into it first costs about 5,500,000 LEZ more\.$/);

  const unknown = Ui.proofSheetModel(req, { ...ctx, balancesKnown: false, publicBalance: '0', privateBalance: '0' });
  assert.equal(unknown.canApprove, true);
  assert.equal(unknown.have, 'Reading your balance…');
});

test('sheet: the core\'s proving-tools check and the name Basecamp reported (core 0.7.0 fields)', () => {
  const list = [
    { ...pending('a', 'my_club_ui'), check: 'needs_prover' },
    { ...pending('b', 'quiz_ui', { created: NOW }), sheet: { ...pending('b', 'quiz_ui', { caller: 'quiz_ui_backend' }).sheet, check: 'downloading_prover' } },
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
  // An app that asked through its backend module: the proof is bound to the app's name.
  assert.equal(b.caller, 'quiz_ui_backend');
  assert.equal(mb.askedBy, 'quiz_ui (Basecamp reports quiz_ui_backend) · Not in the Registry');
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
  assert.equal(p({ state: 'waiting-for-block', sent: 'proof', tx_hash: 'ab' }).line, 'Sent · waiting for a block');
  assert.match(p({ state: 'waiting-for-block', sent: 'shield' }).line, /Moving LEZ into your private account/);
  assert.deepEqual(p({ state: 'ready', proof: {} }), { phase: 'done', line: 'Done. my_club_ui has its pass.', tone: 'good', detail: '' });
  // With the pass's own end, as the chain has it.
  assert.equal(Ui.proofSheetProgress({ state: 'ready', proof: { expires_at: NOW + 2_760_000 } }, 'My Club (my_club_ui)', false, NOW).line,
    `Done. My Club (my_club_ui) has its pass, good until ${Ui.clockTime(NOW + 2_760_000, NOW)}.`);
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
  // Core 0.7.0 lets this app read any app's request: this answer means the core no longer has it.
  const gone = Ui.readProgressReply(envErr('No such membership proof request for this app.'));
  assert.deepEqual([gone.ok, gone.missing, gone.gone], [false, false, true]);
  const other = Ui.readProgressReply(envErr('No such request.'));
  assert.deepEqual([other.missing, other.gone], [false, false]);
  assert.match(Ui.progressUnknownLine('my_club_ui'), /^Approved\..*my_club_ui shows how it goes\.$/);
});

test('sheet: the app named as its package does, beside its module name; never alone', () => {
  const req = Ui.readProofRequests(env([pending('r1', 'my_club_ui', { displayName: 'My Club‮\u0007' })]), NOW).items[0];
  assert.equal(req.displayName, 'My Club');
  const m = Ui.proofSheetModel(req, ctx);
  assert.equal(m.app, 'my_club_ui', 'the binding stays the module name');
  assert.equal(m.appLabel, 'My Club (my_club_ui)');
  assert.equal(m.title, 'My Club (my_club_ui) asks you to prove you hold a Logos Pioneers NFT');
  assert.equal(m.askedBy, 'My Club (my_club_ui) · Not in the Registry');
  assert.match(m.askedByNote, /module name as Basecamp reports it, which the proof is bound to/);
  // No name, or one that is only spaces and marks: the module name alone.
  for (const displayName of [undefined, ' ​ ', 42]) {
    const plain = Ui.proofSheetModel(Ui.readProofRequests(env([pending('r2', 'my_club_ui', { displayName })]), NOW).items[0], ctx);
    assert.equal(plain.appLabel, 'my_club_ui');
    assert.equal(plain.askedBy, 'my_club_ui · Not in the Registry');
  }
  assert.equal(Ui.readProofRequests(env([pending('r3', 'a_ui', { displayName: 'B'.repeat(80) })]), NOW).items[0].displayName.length, 40);
});

test('sheet: the fee quote from the core, likely and at most; a core that couldn\'t read the base fees', () => {
  const noLikely = Ui.readProofRequests(env([pending('r1', 'my_club_ui', { likely: null })]), NOW).items[0];
  assert.equal(noLikely.costLikely, '');
  assert.match(Ui.proofSheetModel(noLikely, ctx).cost, /^At most 9,500,000 LEZ in network fees, taken from/);
  // An older core (no quote): the app's own figures, the same rule.
  const old = Ui.readProofRequests(env([pending('r2', 'my_club_ui', { old: true })]), NOW).items[0];
  assert.match(Ui.proofSheetModel(old, ctx).cost, /^About 5,400,000 LEZ in network fees \(at most 9,500,000\)/);
});

test('one LEZ total everywhere: spendable (public + private), plus what is on its way', () => {
  assert.equal(Ui.lezTotalLine('23836336', '6872531', '0'), '30,708,867 LEZ');
  assert.equal(Ui.lezTotalLine('23836336', '6872531', '3510565'), '30,708,867 LEZ, plus 3,510,565 on its way');
  assert.equal(Ui.lezTotalLine('23836336', '6872531', '3510565', 'test LEZ'), '30,708,867 test LEZ, plus 3,510,565 on its way');
  // The sheet, the card and step 1 say the same.
  const req = Ui.readProofRequests(env([pending('r1', 'my_club_ui')]), NOW).items[0];
  const m = Ui.proofSheetModel(req, { ...ctx, publicBalance: '23836336', privateBalance: '6872531', pendingPrivate: '3510565' });
  assert.equal(m.have, 'You have 30,708,867 test LEZ, plus 3,510,565 on its way.');
  const card = Ui.pioneerItemView({ holds: true, entered: false, publicBalance: '23836336', privateBalance: '6872531', pendingPrivate: '3510565', balancesKnown: true });
  assert.equal(card.facts.filter((f) => f.label === 'Test LEZ')[0].value, '30,708,867 LEZ, plus 3,510,565 on its way');
  const steps = Ui.pioneerSteps({ publicBalance: '23836336', privateBalance: '6872531', pendingPrivateBalance: '3510565' });
  assert.equal(steps.steps.filter((st) => st.id === 'faucet')[0].line, '30,708,867 test LEZ ready, plus 3,510,565 on its way');
  // What a proof can afford still counts the pending part.
  assert.equal(Ui.proofFunding('0', '6000000', '3510565'), 'enough');
});

test('back: the app came forward, so the "Opening…" line goes', () => {
  assert.equal(Ui.launchCameForward({ ok: true }), true);
  assert.equal(Ui.launchCameForward(JSON.stringify({ success: true, value: null })), true);
  assert.equal(Ui.launchCameForward({ ok: false, error: 'not installed' }), false);
  assert.equal(Ui.launchCameForward(undefined), false);
  assert.equal(Ui.launchCameForward('garbage'), false);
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
  // Every code the core's lidl names has the app's own words, each ending in what to do.
  for (const code of ['TOO_SOON', 'WINDOW_LIMIT', 'NOT_A_PIONEER', 'DAILY_LIMIT', 'PAUSED', 'BUSY', 'CHAIN_UNREACHABLE',
    'FAUCET_EMPTY', 'SEND_FAILED', 'SEND_HELD', 'UNREACHABLE', 'NO_ACCOUNT', 'NOT_FOUND', 'CLOSED', 'BAD_REQUEST',
    'BAD_ACCOUNT', 'SEND_INITIAL_KEY', 'BAD_URL', 'UNREADABLE']) {
    const line = Ui.topupRefusalLine(code, '', null, '');
    assert.notEqual(line, Ui.topupRefusalLine('SOMETHING_NEW', '', null, ''), code);
    assert.match(line, /\.$/, code);
    // Nothing about how the faucet tells who may have one ("Faucet address" is the Settings field).
    for (const word of code === 'BAD_URL' ? ['IP', 'record', 'checks'] : ['address', 'IP', 'record', 'checks']) {
      assert.ok(!line.includes(word), `${code}: ${line}`);
    }
  }
  assert.doesNotMatch(Ui.topupRefusalLine('SEND_HELD', ''), /try again later/i);
  assert.match(Ui.topupRefusalLine('SEND_HELD', ''), /Check your balance in an hour before asking again\./);
  // A code the app has no words for: the core's words, else a plain line.
  assert.equal(Ui.topupRefusalLine('REFUSED', '', null, 'The faucet said no for now. Try again later.'), 'The faucet said no for now. Try again later.');
  assert.equal(Ui.topupRefusalLine('REFUSED', '', null, ''), "The faucet couldn't send a top-up right now. Try again later.");
  // A retry time only as the faucet's text.
  assert.match(Ui.topupRefusalLine('TOO_SOON', 3600), /Try again tomorrow\.$/);
  assert.match(Ui.topupRefusalLine('TOO_SOON', ''), /one a day\. Try again tomorrow\./);
  assert.match(Ui.topupRefusalLine('TOO_SOON', '2026-12-27 14:05 UTC'), /Try again after 2026-12-27 14:05 UTC\./);
  assert.match(Ui.topupRefusalLine('WINDOW_LIMIT', ''), /3 top-ups in the last 30 days/);
  assert.match(Ui.topupRefusalLine('NOT_A_PIONEER', ''), /only for accounts that got their first test LEZ from the Logos Pioneers faucet/);
  assert.match(Ui.topupRefusalLine('DAILY_LIMIT', ''), /all given out. Try again tomorrow/);
  assert.match(Ui.topupRefusalLine('PAUSED', ''), /paused for now/);
  assert.match(Ui.topupRefusalLine('BUSY', ''), /busy sending. Try again in a minute/);
  assert.match(Ui.topupRefusalLine('SEND_FAILED', ''), /couldn't send the top-up. Try again in a few minutes/);
  const sent = Ui.readTopupReply(JSON.stringify({ ok: true, amount: '20000000', tx: 'ab' }));
  assert.deepEqual([sent.ok, sent.line, sent.nextMs], [true, 'A top-up of 20,000,000 LEZ is on its way. It arrives in a few minutes.', 0]);
  // Core 0.7.0: when the next one can be asked for.
  const next = Ui.readTopupReply(JSON.stringify({ ok: true, code: 'SENT', amount: '20000000', tx: 'ab', next_topup_ms: NOW + 86_400_000 }));
  assert.equal(next.nextMs, NOW + 86_400_000);
  assert.equal(Ui.topupNextLine(next.nextMs, NOW), `Next top-up after ${Ui.clockTime(NOW + 86_400_000, NOW)}.`);
  assert.match(Ui.topupNextLine(next.nextMs, NOW), /^Next top-up after tomorrow [0-9]{2}:[0-9]{2}\.$/);
  assert.equal(Ui.topupNextLine(NOW - 1, NOW), '');
  assert.equal(Ui.topupNextLine(0, NOW), '');
  // On its way, then arrived once the public balance went up.
  assert.equal(Ui.topupArrived('2050000', '2050000'), false);
  assert.equal(Ui.topupArrived('2050000', '22050000'), true);
  assert.equal(Ui.topupArrivedLine('20000000'), 'Arrived: 20,000,000 LEZ is in your public account.');
  assert.equal(Ui.readTopupReply(JSON.stringify({ ok: false, code: 'WINDOW_LIMIT', error: 'x', retry_after: '2027-01-12 09:00 UTC' })).line,
    "You've had 3 top-ups in the last 30 days, the most there is. Try again after 2027-01-12 09:00 UTC.");
  assert.equal(Ui.readTopupReply(envErr('TOO_SOON: This account had a top-up less than 24 hours ago.')).code, 'TOO_SOON');
  assert.equal(Ui.readTopupReply(JSON.stringify({ success: false, busy: true, error: 'busy' })).code, 'BUSY');
  assert.equal(Ui.readTopupReply(env({ ok: true, amount: '20000000' })).ok, true);
  assert.equal(Ui.readTopupReply('unknown method: topup').line, Ui.TOPUP_NOT_YET_LINE);
  assert.equal(Ui.readTopupReply('unknown method: topup').missing, true);
  // The core's own answers (lib.rs topup).
  const coreSent = Ui.readTopupReply(JSON.stringify({ ok: true, code: 'SENT', words: 'Sent 20M test LEZ.', account: 'A', amount: '20000000', tx: 'ab' }));
  assert.deepEqual([coreSent.ok, coreSent.amount], [true, '20000000']);
  const coreSoon = Ui.readTopupReply(JSON.stringify({ ok: false, code: 'TOO_SOON', words: 'x', retry_after: '2026-12-27 14:05 UTC' }));
  assert.equal(coreSoon.line, "You had a top-up less than a day ago. There's one a day. Try again after 2026-12-27 14:05 UTC.");
  const coreOther = Ui.readTopupReply(JSON.stringify({ ok: false, code: 'NEW_CODE', words: 'The faucet is resting. Try again soon.' }));
  assert.deepEqual([coreOther.code, coreOther.line], ['NEW_CODE', 'The faucet is resting. Try again soon.']);
  // The owner-only refusal another app would get (never this app): a plain line.
  assert.match(Ui.readTopupReply(JSON.stringify({ ok: false, error: 'Only the Logos Pioneers app can use this.' })).line, /couldn't send a top-up/);
  assert.equal(Ui.readTopupReply(JSON.stringify({ ok: false, error: 'the faucet is busy sending', busy: true })).code, 'BUSY');
  assert.equal(Ui.topupOffered({ namesWallet: true, faucetClaimed: true }), false);
  assert.equal(Ui.topupOffered({ faucetClaimed: true }), true);
  assert.equal(Ui.topupOffered({ holdsNft: true }), true);
  assert.equal(Ui.topupOffered({}), false);
  assert.match(Ui.topupHintLine('2050000', '4900000', '0'), /^Not enough test LEZ for a membership proof/);
  assert.match(Ui.topupHintLine('0', '9500000', '0'), /^Enough test LEZ/);
});

test('top-up: the route\'s own amount and limits from topup("info"), else the faucet\'s defaults', () => {
  const info = Ui.readTopupInfo(JSON.stringify({ ok: true, amount: '20000000', min_hours_between: '24', per_window: '3',
    window_days: '30', per_day: '500', paused: false, left_today: '412' }));
  assert.deepEqual(info, { ok: true, amount: '20000000', hoursBetween: 24, perWindow: 3, windowDays: 30, perDay: 500, paused: false, leftToday: 412, nextMs: 0 });
  assert.equal(Ui.readTopupInfo(JSON.stringify({ ok: true, amount: '20000000', next_topup_ms: NOW + 1000 })).nextMs, NOW + 1000);
  assert.equal(Ui.topupRulesLine(info), 'A top-up adds 20,000,000 LEZ: once a day, up to 3 times in 30 days.');
  assert.equal(Ui.topupRulesLine(null), Ui.topupRulesLine(info), 'the defaults are the faucet\'s numbers');
  // Other numbers from the faucet, as numbers or text.
  const other = Ui.readTopupInfo(JSON.stringify({ ok: true, amount: 15000000, min_hours_between: 12, per_window: 5, window_days: 7,
    per_day: null, paused: false, left_today: null }));
  assert.deepEqual([other.amount, other.perDay, other.leftToday], ['15000000', -1, -1]);
  assert.equal(Ui.topupRulesLine(other), 'A top-up adds 15,000,000 LEZ: once every 12 hours, up to 5 times in 7 days.');
  assert.equal(Ui.topupRefusalLine('TOO_SOON', '', other), "You had a top-up less than 12 hours ago. There's one every 12 hours. Try again later.");
  assert.equal(Ui.topupRefusalLine('WINDOW_LIMIT', '', other), "You've had 5 top-ups in the last 7 days, the most there is. Try again later.");
  assert.match(Ui.topupHintLine('0', '9500000', '0', other), /once every 12 hours, up to 5 times in 7 days\.$/);
  // Paused, or none left today: said beside the button.
  assert.match(Ui.topupRulesLine({ ...info, paused: true }), / Top-ups are paused for now\.$/);
  assert.match(Ui.topupRulesLine({ ...info, leftToday: 0 }), / Today's top-ups are all given out\.$/);
  // A refused or unreadable info: the defaults.
  for (const raw of [JSON.stringify({ ok: false, code: 'UNREACHABLE', words: 'x' }), '', 'unknown method: topup',
    JSON.stringify({ ok: true, amount: '-5', min_hours_between: 'soon' })]) {
    const r = Ui.readTopupInfo(raw);
    assert.equal(Ui.topupRulesLine(r), 'A top-up adds 20,000,000 LEZ: once a day, up to 3 times in 30 days.', raw);
  }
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
  // Core 0.7.0 says the proof went out while its helper still waits for the block.
  take('membership_proof_status', 'r1').reply(env({ state: 'running', status: { state: 'waiting-for-block', sent: 'proof', tx_hash: 'ab' } }));
  assert.equal(main.sheetLine, 'Sent · waiting for a block');
  main.pollSheetProgress();
  take('membership_proof_status', 'r1').reply(env({ state: 'done', status: { state: 'ready', proof: { expires_at: 4_000_000_000_000 } } }));
  assert.equal(main.sheetPhase, 'done');
  assert.match(main.sheetLine, /^Done\. my_club_ui has its pass, good until .+[0-9]{2}:[0-9]{2}\.$/);
  main.backToRequester();
  assert.equal(JSON.stringify(launches), JSON.stringify([{ intent: 'basecamp.apps.launch', payload: { app: 'my_club_ui' } }]));
  // Basecamp said ok: the app is in front, so "Opening…" is gone.
  assert.equal(main.sheetBackLine, '');
  // A new request may now take the sheet's place; the answered one never comes back.
  main.pollProofRequests();
  take('pending_requests').reply(env([pending('r1', 'my_club_ui'), pending('r3', 'quiz_ui')]));
  assert.equal(main.sheetReq.id, 'r3');
  assert.equal(main.sheetPhase, 'ask');
});

test('Main: when the core no longer has an approved proof, the sheet says the app shows the progress', () => {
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
  const { main, take } = app();
  main.requestTopup();
  assert.equal(main.topupBusy, true);
  assert.equal(main.topupLine, 'Asking the faucet for a top-up…');
  main.requestTopup();
  const c = take('topup', 'request');
  assert.throws(() => take('topup', 'request'));
  c.reply(JSON.stringify({ ok: false, code: 'TOO_SOON', words: 'x', retry_after: '2026-12-27 14:05 UTC' }));
  assert.equal(main.topupBusy, false);
  assert.equal(main.topupTone, 'bad');
  assert.match(main.topupLine, /one a day\. Try again after 2026-12-27 14:05 UTC\./);
  // Then the route's numbers are read again (today's count may have changed).
  take('topup', 'info').reply(JSON.stringify({ ok: true, amount: '20000000', min_hours_between: '24', per_window: '3',
    window_days: '30', per_day: '500', paused: false, left_today: '0' }));
  assert.equal(main.topupInfo.leftToday, 0);
  main.requestTopup();
  take('topup', 'request').reply(JSON.stringify({ ok: true, code: 'SENT', words: 'Sent.', amount: '20000000', tx: 'ab' }));
  assert.equal(main.topupTone, 'good');
  assert.equal(main.txWatch.kind, 'faucet');
  // A core without topup: the press still ends in a line, and nothing more is asked.
  const old = app();
  old.main.requestTopup();
  old.take('topup', 'request').reply('unknown method: topup');
  assert.equal(old.main.topupBusy, false);
  assert.equal(old.main.topupLine, Ui.TOPUP_NOT_YET_LINE);
  assert.throws(() => old.take('topup', 'info'));
});

test('Main: a sent top-up is "on its way", then "Arrived"; the next one\'s time shows', () => {
  const { main, take } = app({ publicBalance: '2050000' });
  main.requestTopup();
  take('topup', 'request').reply(JSON.stringify({ ok: true, code: 'SENT', amount: '20000000', tx: 'ab', next_topup_ms: NOW + 86_400_000 }));
  assert.equal(main.topupLine, 'A top-up of 20,000,000 LEZ is on its way. It arrives in a few minutes.');
  assert.equal(main.topupWaiting, true);
  assert.equal(main.topupNextMs, NOW + 86_400_000);
  assert.match(main.topupNextLine, /^Next top-up after tomorrow [0-9]{2}:[0-9]{2}\.$/);
  // A read with the old balance changes nothing; the top-up landing does.
  main.noteTopupArrival();
  assert.equal(main.topupWaiting, true);
  main.publicBalance = '22050000';
  main.noteTopupArrival();
  assert.equal(main.topupLine, 'Arrived: 20,000,000 LEZ is in your public account.');
  assert.equal(main.topupWaiting, false);
});

test('Main: Back names the app as its package does and opens it by its module name', () => {
  const quiet = [];
  const { main, take } = app({ activeBridge: { request: (intent, payload, cb) => { quiet.push({ payload, cb }); } } });
  main.pollProofRequests();
  take('pending_requests').reply(env([pending('r1', 'my_club_ui', { displayName: 'My Club' })]));
  assert.equal(main.proofSheet.title, 'My Club (my_club_ui) asks you to prove you hold a Logos Pioneers NFT');
  main.declineAppRequest();
  take('reject_request').reply(env({ request: 'r1', state: 'rejected', status: { state: 'rejected' } }));
  main.backToRequester();
  assert.equal(quiet[0].payload.app, 'my_club_ui');
  // No answer yet: the line says what to do if it doesn't come forward.
  assert.match(main.sheetBackLine, /^Opening My Club \(my_club_ui\)… If it doesn't come forward/);
  quiet[0].cb({ ok: false, error: 'not installed' });
  assert.equal(main.sheetBackLine, "Open My Club (my_club_ui) from Basecamp's menu.");
  main.backToRequester();
  quiet[1].cb({ ok: true });
  assert.equal(main.sheetBackLine, '');
});

test('Main: the route\'s limits are read once when Get a top-up is offered, never on a timer', () => {
  const { main, take, calls } = app();
  main.loadTopupInfo(false);
  main.loadTopupInfo(false);
  const c = take('topup', 'info');
  assert.deepEqual(c.args, ['info']);
  assert.throws(() => take('topup', 'info'), 'asked once');
  c.reply(JSON.stringify({ ok: true, amount: '15000000', min_hours_between: '12', per_window: '5', window_days: '7',
    per_day: '500', paused: false, left_today: '9' }));
  assert.equal(main.topupInfo.amount, '15000000');
  assert.equal(Ui.topupRulesLine(main.topupInfo), 'A top-up adds 15,000,000 LEZ: once every 12 hours, up to 5 times in 7 days.');
  main.loadTopupInfo(false);
  assert.equal(calls.filter((x) => x.method === 'topup').length, 0);
  // A refused read keeps what it had.
  main.loadTopupInfo(true);
  take('topup', 'info').reply(JSON.stringify({ ok: false, code: 'UNREACHABLE', words: 'x' }));
  assert.equal(main.topupInfo.amount, '15000000');
  const qml = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(qml.includes('onTopupOfferedNowChanged: if (topupOfferedNow) loadTopupInfo(false)'));
  assert.ok(qml.includes('topupRules: Ui.topupRulesLine(root.topupInfo)'));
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
  for (const m of ['"pending_requests"', '"faucet_topup"', 'CORE_MODULE, "topup"']) assert.ok(!main.includes(m), m);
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
