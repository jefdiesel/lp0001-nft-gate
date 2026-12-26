// SPDX-License-Identifier: MIT OR Apache-2.0
// The members gate walked through every state and code against the practice wallet (stub.mjs),
// given as Basecamp's bridge and the app's backend so gate.mjs runs its real code path:
// check() states, every request outcome, cancel, every verify outcome, the replaced and ended
// pass, remember, practice mode, and what the app and wallet are (and aren't) told.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import * as Gate from '../gate.mjs';
import * as Stub from '../stub.mjs';
import * as Words from '../words.mjs';
import { NETWORK } from '../network.mjs';
import { APP, PURPOSE, clock, walletGate, proveAndWait, checkAndWait, requestBodies } from './helpers.mjs';

const walked = new Set();
const NAMES = { wallet: 'Logos Pioneers', walletName: 'Logos Pioneers Wallet', collection: 'Logos Pioneers' };

function allArgsText(stub) {
  for (const c of stub.log.calls) {
    assert.ok(Array.isArray(c.args), c.method + ' args are a list');
    for (const a of c.args) assert.equal(typeof a, 'string', c.method + ' argument is text');
  }
  for (const b of stub.log.backend) for (const a of b.args) assert.equal(typeof a, 'string', 'backend ' + b.method + ' argument is text');
  assert.deepEqual(stub.log.refused, []);
}

test('check(): every wallet finding gives its state, code and words, and asks for no account', () => {
  const cases = [
    ['approve', 'ready', 'READY'],
    ['no_wallet', 'no_wallet', 'NO_WALLET'],
    ['wrong_network', 'wrong_network', 'WRONG_NETWORK'],
    ['old_wallet', 'unsupported', 'UNSUPPORTED'],
    ['other_collection', 'unsupported', 'UNSUPPORTED_COLLECTION'],
    ['prover_missing', 'needs_prover', 'NEEDS_PROVER'],
    ['prover_installing', 'needs_prover', 'PROVER_INSTALLING'],
  ];
  for (const [scenario, state, code] of cases) {
    const t = walletGate(scenario);
    assert.equal(t.g.state, 'checking');
    const w = checkAndWait(t);
    assert.equal(w.state, state, scenario);
    assert.equal(w.code, code, scenario);
    assert.equal(w.words, Gate.words(code, NAMES), scenario);
    assert.equal(t.g.words, w.words);
    assert.ok(Gate.CHECK_STATES.includes(w.state));
    const asked = new Set(t.stub.log.calls.map((c) => c.method));
    assert.deepEqual([...asked], ['get_config'], scenario + ': check only reads get_config');
    allArgsText(t.stub);
    walked.add(scenario);
  }
  assert.equal(Gate.words('READY', NAMES), 'Logos Pioneers Wallet found. Ready.');
});

