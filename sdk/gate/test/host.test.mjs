// SPDX-License-Identifier: MIT OR Apache-2.0
// gate.mjs against hand-made Basecamp bridges and wallets that answer in ways the practice
// wallet doesn't: request-time refusals, busy and unclear answers, a wallet that adds fields
// or leaves some out, unknown codes, Names as the second wallet, the channel given as the
// zone, the old callModule bridge, a backend that answers at once, a backend that repeats
// its random number, and wallets that aren't installed (Basecamp answers by timeout). No
// XMLHttpRequest is ever made.

import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';

import * as Gate from '../gate.mjs';
import * as Stub from '../stub.mjs';
import { NETWORK } from '../network.mjs';
import * as Words from '../words.mjs';
import { APP, PURPOSE, clock } from './helpers.mjs';

let savedXhr;
before(() => {
  savedXhr = globalThis.XMLHttpRequest;
  globalThis.XMLHttpRequest = function NoXhr() { throw new Error('the gate must never make an XMLHttpRequest'); };
});
after(() => { globalThis.XMLHttpRequest = savedXhr; });

const env = (value) => JSON.stringify({ success: true, value, error: null });
const refuse = (error) => JSON.stringify({ success: false, value: null, error });

/**
 * A practice wallet whose answers a test can replace: `answer(module, method, args)` returns
 * raw text to send instead, a function that edits the practice wallet's raw answer, or
 * undefined to let the practice wallet answer.
 */
function custom(answer, scenario = 'approve', extra = {}) {
  const c = clock();
  const stub = Stub.create({ scenario, app: APP, later: c.later, now: c.now });
  const sent = [];
  const bridge = {
    ...stub.bridge,
    callModuleAsync(module, method, args, cb, ms) {
      sent.push({ module, method, args });
      for (const a of args) assert.equal(typeof a, 'string', method + ': every argument is text');
      const raw = answer(module, method, args, stub);
      if (typeof raw === 'string') { c.later(() => cb(raw), 5); return; }
      if (typeof raw === 'function') { stub.bridge.callModuleAsync(module, method, args, (r) => cb(raw(r)), ms); return; }
      stub.bridge.callModuleAsync(module, method, args, cb, ms);
    },
  };
  const ev = { failed: [], passed: [] };
  const g = Gate.create({
    app: APP, purpose: PURPOSE, bridge, backend: stub.backend, later: c.later, now: c.now, pollMs: 250,
    onFailed: (e) => ev.failed.push(e), onPassed: (p) => ev.passed.push(p), ...extra,
  });
  return { g, c, stub, sent, ev };
}

function prove(t) {
  let end = null;
  t.g.prove({}, { done: (p) => { end = { pass: p }; }, failed: (e) => { end = { error: e }; } });
  t.c.run(() => end !== null);
  return end;
}

test('request-time refusals: a code in the wallet\'s words is used, other refusals are REFUSED', () => {
  const unsupported = custom((m, method) => method === 'request_membership_proof'
    ? refuse('UNSUPPORTED_COLLECTION: this wallet proves only Logos Pioneers') : undefined);
  const e1 = prove(unsupported).error;
  assert.equal(e1.code, 'UNSUPPORTED_COLLECTION');
  assert.equal(e1.words, "Logos Pioneers can't prove membership of this collection yet.");

  const tooMany = custom((m, method) => method === 'request_membership_proof'
    ? refuse('This app already has too many requests waiting for approval.') : undefined);
  const e2 = prove(tooMany).error;
  assert.equal(e2.code, 'REFUSED');
  assert.match(e2.detail, /too many requests/);
});

