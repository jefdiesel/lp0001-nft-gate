// SPDX-License-Identifier: MIT OR Apache-2.0
// gate.mjs against hand-made Basecamp bridges and wallets that answer in ways the practice
// wallet doesn't: request-time refusals, busy and unclear answers, a wallet that adds fields
// or leaves some out, unknown codes, Names as the second wallet, the channel given as the
// zone, the old callModule bridge, a backend that answers at once, and a backend that repeats
// its random number. No XMLHttpRequest is ever made.

import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';

import * as Gate from '../gate.mjs';
import * as Stub from '../stub.mjs';
import { NETWORK } from '../network.mjs';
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