test('prove(), approved: asking -> proving -> valid, verified with the app\'s own reads, five request fields', () => {
  const t = walletGate('approve');
  checkAndWait(t);
  let done = null;
  t.g.prove({}, { progress: (p) => t.ev.progress.push(p), done: (p) => { done = p; } });
  assert.equal(t.g.state, 'asking');
  t.c.run(() => done !== null);
  walked.add('approve');

  // States in order, then the pass.
  const order = t.ev.states.filter((s) => ['asking', 'proving', 'valid'].includes(s));
  assert.deepEqual(order, ['asking', 'proving', 'valid']);
  assert.equal(t.g.state, 'valid');
  assert.equal(t.g.code, 'OK');
  assert.match(t.g.words, /^Valid\. You hold an NFT of Logos Pioneers\. Until (\d\d:\d\d|tomorrow \d\d:\d\d)\.$/);
  assert.equal(t.ev.passed.length, 1);
  assert.equal(t.ev.passed[0], done);
  assert.equal(t.g.pass, done);

  // The pass object.
  assert.equal(done.valid, true);
  assert.equal(done.practice, false);
  assert.equal(done.collection, NETWORK.collection);
  assert.equal(done.collectionName, 'Logos Pioneers');
  assert.equal(done.validUntil - done.validFrom, 3600000);
  assert.equal(done.validFrom % 600000, 0);
  assert.ok(done.validFrom <= t.c.now() && t.c.now() < done.validUntil);
  assert.equal(done.proves, 'You hold an NFT of Logos Pioneers');
  assert.deepEqual(done.hides, ['Which NFT', 'Which account holds it', 'Your balances']);
  assert.match(done.txHash, /^[0-9a-f]{64}$/);
  assert.equal(typeof done.proof, 'object');

  // Every stage was shown, with plain words.
  const stages = [...new Set(t.ev.progress.map((p) => p.stage))];
  assert.deepEqual(stages, ['awaiting-approval', 'checking', 'proving', 'sending', 'waiting-for-block', 'verifying']);
  const words = t.ev.progress.map((p) => p.words);
  assert.ok(words.includes('Waiting for you in Logos Pioneers…'));
  assert.ok(words.some((w) => /^Proving on this computer · \d min of about 8$/.test(w)), words.join(' | '));
  assert.ok(words.includes('Sent · waiting for a block'));
  assert.ok(t.ev.progress.filter((p) => p.stage === 'proving').every((p) => p.state === 'proving'));

  // What the wallet was sent: exactly the five fields, the pinned ids, a fresh 64-hex nonce.
  const bodies = requestBodies(t.stub);
  assert.equal(bodies.length, 1);
  assert.deepEqual(Object.keys(bodies[0]).sort(), ['collection', 'nonce', 'program', 'purpose', 'ttl']);
  assert.equal(bodies[0].program, NETWORK.nftProgram);
  assert.equal(bodies[0].collection, NETWORK.collection);
  assert.equal(bodies[0].purpose, PURPOSE);
  assert.equal(bodies[0].ttl, 3600000);
  assert.match(bodies[0].nonce, /^[0-9a-f]{64}$/);

  // The wallet app was brought forward, by its own app name.
  assert.deepEqual(t.stub.log.opened, ['logos_pioneers']);

  // The wallet was only asked SDK calls; the chain was read through the app's backend only.
  const methods = new Set(t.stub.log.calls.map((c) => c.method));
  assert.deepEqual([...methods].sort(), ['get_config', 'membership_proof_status', 'request_membership_proof']);
  const reads = t.stub.log.backend.filter((b) => b.method === 'rpc').map((b) => b.args[0]);
  assert.deepEqual(reads, ['getAccountView', 'getLastBlockId', 'getBlock']);
  assert.equal(t.stub.log.backend.filter((b) => b.method === 'nonce').length, 1);
  allArgsText(t.stub);
});

test('prove(): every wallet outcome fails with its code and plain words, and no pass', () => {
  const cases = [
    ['reject', 'REJECTED'],
    ['request_expires', 'REQUEST_EXPIRED'],
    ['prover_missing', 'PROVER_MISSING'],
    ['not_member', 'NOT_A_MEMBER'],
    ['fee_reserve', 'FEE_RESERVE'],
    ['account_busy', 'ACCOUNT_BUSY'],
    ['out_of_memory', 'PROVER_OUT_OF_MEMORY'],
    ['wallet_offline', 'RPC_UNREACHABLE'],
    ['app_starting', 'NO_BACKEND'],
  ];
  for (const [scenario, code] of cases) {
    const t = walletGate(scenario);
    checkAndWait(t);
    assert.equal(proveAndWait(t), true);
    assert.equal(t.g.state, 'failed', scenario);
    assert.equal(t.g.code, code, scenario);
    assert.equal(t.ev.failed.length, 1, scenario);
    assert.equal(t.ev.failed[0].code, code);
    assert.equal(t.ev.failed[0].words, Gate.words(code, NAMES));
    assert.equal(t.g.words, t.ev.failed[0].words);
    assert.equal(t.ev.passed.length, 0);
    assert.equal(t.g.pass, null);
    allArgsText(t.stub);
    walked.add(scenario);
  }
  assert.equal(Gate.words('REJECTED', NAMES), 'You said no in Logos Pioneers. Nothing was proved.');
});