test('request-time refusals with a code of their own (core 0.7.0) are REFUSED, in words for that code', () => {
  const cases = [
    ['BAD_REQUEST: purpose is plain text of at most 120 characters',
      "Logos Pioneers couldn't read this app's request, so nothing was asked. Tell the app's maker."],
    ['TOO_MANY_REQUESTS: This app already has too many requests waiting for approval.',
      'This app already has requests waiting in Logos Pioneers. Answer them there, or wait 10 minutes, then try again.'],
    ['UNKNOWN_CALLER: Caller could not be identified.',
      "Logos Pioneers couldn't tell which app is asking, so nothing was asked. Tell the app's maker."],
  ];
  for (const [text, words] of cases) {
    const t = custom((m, method) => method === 'request_membership_proof' ? refuse(text) : undefined);
    const e = prove(t).error;
    assert.equal(e.code, 'REFUSED', text);
    assert.equal(e.words, words);
    assert.equal(e.detail, text, 'the wallet\'s own text is kept for the developer');
    assert.ok(Gate.CODES.includes(e.code));
  }
  // The code the text starts with wins over one it mentions later.
  const mentions = custom((m, method) => method === 'request_membership_proof'
    ? refuse('BAD_REQUEST: a membership proof request has no field NOT_A_MEMBER') : undefined);
  const e2 = prove(mentions).error;
  assert.equal(e2.code, 'REFUSED');
  assert.match(e2.words, /couldn't read this app's request/);
  // A code the gate doesn't know, at the start: REFUSED in its usual words.
  const unknown = custom((m, method) => method === 'request_membership_proof' ? refuse('SOMETHING_NEW: no.') : undefined);
  assert.equal(prove(unknown).error.words, 'Logos Pioneers turned the request down. Try again, or update Logos Pioneers.');
  // An older wallet's text with a known code inside it still gives that code.
  const older = custom((m, method) => method === 'request_membership_proof'
    ? refuse('Refused (UNSUPPORTED_COLLECTION): this wallet proves only Logos Pioneers') : undefined);
  assert.equal(prove(older).error.code, 'UNSUPPORTED_COLLECTION');
});

test('NOT_LANDED and INTERNAL end as WALLET_FAILED, each in words of its own, the code kept in detail', () => {
  const cases = [
    ['NOT_LANDED', "Your wallet sent the proof, but it never reached the network, so it can't be used. Try again."],
    ['INTERNAL', 'Something went wrong inside Logos Pioneers, so nothing was proved. Wait a minute, then try again.'],
  ];
  for (const [code, words] of cases) {
    const t = custom((m, method, args) => method === 'membership_proof_status'
      ? env({ request: args[0], kind: 'membership_proof', state: 'failed', status: { state: 'failed', code, plain_message: 'It stopped.' } })
      : undefined);
    const e = prove(t).error;
    assert.equal(e.code, 'WALLET_FAILED', code);
    assert.equal(e.words, words);
    assert.equal(e.detail, code + ': It stopped.');
  }
  // Those words only under the code they belong to.
  assert.equal(Words.walletWords('REFUSED', 'NOT_LANDED'), Gate.words('REFUSED'));
  assert.equal(Words.walletWords('WALLET_FAILED', ''), Gate.words('WALLET_FAILED'));
  for (const [c, as] of Object.entries(Words.WALLET_CODE_AS)) {
    assert.ok(Gate.CODES.includes(as), as);
    assert.ok(!Gate.CODES.includes(c), c + ' is a wallet code, not one of the gate\'s');
    assert.ok(Words.WALLET_WORDS[c].length < 140, c);
  }
});

test('busy is asked again; an unclear answer to the request is never sent twice', () => {
  let busyLeft = 2;
  const busy = custom((m, method) => (method === 'request_membership_proof' && busyLeft-- > 0)
    ? JSON.stringify({ busy: true }) : undefined);
  assert.ok(prove(busy).pass, 'busy twice, then taken');
  assert.equal(busy.sent.filter((s) => s.method === 'request_membership_proof').length, 3);

  const alwaysBusy = custom((m, method) => method === 'request_membership_proof' ? JSON.stringify({ busy: true }) : undefined);
  assert.equal(prove(alwaysBusy).error.code, 'WALLET_BUSY');

  const unclear = custom((m, method) => method === 'request_membership_proof' ? 'something odd' : undefined);
  const e = prove(unclear).error;
  assert.equal(e.code, 'WALLET_UNCLEAR');
  assert.equal(e.words, "Logos Pioneers didn't answer, so it may have your request. Look in Logos Pioneers before asking again.");
  assert.equal(unclear.sent.filter((s) => s.method === 'request_membership_proof').length, 1, 'not sent twice');
});