test('prove() with the wallet not able to prove fails before asking it anything', () => {
  for (const [scenario, code] of [['no_wallet', 'NO_WALLET'], ['wrong_network', 'WRONG_NETWORK'],
    ['old_wallet', 'UNSUPPORTED'], ['other_collection', 'UNSUPPORTED_COLLECTION']]) {
    const t = walletGate(scenario);
    proveAndWait(t);
    assert.equal(t.g.code, code, scenario);
    assert.equal(t.g.state, 'failed');
    assert.equal(requestBodies(t.stub).length, 0, scenario + ': no request made');
    assert.equal(t.stub.log.backend.filter((b) => b.method === 'nonce').length, 0);
  }
});

test('prover missing: the request waits with "needs its proving tools", then fails PROVER_MISSING; installing then works', () => {
  const missing = walletGate('prover_missing');
  checkAndWait(missing);
  assert.equal(missing.g.state, 'needs_prover');
  assert.equal(missing.g.words, 'Your wallet needs its proving tools (one download). Open Logos Pioneers to install them.');
  proveAndWait(missing);
  assert.ok(missing.ev.progress.some((p) => p.words === 'Logos Pioneers needs its proving tools first. Install them there, then approve.'));
  assert.equal(missing.g.code, 'PROVER_MISSING');

  const installing = walletGate('prover_installing');
  checkAndWait(installing);
  assert.equal(installing.g.code, 'PROVER_INSTALLING');
  proveAndWait(installing);
  assert.equal(installing.g.state, 'valid');
  assert.equal(installing.ev.passed.length, 1);
});

test('every verify outcome on the freshly made proof fails with its code; wrong app name gives BINDING_MISMATCH', () => {
  const cases = [
    ['chain_no_fact', 'NO_FACT'],
    ['chain_malformed', 'MALFORMED'],
    ['chain_mismatch', 'BINDING_MISMATCH'],
    ['chain_not_yet_valid', 'NOT_YET_VALID'],
    ['chain_expired', 'EXPIRED'],
    ['chain_down', 'RPC_UNAVAILABLE'],
    ['wrong_app_name', 'BINDING_MISMATCH'],
  ];
  for (const [scenario, code] of cases) {
    const t = walletGate(scenario);
    checkAndWait(t);
    proveAndWait(t);
    assert.equal(t.g.code, code, scenario);
    assert.equal(t.g.state, 'failed');
    assert.equal(t.ev.passed.length, 0, scenario);
    assert.ok(t.ev.progress.some((p) => p.stage === 'verifying'), scenario + ': the wallet said ready first');
    walked.add(scenario);
  }
});

test('a fresh proof is read again when the read fails or finds nothing yet, then given up after the retries', () => {
  const slow = walletGate('chain_slow');
  checkAndWait(slow);
  proveAndWait(slow);
  assert.equal(slow.g.state, 'valid');
  assert.equal(slow.ev.passed.length, 1);
  const views = (t) => t.stub.log.backend.filter((b) => b.method === 'rpc' && b.args[0] === 'getAccountView').length;
  assert.equal(views(slow), 3, 'failed once, nothing once, then the pass');
  walked.add('chain_slow');

  for (const [scenario, code] of [['chain_down', 'RPC_UNAVAILABLE'], ['chain_no_fact', 'NO_FACT']]) {
    const t = walletGate(scenario);
    checkAndWait(t);
    proveAndWait(t);
    assert.equal(t.g.code, code);
    assert.equal(views(t), 1 + Gate.CHAIN_RETRIES, scenario + ': read ' + (1 + Gate.CHAIN_RETRIES) + ' times');
    assert.ok(t.ev.progress.filter((p) => p.stage === 'verifying').length >= 1);
  }
  // Wrong answers are not read again.
  const wrong = walletGate('chain_mismatch');
  checkAndWait(wrong);
  proveAndWait(wrong);
  assert.equal(views(wrong), 1);

  // stop() ends the re-reads.
  const stopped = walletGate('chain_no_fact');
  checkAndWait(stopped);
  stopped.g.prove({}, {});
  stopped.c.run(() => stopped.g.stage === 'verifying');
  stopped.c.run(() => views(stopped) >= 2);
  stopped.g.stop();
  const before = views(stopped);
  stopped.c.advance(60000);
  assert.equal(views(stopped), before);
  assert.equal(stopped.ev.failed.length, 0);
});

test('cancel(): Stop while waiting withdraws the request; in flight it is withdrawn on arrival; not after approval', () => {
  // Waiting in the wallet.
  const t = walletGate('wait');
  checkAndWait(t);
  t.g.prove({}, {});
  t.c.run(() => t.g.stage === 'awaiting-approval');
  assert.equal(t.g.state, 'asking');
  let withdrawn = null;
  assert.equal(t.g.cancel((w) => { withdrawn = w; }), true);
  t.c.run(() => withdrawn !== null);
  assert.equal(withdrawn, true);
  assert.equal(t.g.code, 'CANCELLED');
  assert.equal(t.g.state, 'failed');
  assert.equal(t.stub.requests[0].cancelled, true);
  const polls = t.stub.log.calls.filter((c) => c.method === 'membership_proof_status').length;
  t.c.advance(30000);
  assert.equal(t.stub.log.calls.filter((c) => c.method === 'membership_proof_status').length, polls, 'no polling after Stop');
  assert.equal(t.ev.failed[0].words, 'You stopped the request. Nothing was proved.');
  walked.add('wait');

  // Stop before the request reached the wallet.
  const early = walletGate('wait');
  checkAndWait(early);
  early.g.prove({}, {});
  assert.equal(early.g.cancel(), true);
  assert.equal(early.g.code, 'CANCELLED');
  early.c.advance(5000);
  assert.equal(early.stub.requests.length <= 1, true);
  if (early.stub.requests.length) assert.equal(early.stub.requests[0].cancelled, true, 'a late request is taken back');
  assert.equal(early.ev.passed.length, 0);

  // Nobody waits forever: the wallet drops it after 10 minutes.
  const left = walletGate('wait');
  checkAndWait(left);
  proveAndWait(left);
  assert.equal(left.g.code, 'REQUEST_EXPIRED');

  // Not once approved.
  const busy = walletGate('approve');
  checkAndWait(busy);
  busy.g.prove({}, {});
  busy.c.run(() => busy.g.state === 'proving');
  assert.equal(busy.g.cancel(), false);
  busy.c.run(() => busy.g.state === 'valid');
  assert.equal(busy.ev.passed.length, 1);
});

test('replaced pass: verify() says REPLACED, the pass ends, and the gate is ready to ask again', () => {
  const t = walletGate('replaced');
  checkAndWait(t);
  proveAndWait(t);
  assert.equal(t.g.state, 'valid');
  const pass = t.g.pass;
  let r = null;
  t.g.verify(pass, (x) => { r = x; });
  t.c.run(() => r !== null);
  assert.deepEqual({ valid: r.valid, code: r.code }, { valid: false, code: 'REPLACED' });
  assert.equal(r.words, 'Replaced by a newer proof from your wallet. Ask again.');
  assert.equal(t.ev.ended.length, 1);
  assert.equal(t.ev.ended[0].code, 'REPLACED');
  assert.equal(t.g.pass, null);
  assert.equal(t.g.state, 'ready');
  assert.equal(t.g.words, r.words);
  walked.add('replaced');
});

test('a pass ends on its own when its time is up (ended EXPIRED), and verify() then says EXPIRED', () => {
  const t = walletGate('ends_soon');
  checkAndWait(t);
  proveAndWait(t);
  assert.equal(t.g.state, 'valid');
  const pass = t.g.pass;
  t.c.advance(7000);
  assert.equal(t.ev.ended.length, 0);
  t.c.advance(2000);
  assert.equal(t.ev.ended.length, 1);
  assert.equal(t.ev.ended[0].code, 'EXPIRED');
  assert.equal(t.ev.ended[0].words, 'Your pass has ended. Ask again for a new one.');
  assert.equal(t.g.pass, null);
  assert.equal(t.g.state, 'ready');
  let r = null;
  t.g.verify(pass, (x) => { r = x; });
  t.c.run(() => r !== null);
  assert.equal(r.code, 'EXPIRED');
  walked.add('ends_soon');
});