test('the wallet stops answering while the request is open: NO_ANSWER', () => {
  let polls = 0;
  const gone = custom((m, method) => (method === 'membership_proof_status' && ++polls > 2) ? 'module not loaded: ' + m : undefined, 'wait');
  const e = prove(gone).error;
  assert.equal(e.code, 'NO_ANSWER');
  assert.equal(e.words, 'Logos Pioneers stopped answering. Open it to see your request, then try again.');
});

test('a ready proof with extra fields is trimmed and checks out; one missing a field is MALFORMED', () => {
  const withProof = (edit) => (m, method) => {
    if (method !== 'membership_proof_status') return undefined;
    return (raw) => {
      const rec = JSON.parse(raw);
      if (rec.value && rec.value.status && rec.value.status.proof) edit(rec.value.status.proof);
      return JSON.stringify(rec);
    };
  };
  const extra = custom(withProof((p) => Object.assign(p, { slot_account: 'x', block: 9, pay_net_debit: '1', refund_pending: false, dry_run_reserve: '2' })));
  assert.ok(prove(extra).pass, 'valid');
  assert.deepEqual(Object.keys(Gate.canonicalProof({ gate: NETWORK.gate, slot: 'a'.repeat(64), not_before: 600000, expires_at: 4200000, tx_hash: 'b'.repeat(64), block: 1 })).sort(),
    ['expires_at', 'gate', 'not_before', 'slot', 'tx_hash']);

  const missing = custom(withProof((p) => { delete p.tx_hash; }));
  assert.equal(prove(missing).error.code, 'MALFORMED');
  const badSlot = custom(withProof((p) => { p.slot = 'xyz'; }));
  assert.equal(prove(badSlot).error.code, 'MALFORMED');
  const otherGate = custom(withProof((p) => { p.gate = NETWORK.nftProgram; }));
  assert.equal(prove(otherGate).error.code, 'BINDING_MISMATCH');
});

test('unknown wallet codes end as WALLET_FAILED with the code kept for the developer', () => {
  const t = custom((m, method, args) => {
    if (method !== 'membership_proof_status') return undefined;
    return env({ request: args[0], kind: 'membership_proof', state: 'failed', status: { state: 'failed', code: 'SOMETHING_NEW', plain_message: 'A new\nreason.' } });
  });
  const e = prove(t).error;
  assert.equal(e.code, 'WALLET_FAILED');
  assert.equal(e.words, "Logos Pioneers couldn't make the proof. Try again.");
  assert.equal(e.detail, 'SOMETHING_NEW: A new reason.');
  for (const code of ['OUT_OF_WINDOW', 'NOT_STARTED', 'NOT_KEPT', 'GATE_NOT_PINNED', 'UNEXPECTED_OUTCOME', 'PROOF_ON_ITS_WAY']) {
    const k = custom((m, method, args) => method === 'membership_proof_status'
      ? env({ request: args[0], state: 'failed', status: { state: 'failed', code } }) : undefined);
    assert.equal(prove(k).error.code, code);
  }
});