test('verify() of a good pass is valid; of a pass for another app, a broken pass or nothing, no chain read', () => {
  const t = walletGate('approve');
  checkAndWait(t);
  proveAndWait(t);
  const pass = t.g.pass;
  const verify = (p) => { let r = null; t.g.verify(p, (x) => { r = x; }); t.c.run(() => r !== null); return r; };
  const good = verify(pass);
  assert.equal(good.valid, true);
  assert.equal(good.code, 'OK');
  assert.equal(good.validUntil, pass.validUntil);
  const chainReads = () => t.stub.log.backend.filter((b) => b.method === 'rpc').length;
  const reads = chainReads();
  assert.equal(verify(null).code, 'MALFORMED');
  assert.equal(verify({ proof: { v: 2 } }).code, 'MALFORMED');
  assert.equal(verify(JSON.parse(JSON.stringify({ ...pass, proof: { ...pass.proof, app: 'other_ui' } }))).code, 'BINDING_MISMATCH');
  assert.equal(verify({ ...pass, proof: { ...pass.proof, practice: true } }).code, 'BINDING_MISMATCH');
  assert.equal(chainReads(), reads, 'refused without reading the chain');
  assert.equal(t.g.pass, pass, 'checking another app\'s pass does not end the one held');
  const tampered = verify({ ...pass, proof: { ...pass.proof, purpose: 'Something else' } });
  assert.equal(tampered.code, 'REPLACED');
  assert.equal(t.g.pass, pass, 'a different pass object does not end the one held');
});

test('remember: the pass is kept, checked again on the next open, and dropped when it has ended', () => {
  const c = clock();
  const stub = Stub.create({ scenario: 'approve', app: APP, later: c.later, now: c.now });
  const first = walletGate('approve', { clock: c, stub, options: { remember: true } });
  checkAndWait(first);
  proveAndWait(first);
  const key = 'members-gate/v1/pass/' + NETWORK.collection;
  assert.ok(stub.kept[key], 'kept in the app\'s backend');
  first.g.stop();

  // Reopen: valid again without a new proof.
  const second = walletGate('approve', { clock: c, stub, options: { remember: true } });
  checkAndWait(second);
  assert.equal(second.g.state, 'valid');
  assert.equal(second.ev.passed.length, 1);
  assert.equal(second.ev.passed[0].validUntil, first.ev.passed[0].validUntil);
  assert.equal(requestBodies(stub).length, 1, 'no second request');
  assert.match(second.g.words, /^Valid\. .* Until /);

  // Forget pass.
  second.g.forget();
  assert.equal(second.g.pass, null);
  assert.equal(second.g.state, 'ready');
  c.advance(100);
  assert.equal(stub.kept[key], undefined);

  // Reopen after the pass was replaced: ended, kept copy dropped.
  const c2 = clock();
  const stub2 = Stub.create({ scenario: 'replaced', app: APP, later: c2.later, now: c2.now });
  const a = walletGate('replaced', { clock: c2, stub: stub2, options: { remember: true } });
  checkAndWait(a);
  proveAndWait(a);
  a.g.stop();
  const b = walletGate('replaced', { clock: c2, stub: stub2, options: { remember: true } });
  checkAndWait(b);
  assert.equal(b.ev.passed.length, 0);
  assert.equal(b.ev.ended.length, 1);
  assert.equal(b.ev.ended[0].code, 'REPLACED');
  assert.equal(b.g.state, 'ready');
  c2.advance(100);
  assert.equal(stub2.kept[key], undefined);

  // Reopen with no network: no pass given, the kept copy stays for later.
  const c3 = clock();
  const stub3 = Stub.create({ scenario: 'approve', app: APP, later: c3.later, now: c3.now });
  const x = walletGate('approve', { clock: c3, stub: stub3, options: { remember: true } });
  checkAndWait(x);
  proveAndWait(x);
  x.g.stop();
  const y = walletGate('approve', { clock: c3, stub: stub3, options: { remember: true, rpc: (m, p, done) => done('offline') } });
  checkAndWait(y);
  assert.equal(y.ev.passed.length, 0);
  assert.equal(y.ev.ended.length, 0);
  assert.equal(y.g.state, 'ready');
  assert.equal(y.g.words, Gate.words('RPC_UNAVAILABLE'));
  assert.ok(stub3.kept[key]);
});

test('prove() refuses while busy or holding a pass, and APP_SETUP names the developer\'s mistake', () => {
  const t = walletGate('approve');
  checkAndWait(t);
  assert.equal(t.g.prove({}, {}), true);
  assert.equal(t.g.prove({}, {}), false, 'already asking');
  t.c.run(() => t.g.state === 'valid');
  assert.equal(t.g.prove({}, {}), false, 'a pass is held: forget it first');

  const setups = [
    [{ purpose: '' }, /purpose is empty/],
    [{ purpose: 'x'.repeat(121) }, /longer than 120/],
    [{ purpose: 'two\nlines' }, /control characters/],
    [{ ttl: '2h' }, /ttl must be/],
  ];
  for (const [opts, why] of setups) {
    const s = walletGate('approve');
    let e = null;
    s.g.prove(opts, { failed: (x) => { e = x; } });
    assert.equal(e.code, 'APP_SETUP');
    assert.match(e.detail, why);
    assert.equal(e.words, "This app isn't set up to ask for a proof. Tell the app's maker.");
    assert.equal(s.stub.log.calls.length, 0, 'nothing asked');
  }
  const noApp = walletGate('approve', { options: { app: '' } });
  let e2 = null;
  noApp.g.prove({}, { failed: (x) => { e2 = x; } });
  assert.equal(e2.code, 'APP_SETUP');
  assert.match(e2.detail, /metadata\.json/);
  // 120 characters, some outside the BMP, is fine.
  const long = walletGate('approve');
  proveAndWait(long, { purpose: '🔑'.repeat(120) });
  assert.equal(long.g.state, 'valid');
});

test('a purpose with bidirectional controls is APP_SETUP before anything is asked; plain right-to-left text is fine', () => {
  // The nine code points Logos Pioneers core 0.7.0 refuses (sdk.rs has_bidi_control).
  const bidi = [0x202a, 0x202b, 0x202c, 0x202d, 0x202e, 0x2066, 0x2067, 0x2068, 0x2069];
  for (const cp of bidi) {
    const s = walletGate('approve');
    let e = null;
    s.g.prove({ purpose: 'Open the ' + String.fromCharCode(cp) + 'lounge' }, { failed: (x) => { e = x; } });
    assert.equal(e.code, 'APP_SETUP', cp.toString(16));
    assert.match(e.detail, /bidirectional control characters/);
    assert.equal(s.stub.log.calls.length, 0, 'nothing asked');
  }
  // Its neighbours are not refused: plain Arabic and Hebrew, a right-to-left mark, a zero-width joiner.
  for (const purpose of ['افتح صالة الأعضاء', 'פתח את הטרקלין', 'Open \u200fthe lounge', 'Open the\u200d lounge', 'Open \u2065the lounge']) {
    const ok = walletGate('approve');
    proveAndWait(ok, { purpose });
    assert.equal(ok.g.state, 'valid', JSON.stringify(purpose));
  }
});

test('practice mode: Gate.create({practice}) runs the same path, marks the pass, and keeps it apart', () => {
  const c = clock();
  const kept = {};
  const ev = [];
  const g = Gate.create({
    app: APP, purpose: PURPOSE, ttl: '6h', practice: true, remember: true, later: c.later, now: c.now,
    onPassed: (p) => ev.push(p),
  });
  assert.equal(g.practice, true);
  assert.equal(g.scenario, 'approve');
  let w = null;
  g.check((x) => { w = x; });
  c.run(() => w !== null);
  assert.equal(w.state, 'ready');
  let pass = null;
  const t0 = c.now();
  g.prove({}, { done: (p) => { pass = p; } });
  c.run(() => pass !== null);
  assert.ok(c.now() - t0 <= 8000, 'about 5 s in practice');
  assert.equal(pass.practice, true);
  assert.equal(pass.validUntil - pass.validFrom, 21600000);
  assert.equal(ev.length, 1);

  // A real gate never accepts a practice pass, and reads nothing to say so.
  let reads = 0;
  const real = Gate.create({ app: APP, later: c.later, now: c.now, rpc: (m, p, done) => { reads++; done('no'); } });
  let r = null;
  real.verify(pass, (x) => { r = x; });
  c.run(() => r !== null);
  assert.equal(r.code, 'BINDING_MISMATCH');
  assert.equal(reads, 0);

  // A named scenario.
  const rej = Gate.create({ app: APP, purpose: PURPOSE, practice: 'reject', later: c.later, now: c.now });
  let e = null;
  rej.prove({}, { failed: (x) => { e = x; } });
  c.run(() => e !== null);
  assert.equal(e.code, 'REJECTED');
  assert.ok(Gate.SCENARIOS.includes('reject'));
});