test('the zone id is compared, never the channel; Names is asked second and launched by its own app', () => {
  const channel = custom((m, method, args, stub) => {
    if (method !== 'get_config') return undefined;
    return env({ zone: { zone_id: '04'.repeat(32), channel: '04'.repeat(32) }, features: ['membership_proof'],
      wallet_sdk: { name: 'names-wallet', version: '1.1', app: 'logos_pioneers' },
      membership_proof: { gate: NETWORK.gate, collections: [NETWORK.collection], prover: 'ready' } });
  });
  let w = null;
  channel.g.check((x) => { w = x; });
  channel.c.run(() => w !== null);
  assert.equal(w.state, 'wrong_network');

  const names = custom((m, method) => {
    if (m === 'logos_pioneers_core') return 'module not loaded: logos_pioneers_core';
    if (m === 'names' && method === 'get_config') {
      return env({ zone: { zone_id: NETWORK.zoneId }, features: ['membership_proof'],
        wallet_sdk: { name: 'names-wallet', version: '1.1', app: 'names_ui' },
        membership_proof: { gate: NETWORK.gate, collections: [NETWORK.collection], prover: 'ready' } });
    }
    if (m === 'names' && method === 'request_membership_proof') return env({ request: 'n1', state: 'pending', status: { state: 'awaiting-approval' } });
    if (m === 'names' && method === 'membership_proof_status') return env({ request: 'n1', state: 'rejected', status: { state: 'rejected' } });
    return undefined;
  });
  w = null;
  names.g.check((x) => { w = x; });
  names.c.run(() => w !== null);
  assert.equal(w.state, 'ready');
  assert.equal(w.words, 'Names found. Ready.');
  const e = prove(names).error;
  assert.equal(e.code, 'REJECTED');
  assert.equal(e.words, 'You said no in Names. Nothing was proved.');
  assert.deepEqual(names.stub.log.opened, ['names_ui'], 'Names is brought forward by its own app');

  // A Names build that predates the SDK declaration (1.0) can't prove.
  const old = custom((m, method) => {
    if (m === 'logos_pioneers_core') return 'module not loaded: logos_pioneers_core';
    if (m === 'names' && method === 'get_config') return env({ features: ['nft_list'], zone: { channel: '04'.repeat(32) } });
    return undefined;
  });
  w = null;
  old.g.check((x) => { w = x; });
  old.c.run(() => w !== null);
  assert.equal(w.state, 'unsupported');
  assert.equal(w.words, "Update Names: this version can't prove membership for other apps yet.");
});

test('a wallet that needs its tools is shown before one on another network; nothing installed is NO_WALLET', () => {
  const t = custom((m, method) => {
    if (method !== 'get_config') return undefined;
    if (m === 'logos_pioneers_core') return env({ zone: { zone_id: 'ab'.repeat(32) }, features: ['membership_proof'], wallet_sdk: { name: 'names-wallet', version: '1.1', app: 'logos_pioneers' }, membership_proof: { gate: NETWORK.gate, collections: [NETWORK.collection], prover: 'ready' } });
    return env({ zone: { zone_id: NETWORK.zoneId }, features: ['membership_proof'], wallet_sdk: { name: 'names-wallet', version: '1.1', app: 'names_ui' }, membership_proof: { gate: NETWORK.gate, collections: [NETWORK.collection], prover: 'missing' } });
  });
  let w = null;
  t.g.check((x) => { w = x; });
  t.c.run(() => w !== null);
  assert.equal(w.state, 'needs_prover');
  assert.equal(w.words, 'Your wallet needs its proving tools (one download). Open Names to install them.');

  const none = custom(() => 'module not loaded');
  w = null;
  none.g.check((x) => { w = x; });
  none.c.run(() => w !== null);
  assert.equal(w.code, 'NO_WALLET');
  assert.equal(w.words, "No wallet found. Install Logos Pioneers from Basecamp's package list, then open this app again.");
});

test('the old callModule bridge and a backend that answers at once both work', () => {
  const c = clock();
  const stub = Stub.create({ scenario: 'approve', app: APP, later: c.later, now: c.now });
  const bridge = {
    callModule(module, method, args) {
      let raw = '';
      stub.bridge.callModuleAsync(module, method, args, (r) => { raw = r; });
      c.run(() => raw !== '', 1000);
      return raw;
    },
    request: stub.bridge.request,
  };
  // A backend that answers synchronously (no pending replies, no watch).
  const direct = {
    rpc(method, paramsJson) {
      let text = '';
      stub.backend.rpc(method, paramsJson).run((t) => { text = t; }, () => {});
      return text;
    },
    nonce() { return JSON.stringify({ nonce: 'C'.repeat(64) }); },
    keep() { return ''; },
    recall() { return ''; },
  };
  let pass = null;
  const g = Gate.create({ app: APP, purpose: PURPOSE, bridge, backend: direct, later: c.later, now: c.now, pollMs: 250 });
  g.prove({}, { done: (p) => { pass = p; } });
  c.run(() => pass !== null);
  assert.ok(pass);
  assert.equal(pass.proof.nonce, 'c'.repeat(64), 'nonce as JSON, lower-cased');
});

test('a backend that repeats its random number, or gives none, stops the request (NO_BACKEND)', () => {
  const c = clock();
  const stub = Stub.create({ scenario: 'approve', app: APP, later: c.later, now: c.now });
  const fixed = 'd'.repeat(64);
  const errors = [];
  const g = Gate.create({
    app: APP, purpose: PURPOSE, bridge: stub.bridge, backend: stub.backend, later: c.later, now: c.now, pollMs: 250,
    nonce: (done) => done(null, fixed), onFailed: (e) => errors.push(e),
  });
  let pass = null;
  g.prove({}, { done: (p) => { pass = p; } });
  c.run(() => pass !== null);
  g.forget();
  let e = null;
  g.prove({}, { failed: (x) => { e = x; } });
  c.run(() => e !== null);
  assert.equal(e.code, 'NO_BACKEND');
  assert.equal(e.words, 'This app is still starting. Wait a moment, then try again.');

  for (const bad of ['', 'not hex', 'ab', null]) {
    const h = Gate.create({ app: APP, purpose: PURPOSE, bridge: stub.bridge, later: c.later, now: c.now, nonce: (done) => done(null, bad) });
    let x = null;
    h.prove({}, { failed: (y) => { x = y; } });
    c.run(() => x !== null);
    assert.equal(x.code, 'NO_BACKEND', String(bad));
  }
});

test('the backend\'s rpc answer forms: {result}, {error}, a JSON-RPC body, and nonsense', () => {
  const c = clock();
  const stub = Stub.create({ scenario: 'approve', app: APP, later: c.later, now: c.now });
  const shapes = [
    [(m, t) => t, 'OK'],
    [(m, t) => JSON.stringify({ jsonrpc: '2.0', id: 1, ...JSON.parse(t) }), 'OK'],
    [() => JSON.stringify({ error: { message: 'down' } }), 'RPC_UNAVAILABLE'],
    [() => 'not json', 'RPC_UNAVAILABLE'],
    [() => JSON.stringify({ nothing: true }), 'RPC_UNAVAILABLE'],
  ];
  for (const [shape, code] of shapes) {
    const backend = {
      ...stub.backend,
      rpc(method, paramsJson) {
        const p = stub.backend.rpc(method, paramsJson);
        return { practiceReply: true, run: (done, no) => p.run((t) => done(shape(method, t)), no) };
      },
    };
    let end = null;
    const g = Gate.create({ app: APP, purpose: PURPOSE, bridge: stub.bridge, backend, later: c.later, now: c.now, pollMs: 250 });
    g.prove({}, { done: () => { end = 'OK'; }, failed: (e) => { end = e.code; } });
    c.run(() => end !== null);
    assert.equal(end, code);
  }
});

// ── Finding the wallet when some aren't installed ──
// Basecamp 0.4.2 answers a call to a module that isn't installed only when the call times out,
// with {"error":"timeout"} (seen in a real run), and has no call that says what is installed.

const PIONEERS = 'logos_pioneers_core';
const NAMES_MODULE = 'names';
const readyConfig = (app, prover = 'ready') => env({ zone: { zone_id: NETWORK.zoneId }, features: ['membership_proof'],
  wallet_sdk: { name: 'names-wallet', version: '1.1', app },
  membership_proof: { gate: NETWORK.gate, collections: [NETWORK.collection], prover } });

/**
 * Basecamp with only some wallets installed. `answers[module]` is 'practice' (the practice
 * wallet answers, after 20 ms), or a function (method, args) giving raw text (after `delays[module]`
 * ms, default 5), 'practice', or undefined for no answer; a module not listed, or no answer, gets
 * Basecamp's timeout when the call's own time runs out. `bridgeKind: 'silent'` answers nothing
 * at all, ever.
 */