test('without a timer, the gate says how to set it up instead of hanging', () => {
  const saved = globalThis.setTimeout;
  globalThis.setTimeout = undefined;
  try {
    const g = Gate.create({ app: APP, purpose: PURPOSE, practice: true });
    let w = null;
    g.check((x) => { w = x; });
    assert.equal(w.state, 'failed');
    assert.equal(w.code, 'APP_SETUP');
  } finally {
    globalThis.setTimeout = saved;
  }
});

test('every practice scenario was walked by a test above', () => {
  const missing = Stub.SCENARIOS.filter((s) => !walked.has(s));
  assert.deepEqual(missing, []);
  assert.equal(Stub.SCENARIOS.length, Object.keys(Stub.ABOUT).length);
  for (const s of Stub.SCENARIOS) assert.ok(Stub.ABOUT[s].length > 10);
});

test('every code has plain words; none uses jargon or private details', () => {
  const design = ['NO_WALLET', 'NEEDS_PROVER', 'PROVER_MISSING', 'WRONG_NETWORK', 'UNSUPPORTED_COLLECTION',
    'REJECTED', 'REQUEST_EXPIRED', 'CANCELLED', 'NOT_A_MEMBER', 'FEE_RESERVE', 'ACCOUNT_BUSY',
    'PROVER_OUT_OF_MEMORY', 'RPC_UNREACHABLE', 'NO_FACT', 'BINDING_MISMATCH', 'NOT_YET_VALID', 'EXPIRED',
    'RPC_UNAVAILABLE', 'MALFORMED', 'NOT_AUTHORIZED', 'OK', 'REPLACED'];
  for (const c of design) assert.ok(Gate.CODES.includes(c), c);
  // The verifier's nine outcomes all have words.
  for (const c of ['OK', 'NO_FACT', 'MALFORMED', 'BINDING_MISMATCH', 'NOT_YET_VALID', 'EXPIRED', 'NOT_AUTHORIZED', 'RPC_UNAVAILABLE', 'NOT_A_MEMBER']) {
    assert.ok(Gate.CODES.includes(c), c);
  }
  const jargon = /nullifier|binding|slot|nonce|commitment|context|\bRPC\b|zone|module|gate id|request id|\{|\}|[\\/](?:Users|home)[\\/]|\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}\b|recovery words|password/i;
  const all = Gate.CODES.map((c) => Gate.words(c)).concat(Object.keys(Words.STEPS).map((s) => Words.step(s, 300)), Words.HIDES);
  for (const w of all) {
    assert.ok(w.length > 3 && w.length < 140, w);
    assert.ok(!jargon.test(w), 'jargon or private detail in: ' + w);
  }
  assert.equal(Gate.words('NO_SUCH_CODE'), 'Something went wrong. Try again.');
  // Short of test LEZ: the person is sent to Logos Pioneers' Get a top-up button.
  assert.equal(Gate.words('FEE_RESERVE', NAMES), "Your wallet doesn't have enough test LEZ for the network fee. Press Get a top-up in Logos Pioneers, then try again.");
  assert.equal(Gate.words('NOT_A_MEMBER', { collection: 'Club', wallet: 'Names' }), 'Your wallet has no Club NFT to prove with. Claim one in Names first.');
  assert.equal(Words.step('proving', 0), 'Proving on this computer · about 8 min');
  assert.equal(Words.step('proving', 185), 'Proving on this computer · 3 min of about 8');
  assert.equal(Words.step('proving', 600), 'Proving on this computer · 10 min (it can take longer)');
  assert.equal(Words.step('something-new'), 'Logos Pioneers is working on it…');
  const today = new Date(2026, 11, 26, 9, 0).getTime();
  assert.equal(Words.until(new Date(2026, 11, 26, 14, 0).getTime(), today), '14:00');
  assert.equal(Words.until(new Date(2026, 11, 27, 8, 5).getTime(), today), 'tomorrow 08:05');
  assert.equal(Words.validLine('Logos Pioneers', new Date(2026, 11, 26, 14, 0).getTime(), today),
    'Valid. You hold an NFT of Logos Pioneers. Until 14:00.');
});