function basecamp(answers, scenario = 'approve', bridgeKind = '', delays = {}) {
  const c = clock();
  const stub = Stub.create({ scenario, app: APP, later: c.later, now: c.now });
  const sent = [];
  const bridge = {
    ...stub.bridge,
    callModuleAsync(module, method, args, cb, ms) {
      sent.push({ module, method, at: c.now() });
      if (bridgeKind === 'silent') return;
      const a = answers[module];
      const raw = typeof a === 'function' ? a(method, args) : a;
      if (raw === 'practice') { stub.bridge.callModuleAsync(module, method, args, cb, ms); return; }
      if (typeof raw === 'string') { c.later(() => cb(raw), delays[module] === undefined ? 5 : delays[module]); return; }
      c.later(() => cb(JSON.stringify({ error: 'timeout', module, method })), ms);
    },
  };
  const g = Gate.create({ app: APP, purpose: PURPOSE, bridge, backend: stub.backend, later: c.later, now: c.now, pollMs: 250 });
  const asked = (module, method = 'get_config') => sent.filter((s) => s.module === module && s.method === method);
  const check = () => {
    const t0 = c.now();
    const from = sent.length;
    let w = null;
    g.check((x) => { w = x; });
    c.run(() => w !== null);
    return { ...w, took: c.now() - t0, sent: sent.slice(from) };
  };
  return { g, c, stub, sent, asked, check };
}

test('no wallet installed: each wallet is asked once, both at once, and "No wallet found" comes after one timeout', () => {
  assert.equal(Gate.PROBE_MS, 30000);
  const t = basecamp({});
  const w = t.check();
  assert.equal(w.code, 'NO_WALLET');
  assert.equal(w.words, "No wallet found. Install Logos Pioneers from Basecamp's package list, then open this app again.");
  assert.equal(w.took, Gate.PROBE_MS, 'one timeout, not one per retry or per wallet');
  assert.deepEqual(w.sent.map((s) => [s.module, s.method, s.at - w.sent[0].at]),
    [[PIONEERS, 'get_config', 0], [NAMES_MODULE, 'get_config', 0]], 'asked once each, at the same time');

  // With nothing answering, a check again waits again, so a wallet installed since is found;
  // once one answers, the one still missing isn't waited for.
  const ans = {};
  const t2 = basecamp(ans);
  assert.equal(t2.check().took, Gate.PROBE_MS);
  assert.equal(t2.check().took, Gate.PROBE_MS);
  ans[NAMES_MODULE] = (method) => (method === 'get_config' ? readyConfig('names_ui') : undefined);
  const found = t2.check();
  assert.equal(found.state, 'ready');
  assert.equal(found.words, 'Names found. Ready.');
  assert.equal(found.took, 5);
});

test('a ready Logos Pioneers is used at once, without waiting for a missing Names, and proves', () => {
  const t = basecamp({ [PIONEERS]: 'practice' });
  const w = t.check();
  assert.equal(w.state, 'ready');
  assert.equal(w.words, 'Logos Pioneers Wallet found. Ready.');
  assert.ok(w.took < 100, `took ${w.took} ms`);
  assert.equal(t.asked(NAMES_MODULE).length, 1, 'Names was asked, once');
  const end = prove(t);
  assert.ok(end.pass, 'the pass arrives');
  assert.ok(t.asked(PIONEERS, 'request_membership_proof').length === 1);
  assert.equal(t.asked(NAMES_MODULE, 'request_membership_proof').length, 0);
});

test('a finding short of ready waits one timeout for a wallet that may be better, then not again', () => {
  for (const [scenario, code] of [['prover_missing', 'NEEDS_PROVER'], ['old_wallet', 'UNSUPPORTED']]) {
    const t = basecamp({ [PIONEERS]: 'practice' }, scenario);
    const first = t.check();
    assert.equal(first.code, code, scenario);
    assert.equal(first.took, Gate.PROBE_MS, scenario + ': Names gets one timeout to answer');
    const again = t.check();
    assert.equal(again.code, code, scenario);
    assert.ok(again.took < 100, `${scenario}: Names timed out last time, so it isn't waited for (${again.took} ms)`);
  }
  // Prove with the proving tools missing: the request goes to the wallet without a wait.
  const t = basecamp({ [PIONEERS]: 'practice' }, 'prover_missing');
  t.check();
  const t0 = t.c.now();
  const end = prove(t);
  assert.equal(end.error.code, 'PROVER_MISSING');
  const asked = t.asked(PIONEERS, 'request_membership_proof');
  assert.equal(asked.length, 1);
  assert.ok(asked[0].at - t0 < 100, `asked after ${asked[0].at - t0} ms`);
});

test('a wallet installed while the app is open is seen from the second check on', () => {
  // A wallet that timed out isn't waited for while another answers: the first check after it is
  // installed shows the other's finding; its answer then counts again. (Reopening the app's tab
  // starts afresh.)
  const ans = { [PIONEERS]: 'practice' };
  const t = basecamp(ans, 'prover_missing', '', { [NAMES_MODULE]: 100 });
  assert.equal(t.check().code, 'NEEDS_PROVER');
  ans[NAMES_MODULE] = (method) => (method === 'get_config' ? readyConfig('names_ui') : undefined);
  const first = t.check();
  assert.equal(first.code, 'NEEDS_PROVER', 'Logos Pioneers answered first; Names timed out last time');
  assert.equal(first.took, 20);
  t.c.advance(200);
  const second = t.check();
  assert.equal(second.state, 'ready');
  assert.equal(second.words, 'Names found. Ready.');
  assert.equal(second.took, 100, 'Names answered last time, so it is waited for');
});

test('Logos Pioneers missing and Names ready: Names is used READY_WAIT_MS after it answers, then at once', () => {
  assert.equal(Gate.READY_WAIT_MS, 3000);
  const t = basecamp({ [NAMES_MODULE]: (method) => (method === 'get_config' ? readyConfig('names_ui') : undefined) });
  const w = t.check();
  assert.equal(w.state, 'ready');
  assert.equal(w.words, 'Names found. Ready.');
  assert.equal(w.took, 5 + Gate.READY_WAIT_MS, 'Pioneers, listed first, gets a short while to answer');
  const again = t.check();
  assert.equal(again.state, 'ready');
  assert.equal(again.took, 5, 'Pioneers timed out last time: not waited for');
});

test('both ready: Logos Pioneers, listed first, is used even when Names answers first', () => {
  const t = basecamp({ [PIONEERS]: 'practice', [NAMES_MODULE]: (method) => (method === 'get_config' ? readyConfig('names_ui') : undefined) });
  const w = t.check();
  assert.equal(w.state, 'ready');
  assert.equal(t.g.wallet, PIONEERS);
  assert.equal(w.words, 'Logos Pioneers Wallet found. Ready.');
  assert.ok(w.took < 100);
});

test('an empty or odd answer is still asked again; one that never gets clear counts as no wallet', () => {
  let n = 0;
  const t = basecamp({ [PIONEERS]: (method) => (method === 'get_config' && n++ < 2 ? '' : 'practice') });
  const w = t.check();
  assert.equal(w.state, 'ready');
  assert.equal(t.asked(PIONEERS).length, 3, 'two empty answers, then the real one');
  assert.equal(w.took, 5 + 1500 + 5 + 3000 + 20, 'asked again 1.5 s, then 3 s after');

  const odd = basecamp({ [PIONEERS]: () => 'something odd', [NAMES_MODULE]: () => JSON.stringify({ busy: true }) });
  const w2 = odd.check();
  assert.equal(w2.code, 'NO_WALLET');
  assert.equal(odd.asked(PIONEERS).length, 6, 'the first ask and five more');
  assert.equal(odd.asked(NAMES_MODULE).length, 6, 'busy is asked again too');
  assert.ok(w2.took < Gate.PROBE_MS, `${w2.took} ms`);
});

test('prove() with no wallet answering fails NO_WALLET after one timeout, asking nothing else', () => {
  const t = basecamp({});
  const t0 = t.c.now();
  const end = prove(t);
  assert.equal(end.error.code, 'NO_WALLET');
  assert.equal(t.c.now() - t0, Gate.PROBE_MS);
  assert.deepEqual([...new Set(t.sent.map((s) => s.method))], ['get_config']);
});

test('a bridge that never answers still ends in "No wallet found", just after the timeout', () => {
  const t = basecamp({}, 'approve', 'silent');
  const w = t.check();
  assert.equal(w.code, 'NO_WALLET');
  assert.equal(w.took, Gate.PROBE_MS + 2000);
});
