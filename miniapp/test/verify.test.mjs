// SPDX-License-Identifier: MIT OR Apache-2.0
// Tests for the QML-safe off-chain verifier (miniapp/basecamp/qml/verify.mjs):
//   1. Exact agreement with js/gate-verify and vectors/gate-vectors.json on EVERY case
//      (constants, all 10 derivations, observed_pda, all 4 states, all 26 check_cases,
//      all 10 consumer_cases).
//   2. All RPC paths with a fake XMLHttpRequest (agreeing with js/gate-verify verifyOffchain).
//   3. Session nonce generator and single-use replay guard.
//   4. Realistic Names Wallet get_config() network recognition and app_view() -> verify flow.
//   5. Strict Qt QML V4 syntax guard across every *.mjs and *.qml in miniapp/basecamp/qml/.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as V from '../basecamp/qml/verify.mjs';
import * as Logic from '../basecamp/qml/logic.mjs';
import * as Networks from '../basecamp/qml/networks.mjs';
import * as Core from '../../js/gate-verify/src/core.mjs';
import { verifyOffchain } from '../../js/gate-verify/src/rpc.mjs';

const VECTORS = JSON.parse(readFileSync(new URL('../../vectors/gate-vectors.json', import.meta.url), 'utf8'));

function makeBlockB64(blockId, timestampMs) {
  const b = new Uint8Array(89);
  const dv = new DataView(b.buffer);
  dv.setBigUint64(0, BigInt(blockId), true);
  dv.setBigUint64(72, BigInt(timestampMs), true);
  return Buffer.from(b).toString('base64');
}

/** Fake XMLHttpRequest that invokes `handler(req, url)` synchronously or asynchronously. */
function makeFakeXhrFactory(handler, opts = {}) {
  const calls = [];
  function FakeXhr() {
    this.readyState = 0;
    this.status = 0;
    this.responseText = '';
    this.headers = {};
    this.timeout = 0;
    this.onreadystatechange = null;
    this.onerror = null;
    this.ontimeout = null;
  }
  FakeXhr.prototype.open = function open(method, url) {
    this._method = method;
    this._url = url;
    this.readyState = 1;
  };
  FakeXhr.prototype.setRequestHeader = function setRequestHeader(k, v) {
    this.headers[k] = v;
  };
  FakeXhr.prototype.send = function send(bodyText) {
    const req = JSON.parse(bodyText);
    calls.push({ url: this._url, method: req.method, params: req.params });
    const deliver = () => {
      const res = handler(req, this._url, this);
      if (res && res.networkError) {
        if (this.onerror) this.onerror(new Error('network error'));
        return;
      }
      if (res && res.timeoutError) {
        if (this.ontimeout) this.ontimeout();
        return;
      }
      this.status = res && typeof res.status === 'number' ? res.status : 200;
      this.responseText = res && typeof res.rawText === 'string'
        ? res.rawText
        : JSON.stringify(res && 'body' in res ? res.body : { jsonrpc: '2.0', id: 1, result: res ? res.result : null });
      this.readyState = 4;
      if (this.onreadystatechange) this.onreadystatechange();
    };
    if (opts.async) setTimeout(deliver, 0);
    else deliver();
  };
  return { createXhr: () => new FakeXhr(), FakeXhr, calls };
}

function verifyXhrAsync(args) {
  return new Promise((resolve) => V.verifyOffchainXhr(args, resolve));
}

function verifyOnceXhrAsync(args) {
  return new Promise((resolve) => V.verifyOffchainOnceXhr(args, resolve));
}

// ── 1. Exact parity with vectors/gate-vectors.json AND js/gate-verify/src/core.mjs ──

test('QML verifier constants match vectors/gate-vectors.json and js/gate-verify', () => {
  assert.equal(String(V.QUANT_MS), VECTORS.constants.QUANT_MS);
  assert.deepEqual(V.TTL_MS.map(String), VECTORS.constants.TTL_MS);
  assert.equal(V.hex(V.DOMAIN_SLOT), VECTORS.constants.DOMAIN_SLOT);
  assert.equal(V.hex(V.DOMAIN_CTX), VECTORS.constants.DOMAIN_CTX);
  assert.equal(V.hex(V.DOMAIN_BIND), VECTORS.constants.DOMAIN_BIND);
  assert.equal(V.hex(V.LEE_PDA_PREFIX), VECTORS.constants.LEE_PDA_PREFIX);
  assert.equal(V.KIND_ONCHAIN, VECTORS.constants.KIND_ONCHAIN);
  assert.equal(V.KIND_OFFCHAIN, VECTORS.constants.KIND_OFFCHAIN);
  assert.deepEqual(V.CODES, VECTORS.constants.codes);
  assert.deepEqual(V.CODES, Core.CODES);
});

test('QML verifier agrees with js/gate-verify on EVERY derivation and observed_pda in gate-vectors.json', () => {
  assert.equal(VECTORS.derivations.length, 10);
  for (const d of VECTORS.derivations) {
    if (d.name.startsWith('slot-')) {
      const qSlot = V.slot(V.unhex(d.secret));
      const cSlot = Core.slot(Core.unhex(d.secret));
      assert.equal(V.hex(qSlot), d.slot, d.name);
      assert.equal(V.hex(qSlot), Core.hex(cSlot), `${d.name} vs core`);

      const qPda = V.slotPda(V.unhex(d.gate), qSlot);
      const cPda = Core.slotPda(Core.unhex(d.gate), cSlot);
      assert.equal(V.hex(qPda), d.pda, `${d.name} pda`);
      assert.equal(V.hex(qPda), Core.hex(cPda), `${d.name} pda vs core`);
      assert.equal(V.b58encode(qPda), d.pda_b58, `${d.name} pda_b58`);
      assert.equal(V.b58encode(qPda), Core.b58encode(cPda), `${d.name} b58 vs core`);
      assert.equal(V.hex(V.b58decode32(d.pda_b58)), d.pda, `${d.name} b58decode32`);
    } else if (d.name.startsWith('onchain-')) {
      const qPayload = V.payloadOnchain(V.unhex(d.submission_id), V.unhex(d.actor), d.nonce);
      const cPayload = Core.payloadOnchain(Core.unhex(d.submission_id), Core.unhex(d.actor), BigInt(d.nonce));
      assert.equal(V.hex(qPayload), d.payload, `${d.name} payload`);
      assert.equal(V.hex(qPayload), Core.hex(cPayload), `${d.name} payload vs core`);

      const qCtx = V.contextOnchain(
        V.unhex(d.zone_id), V.unhex(d.gate), V.unhex(d.consumer),
        V.unhex(d.submission_id), V.unhex(d.actor), d.nonce,
      );
      const cCtx = Core.contextOnchain(
        Core.unhex(d.zone_id), Core.unhex(d.gate), Core.unhex(d.consumer),
        Core.unhex(d.submission_id), Core.unhex(d.actor), BigInt(d.nonce),
      );
      assert.equal(V.hex(qCtx), d.context, `${d.name} context`);
      assert.equal(V.hex(qCtx), Core.hex(cCtx), `${d.name} context vs core`);

      const qBind = V.binding(V.unhex(d.nft_program), V.unhex(d.collection), qCtx);
      const cBind = Core.binding(Core.unhex(d.nft_program), Core.unhex(d.collection), cCtx);
      assert.equal(V.hex(qBind), d.binding, `${d.name} binding`);
      assert.equal(V.hex(qBind), Core.hex(cBind), `${d.name} binding vs core`);
    } else if (d.name.startsWith('offchain-')) {
      const qAud = V.audienceOffchain(V.unhex(d.caller_identity));
      const cAud = Core.audienceOffchain(Core.unhex(d.caller_identity));
      assert.equal(V.hex(qAud), d.audience, `${d.name} audience`);
      assert.equal(V.hex(qAud), Core.hex(cAud), `${d.name} audience vs core`);

      const qPayload = V.payloadOffchain(V.unhex(d.purpose), V.unhex(d.app_nonce));
      const cPayload = Core.payloadOffchain(Core.unhex(d.purpose), Core.unhex(d.app_nonce));
      assert.equal(V.hex(qPayload), d.payload, `${d.name} payload`);
      assert.equal(V.hex(qPayload), Core.hex(cPayload), `${d.name} payload vs core`);

      const qCtx = V.contextOffchain(
        V.unhex(d.zone_id), V.unhex(d.gate), V.unhex(d.caller_identity),
        V.unhex(d.purpose), V.unhex(d.app_nonce),
      );
      const cCtx = Core.contextOffchain(
        Core.unhex(d.zone_id), Core.unhex(d.gate), Core.unhex(d.caller_identity),
        Core.unhex(d.purpose), Core.unhex(d.app_nonce),
      );
      assert.equal(V.hex(qCtx), d.context, `${d.name} context`);
      assert.equal(V.hex(qCtx), Core.hex(cCtx), `${d.name} context vs core`);

      const qBind = V.binding(V.unhex(d.nft_program), V.unhex(d.collection), qCtx);
      const cBind = Core.binding(Core.unhex(d.nft_program), Core.unhex(d.collection), cCtx);
      assert.equal(V.hex(qBind), d.binding, `${d.name} binding`);
      assert.equal(V.hex(qBind), Core.hex(cBind), `${d.name} binding vs core`);
    } else {
      assert.fail(`unhandled derivation vector ${d.name}`);
    }
  }

  // observed_pda
  const obs = VECTORS.observed_pda;
  const qObs = V.slotPda(V.unhex(obs.program), V.unhex(obs.seed));
  const cObs = Core.slotPda(Core.unhex(obs.program), Core.unhex(obs.seed));
  assert.equal(V.hex(qObs), obs.pda);
  assert.equal(V.hex(qObs), Core.hex(cObs));
  assert.equal(V.b58encode(qObs), obs.pda_b58);
  assert.equal(V.hex(V.b58decode32(obs.program_b58)), obs.program);
  assert.equal(V.hex(V.b58decode32(obs.pda_b58)), obs.pda);
});

test('QML verifier agrees with js/gate-verify on EVERY state, check_case, and consumer_case in gate-vectors.json', () => {
  // All 4 states
  assert.equal(VECTORS.states.length, 4);
  for (const s of VECTORS.states) {
    const qDec = V.decodeFact(V.unhex(s.bytes));
    const cDec = Core.decodeFact(Core.unhex(s.bytes));
    if (s.kind === 'fact') {
      assert.ok(qDec !== null && cDec !== null, `${s.name} should decode`);
      assert.equal(V.hex(qDec.binding), s.binding);
      assert.equal(V.hex(qDec.binding), Core.hex(cDec.binding));
      assert.equal(String(qDec.notBefore), s.not_before);
      assert.equal(BigInt(qDec.notBefore), cDec.notBefore);
      assert.equal(String(qDec.expiresAt), s.expires_at);
      assert.equal(BigInt(qDec.expiresAt), cDec.expiresAt);

      const qEnc = V.encodeFact(qDec);
      const cEnc = Core.encodeFact(cDec);
      assert.equal(V.hex(qEnc), s.bytes);
      assert.equal(V.hex(qEnc), Core.hex(cEnc));
    } else {
      assert.equal(qDec, null, `${s.name} must not decode as Fact`);
      assert.equal(cDec, null, `${s.name} core must not decode as Fact`);
    }
  }

  // All 26 check_cases
  assert.equal(VECTORS.check_cases.length, 26);
  for (const c of VECTORS.check_cases) {
    const qNow = c.now === null ? null : Number(c.now);
    const cNow = c.now === null ? null : BigInt(c.now);
    const qRes = V.check(V.unhex(c.state), V.unhex(c.expected_binding), qNow);
    const cRes = Core.check(Core.unhex(c.state), Core.unhex(c.expected_binding), cNow);
    assert.equal(qRes.name, c.outcome, `check_case ${c.name} outcome`);
    assert.equal(qRes.name, cRes.name, `check_case ${c.name} vs core name`);
    assert.equal(qRes.code, cRes.code, `check_case ${c.name} vs core code`);
    assert.equal(qRes.fact === null, cRes.fact === null, `check_case ${c.name} fact nullity`);
    if (qRes.fact) {
      assert.equal(V.hex(qRes.fact.binding), Core.hex(cRes.fact.binding));
      assert.equal(BigInt(qRes.fact.notBefore), cRes.fact.notBefore);
      assert.equal(BigInt(qRes.fact.expiresAt), cRes.fact.expiresAt);
    }

    // On-chain form (now = null)
    const qOnchain = V.check(V.unhex(c.state), V.unhex(c.expected_binding), null);
    const cOnchain = Core.check(Core.unhex(c.state), Core.unhex(c.expected_binding), null);
    assert.equal(qOnchain.name, c.onchain_outcome, `check_case ${c.name} onchain_outcome`);
    assert.equal(qOnchain.name, cOnchain.name, `check_case ${c.name} onchain vs core`);
  }

  // All 10 consumer_cases
  assert.equal(VECTORS.consumer_cases.length, 10);
  for (const c of VECTORS.consumer_cases) {
    const qRes = V.check(V.unhex(c.state), V.unhex(c.expected_binding), null);
    const cRes = Core.check(Core.unhex(c.state), Core.unhex(c.expected_binding), null);
    assert.equal(qRes.name, c.onchain_outcome, `consumer_case ${c.name}`);
    assert.equal(qRes.name, cRes.name, `consumer_case ${c.name} vs core`);
    assert.equal(qRes.code, cRes.code, `consumer_case ${c.name} code vs core`);
  }
});

test('QML verifier encodings match js/gate-verify on edge cases (empty base58, overflow, base64, u64)', () => {
  // Empty base58 rejected (R4-06 parity)
  assert.throws(() => V.b58decode32(''), /empty/);
  assert.throws(() => V.b58decode32('   '), /empty/);
  assert.throws(() => Core.b58decode32(''), /empty/);

  // 44-char base58 overflow rejected
  assert.throws(() => V.b58decode32('z'.repeat(44)), /longer than 32 bytes/);
  assert.throws(() => Core.b58decode32('z'.repeat(44)), /longer than 32 bytes/);
  assert.equal(Networks.isBase58Id('z'.repeat(44)), false);
  assert.equal(Networks.isBase58Id(''), false);

  // Pure-JS b64decode agrees with Core.b64decode across lengths 0..100
  for (let len = 0; len <= 100; len++) {
    const raw = new Uint8Array(len).map((_, i) => (i * 73 + 11) & 255);
    const b64 = Buffer.from(raw).toString('base64');
    assert.equal(V.hex(V.b64decode(b64)), Core.hex(Core.b64decode(b64)), `b64 len=${len}`);
  }
  assert.throws(() => V.b64decode('abc'), /length/);
  assert.throws(() => V.b64decode('ab!d'), /character/);
  assert.throws(() => V.b64decode('aa=a'), /padding/);

  // Oversized u64 (> 2^53 - 1) in Fact rejected as MALFORMED (no silent precision loss)
  const hugeFact = new Array(50).fill(0);
  hugeFact[0] = 1;
  hugeFact[1] = 1;
  for (let i = 34; i < 50; i++) hugeFact[i] = 0xff;
  assert.equal(V.decodeFact(hugeFact), null);
  assert.equal(V.check(hugeFact, new Array(32).fill(0), 1763500200000).name, 'MALFORMED');

  // u64le decimal string overflow rejected
  assert.throws(() => V.u64le('18446744073709551616'), /overflow/);
});

// ── 2. Fake-XHR RPC paths & exact parity with js/gate-verify verifyOffchain ──

test('verifyOffchainXhr agrees with js/gate-verify verifyOffchain on every RPC verdict (fake XHR)', async () => {
  const fill32 = (b) => new Array(32).fill(b);
  const NB = 1763500200000;
  const EXP = NB + 3600000;

  const pinnedBytes = {
    gate: fill32(0x6a),
    nftProgram: fill32(0xaa),
    collection: fill32(0xc0),
    zoneId: fill32(0x2e),
  };
  const pinnedStr = {
    gate: V.b58encode(pinnedBytes.gate),
    nftProgram: V.b58encode(pinnedBytes.nftProgram),
    collection: V.b58encode(pinnedBytes.collection),
    zoneId: V.hex(pinnedBytes.zoneId),
  };
  const pinnedCore = {
    gate: Uint8Array.from(pinnedBytes.gate),
    nftProgram: Uint8Array.from(pinnedBytes.nftProgram),
    collection: Uint8Array.from(pinnedBytes.collection),
    zoneId: Uint8Array.from(pinnedBytes.zoneId),
  };

  const slotBytes = fill32(0x51);
  const nonceBytes = fill32(0x07);
  const caller = 'members_door_ui';
  const purpose = 'Check in this app';

  const ctx = V.contextOffchain(pinnedBytes.zoneId, pinnedBytes.gate, V.utf8(caller), V.utf8(purpose), nonceBytes);
  const goodBinding = V.binding(pinnedBytes.nftProgram, pinnedBytes.collection, ctx);
  const goodFact = V.encodeFact({ binding: goodBinding, notBefore: NB, expiresAt: EXP });
  const wrongBindingFact = V.encodeFact({ binding: fill32(0x99), notBefore: NB, expiresAt: EXP });
  const pdaB58 = V.b58encode(V.slotPda(pinnedBytes.gate, slotBytes));
  const gateB58 = pinnedStr.gate;

  const scenarios = [
    { name: 'OK (mid window)', state: goodFact, now: NB + 1000, expected: 'OK' },
    { name: 'OK (exact start)', state: goodFact, now: NB, expected: 'OK' },
    { name: 'OK (last ms)', state: goodFact, now: EXP - 1, expected: 'OK' },
    { name: 'NOT_YET_VALID (1 ms early)', state: goodFact, now: NB - 1, expected: 'NOT_YET_VALID' },
    { name: 'EXPIRED (exact end)', state: goodFact, now: EXP, expected: 'EXPIRED' },
    { name: 'EXPIRED (later)', state: goodFact, now: EXP + 50000, expected: 'EXPIRED' },
    { name: 'NO_FACT (empty actor_states)', state: null, now: NB + 1000, expected: 'NO_FACT' },
    { name: 'NO_FACT (null account)', accountNull: true, now: NB + 1000, expected: 'NO_FACT' },
    { name: 'MALFORMED (truncated state)', state: goodFact.slice(0, 49), now: NB + 1000, expected: 'MALFORMED' },
    { name: 'MALFORMED (holder state)', state: V.unhex(VECTORS.states[2].bytes), now: NB + 1000, expected: 'MALFORMED' },
    { name: 'BINDING_MISMATCH (different binding)', state: wrongBindingFact, now: NB + 1000, expected: 'BINDING_MISMATCH' },
    { name: 'BINDING_MISMATCH (wrong proof.gate, 0 RPC calls)', wrongGate: true, state: goodFact, now: NB + 1000, expected: 'BINDING_MISMATCH', zeroCalls: true },
  ];

  for (const sc of scenarios) {
    const rpcHandler = (req) => {
      if (req.method === 'getAccountView') {
        assert.equal(req.params[0].account_id, pdaB58);
        assert.equal(req.params[0].program_account_id, gateB58);
        if (sc.accountNull) return { result: null };
        return {
          result: {
            nonce: 0,
            data: { actor_states: sc.state ? { [gateB58]: sc.state } : {} },
          },
        };
      }
      if (req.method === 'getLastBlockId') return { result: 42 };
      if (req.method === 'getBlock') {
        assert.deepEqual(req.params, [42]);
        return { result: makeBlockB64(42, sc.now) };
      }
      throw new Error(`unexpected RPC method: ${req.method}`);
    };

    const fake = makeFakeXhrFactory(rpcHandler, { async: true });
    const proofGateBytes = sc.wrongGate ? fill32(0xee) : pinnedBytes.gate;

    const qVerdict = await verifyXhrAsync({
      rpcUrl: 'https://testnet.lez.logos.co',
      pinned: pinnedStr,
      proof: { gate: V.b58encode(proofGateBytes), slot: V.hex(slotBytes) },
      use: { callerIdentity: caller, purpose, nonce: V.hex(nonceBytes) },
      createXhr: fake.createXhr,
    });

    const coreFetch = async (_url, init) => {
      const req = JSON.parse(init.body);
      const out = rpcHandler(req);
      return { ok: true, json: async () => ({ jsonrpc: '2.0', id: 1, result: out.result }) };
    };
    const cVerdict = await verifyOffchain({
      rpcUrl: 'https://testnet.lez.logos.co',
      pinned: pinnedCore,
      proof: { gate: Uint8Array.from(proofGateBytes), slot: Uint8Array.from(slotBytes) },
      use: {
        callerIdentity: new TextEncoder().encode(caller),
        purpose: new TextEncoder().encode(purpose),
        nonce: Uint8Array.from(nonceBytes),
      },
      fetchFn: coreFetch,
    });

    assert.equal(qVerdict.name, sc.expected, sc.name);
    assert.equal(qVerdict.name, cVerdict.name, `${sc.name} vs js/gate-verify name`);
    assert.equal(qVerdict.code, cVerdict.code, `${sc.name} vs js/gate-verify code`);
    if (sc.zeroCalls) {
      assert.equal(fake.calls.length, 0, `${sc.name} must make zero RPC calls`);
    } else {
      assert.deepEqual(fake.calls.map((c) => c.method), ['getAccountView', 'getLastBlockId', 'getBlock'], sc.name);
      assert.equal(qVerdict.blockId, 42);
      assert.equal(qVerdict.now, sc.now);
    }
  }
});

test('verifyOffchainXhr handles RPC failures, unpinned gate, and globalThis.XMLHttpRequest cleanly', async () => {
  const gate = V.b58encode(new Array(32).fill(0x6a));
  const nft = V.b58encode(new Array(32).fill(0xaa));
  const col = V.b58encode(new Array(32).fill(0xc0));
  const zid = '2e'.repeat(32);
  const slotHex = '51'.repeat(32);
  const nonceHex = '07'.repeat(32);
  const baseArgs = {
    rpcUrl: 'https://testnet.lez.logos.co',
    pinned: { gate, nftProgram: nft, collection: col, zoneId: zid },
    proof: { gate, slot: slotHex },
    use: { callerIdentity: 'members_door_ui', purpose: 'Check in this app', nonce: nonceHex },
  };

  // Unpinned (empty) gate refused with BINDING_MISMATCH and 0 RPC calls.
  const fUnpinned = makeFakeXhrFactory(() => { throw new Error('must not be called'); });
  const unpinned = await verifyXhrAsync({
    ...baseArgs,
    pinned: { ...baseArgs.pinned, gate: '' },
    createXhr: fUnpinned.createXhr,
  });
  assert.equal(unpinned.name, 'BINDING_MISMATCH');
  assert.match(unpinned.error, /no gate is pinned/);
  assert.equal(fUnpinned.calls.length, 0);

  // Missing RPC URL -> RPC_UNAVAILABLE
  const noRpc = await verifyXhrAsync({ ...baseArgs, rpcUrl: '' });
  assert.equal(noRpc.name, 'RPC_UNAVAILABLE');

  // HTTP 503, JSON-RPC error, invalid JSON, network error, timeout, null block, short block -> RPC_UNAVAILABLE
  const errorHandlers = [
    ['HTTP 503', () => ({ status: 503, rawText: 'Service Unavailable' })],
    ['JSON-RPC error', () => ({ body: { jsonrpc: '2.0', id: 1, error: { code: -32000, message: 'sequencer down' } } })],
    ['invalid JSON', () => ({ status: 200, rawText: '{not-json' })],
    ['network error', () => ({ networkError: true })],
    ['timeout', () => ({ timeoutError: true })],
    ['null getBlock', (req) => {
      if (req.method === 'getAccountView') return { result: { data: { actor_states: {} } } };
      if (req.method === 'getLastBlockId') return { result: 9 };
      return { result: null };
    }],
    ['short block header', (req) => {
      if (req.method === 'getAccountView') return { result: { data: { actor_states: {} } } };
      if (req.method === 'getLastBlockId') return { result: 9 };
      return { result: Buffer.from([1, 2, 3]).toString('base64') };
    }],
  ];

  for (const [label, handler] of errorHandlers) {
    const fake = makeFakeXhrFactory(handler);
    const res = await verifyXhrAsync({ ...baseArgs, createXhr: fake.createXhr });
    assert.equal(res.name, 'RPC_UNAVAILABLE', `expected RPC_UNAVAILABLE for ${label}`);
    assert.equal(res.code, 7);
    assert.ok(res.error && res.error.length > 0, `${label} should include error message`);
  }

  // Also works via globalThis.XMLHttpRequest when createXhr is omitted (as in Qt QML).
  const prevXhr = globalThis.XMLHttpRequest;
  const fakeGlobal = makeFakeXhrFactory((req) => {
    if (req.method === 'getAccountView') return { result: null };
    if (req.method === 'getLastBlockId') return { result: 1 };
    if (req.method === 'getBlock') return { result: makeBlockB64(1, 1763500201000) };
    return { result: null };
  });
  globalThis.XMLHttpRequest = fakeGlobal.FakeXhr;
  try {
    const res = await verifyXhrAsync(baseArgs);
    assert.equal(res.name, 'NO_FACT');
    assert.equal(fakeGlobal.calls.length, 3);
  } finally {
    globalThis.XMLHttpRequest = prevXhr;
  }
});

// ── 3. Nonce generator & session single-use replay guard ──

test('createNonceGenerator never repeats in a session and verifyOffchainOnceXhr blocks replay with 0 RPC calls', async () => {
  // Even with a constant mocked PRNG and clock, counter + rolling SHA-256 pool produce unique 64-hex nonces.
  const gen = V.createNonceGenerator({
    randomFn: () => 0.123456789,
    nowFn: () => 1763500200000,
    qtMd5: (s) => `md5(${s})`,
  });
  const seen = new Set();
  for (let i = 0; i < 32; i++) {
    const n = gen.next();
    assert.match(n, /^[0-9a-f]{64}$/);
    assert.equal(seen.has(n), false, `duplicate nonce at iteration ${i}`);
    assert.equal(gen.hasIssued(n), true);
    seen.add(n);
  }

  // verifyOffchainOnceXhr consumes nonce BEFORE RPC and rejects replay with zero network calls.
  const NB = 1763500200000;
  const gateBytes = new Array(32).fill(0x6a);
  const nftBytes = new Array(32).fill(0xaa);
  const colBytes = new Array(32).fill(0xc0);
  const zoneBytes = new Array(32).fill(0x2e);
  const slotBytes = new Array(32).fill(0x51);
  const nonceHex = gen.next();
  const ctx = V.contextOffchain(zoneBytes, gateBytes, V.utf8('members_door_ui'), V.utf8('Check in this app'), V.unhex(nonceHex));
  const fact = V.encodeFact({ binding: V.binding(nftBytes, colBytes, ctx), notBefore: NB, expiresAt: NB + 3600000 });
  const gateB58 = V.b58encode(gateBytes);

  const fake = makeFakeXhrFactory((req) => {
    if (req.method === 'getAccountView') return { result: { data: { actor_states: { [gateB58]: fact } } } };
    if (req.method === 'getLastBlockId') return { result: 10 };
    if (req.method === 'getBlock') return { result: makeBlockB64(10, NB + 500) };
    return { result: null };
  });

  const args = {
    rpcUrl: 'https://testnet.lez.logos.co',
    pinned: {
      gate: gateB58,
      nftProgram: V.b58encode(nftBytes),
      collection: V.b58encode(colBytes),
      zoneId: V.hex(zoneBytes),
    },
    proof: { gate: gateB58, slot: V.hex(slotBytes) },
    use: { callerIdentity: 'members_door_ui', purpose: 'Check in this app', nonce: nonceHex },
    nonceStore: gen,
    createXhr: fake.createXhr,
  };

  const first = await verifyOnceXhrAsync(args);
  assert.equal(first.reused, false);
  assert.equal(first.verdict.name, 'OK');
  assert.equal(gen.isUsed(nonceHex), true);
  assert.equal(fake.calls.length, 3);

  const second = await verifyOnceXhrAsync(args);
  assert.equal(second.reused, true);
  assert.equal(second.verdict.name, 'BINDING_MISMATCH');
  assert.equal(fake.calls.length, 3, 'replayed nonce must make zero additional XHR calls');
});

// ── 4. Realistic get_config() network recognition and app_view() -> verify flow ──

test('networks.mjs recognizes realistic Names Wallet get_config() JSON (zone_id first, channel + sequencer fallback)', () => {
  const TESTNET_ZONE_ID = '52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb';
  const TESTNET_CHANNEL = '0404040404040404040404040404040404040404040404040404040404040404';
  const TESTNET_RPC = 'https://testnet.lez.logos.co';
  const REF_NFT_PROGRAM = 'DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w';

  assert.equal(Networks.DEFAULT_NETWORK, 'testnet04');
  assert.equal(Networks.NETWORKS.testnet04.rpc, TESTNET_RPC);
  assert.equal(Networks.NETWORKS.testnet04.zoneId, TESTNET_ZONE_ID);
  assert.equal(Networks.NETWORKS.testnet04.channel, TESTNET_CHANNEL);
  assert.equal(Networks.NETWORKS.testnet04.nftProgram, REF_NFT_PROGRAM);
  // Deployed ids (official LEZ v0.4.1 testnet, 2026-12-16) agree with the gate repo's network profile.
  const profile = JSON.parse(readFileSync(new URL('../../networks/lez-testnet.json', import.meta.url), 'utf8'));
  assert.equal(Networks.DEPLOYED_TESTNET04.gate, profile.programs.gate);
  assert.equal(Networks.DEPLOYED_TESTNET04.gateImageId, profile.programs.gate_image_id);
  assert.equal(Networks.DEPLOYED_TESTNET04.consumer, profile.programs.consumer);
  assert.equal(
    Networks.DEPLOYED_TESTNET04.submissionId,
    'a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa',
  );
  assert.match(Networks.DEPLOYED_TESTNET04.gateImageId, /^[0-9a-f]{64}$/);
  assert.match(Networks.DEPLOYED_TESTNET04.collection, /^[1-9A-HJ-NP-Za-km-z]{32,44}$/);

  // Exact realistic Names Wallet `public_config()` output (no `zone.rpc`, top-level `sequencer`, `zone.zone_id` present).
  const realisticWithZoneId = {
    sequencer: TESTNET_RPC,
    names_sequencer: TESTNET_RPC,
    registry: '6BZokuzhSs2Lex3PCDfUJX1reNZpCnEg1cZ79vhz3gbm',
    token_program: 'DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD',
    zone: {
      id: 'home',
      channel: TESTNET_CHANNEL,
      zone_id: TESTNET_ZONE_ID,
      home: true,
    },
    module_version: '0.25.0',
    names_network: 'lez-0.4',
    features: ['request_access_with', 'grant_add_account'],
    wallet_sdk: { name: 'names-wallet', version: '1.0', app: 'names_ui' },
  };
  const m1 = Networks.networkFor(realisticWithZoneId);
  assert.ok(m1 !== null);
  assert.equal(m1.id, 'testnet04');
  assert.equal(Networks.walletRpc(realisticWithZoneId), TESTNET_RPC);

  // zone.zone_id takes precedence even if sequencer URL is a mirror/proxy.
  const mirrorByZoneId = {
    sequencer: 'https://mirror.example.org',
    zone: { id: 'home', channel: TESTNET_CHANNEL, zone_id: TESTNET_ZONE_ID, home: true },
  };
  assert.equal(Networks.networkFor(mirrorByZoneId).id, 'testnet04');

  // Older wallet without zone.zone_id (null/absent): matches via channel + config.sequencer!
  const withoutZoneId = {
    sequencer: `${TESTNET_RPC}/`,
    zone: { id: 'home', channel: TESTNET_CHANNEL, zone_id: null, home: true },
  };
  assert.equal(Networks.networkFor(withoutZoneId).id, 'testnet04');

  // Same channel 0404... on a local devnet sequencer must NOT match official testnet04.
  const localSameChannel = {
    sequencer: 'http://127.0.0.1:3310',
    zone: { id: 'home', channel: TESTNET_CHANNEL, zone_id: null, home: true },
  };
  assert.equal(Networks.networkFor(localSameChannel), null);
  assert.equal(Networks.describeUnknownZone(localSameChannel), 'http://127.0.0.1:3310');

  // Wrong zone_id (e.g. after a testnet reset) must NOT fall back to channel + sequencer!
  const resetZone = {
    sequencer: TESTNET_RPC,
    zone: { id: 'home', channel: TESTNET_CHANNEL, zone_id: 'ff'.repeat(32), home: true },
  };
  assert.equal(Networks.networkFor(resetZone), null);

  // Legacy rc3 matches via config.sequencer when zone.rpc is absent.
  const rc3ViaSequencer = {
    sequencer: 'https://lez.nameswallet.app',
    zone: { id: 'home', channel: null, home: true },
  };
  assert.equal(Networks.networkFor(rc3ViaSequencer).id, 'rc3');
});

test('End-to-end app_view() -> verifyOffchainOnceXhr -> applyVerificationResult flow', async () => {
  const NB = 1763500200000;
  const EXP = NB + 3600000;
  const gateBytes = new Array(32).fill(0x6a);
  const gateB58 = V.b58encode(gateBytes);
  const nftB58 = Networks.NETWORKS.testnet04.nftProgram;
  const colB58 = 'HA47ERcmfSbDChGcYfBcC4SKaPQ8pJJnv4wxCLu1ejL5';
  const zoneIdHex = Networks.NETWORKS.testnet04.zoneId;
  const slotHex = 'ab'.repeat(32);
  const txHash = 'cd'.repeat(32);

  const gen = V.createNonceGenerator({ randomFn: () => 0.42, nowFn: () => NB });
  const nonceHex = gen.next();

  // 1. Poll receives realistic app_view() with status.state === "ready"
  let session = Logic.createRequestSession();
  session = Logic.applyPollSuccess(session, {
    request: 'req-42',
    kind: 'membership-proof',
    state: 'approved',
    collection: colB58,
    status: { state: 'proving', elapsed_seconds: 120 },
    created: NB,
    expires: NB + 600000,
  }, 0, false);
  assert.equal(session.polling, true);
  assert.equal(session.provingBegan, true);

  session = Logic.applyPollSuccess(session, {
    request: 'req-42',
    kind: 'membership-proof',
    state: 'done',
    collection: colB58,
    status: {
      state: 'ready',
      proof: {
        gate: gateB58,
        slot: slotHex,
        not_before: NB,
        expires_at: EXP,
        tx_hash: txHash,
        account: 'Private/should-be-stripped',
      },
    },
    created: NB,
    expires: NB + 600000,
  }, 0, false);
  assert.equal(session.polling, false);
  assert.equal(session.verifying, true);
  assert.equal(session.needsVerification, true);
  assert.equal(session.statusKind, 'verifying');
  assert.equal(session.actionsEnabled, false);
  assert.equal('account' in session.lastProof, false);

  // 2. Run QML-safe verifier against fake XHR returning valid fact
  const ctx = V.contextOffchain(V.unhex(zoneIdHex), gateBytes, V.utf8('members_door_ui'), V.utf8('Check in this app'), V.unhex(nonceHex));
  const fact = V.encodeFact({ binding: V.binding(V.b58decode32(nftB58), V.b58decode32(colB58), ctx), notBefore: NB, expiresAt: EXP });
  const fake = makeFakeXhrFactory((req) => {
    if (req.method === 'getAccountView') return { result: { data: { actor_states: { [gateB58]: fact } } } };
    if (req.method === 'getLastBlockId') return { result: 77 };
    if (req.method === 'getBlock') return { result: makeBlockB64(77, NB + 1500) };
    return { result: null };
  });

  const { verdict } = await verifyOnceXhrAsync({
    rpcUrl: Networks.NETWORKS.testnet04.rpc,
    pinned: { gate: gateB58, nftProgram: nftB58, collection: colB58, zoneId: zoneIdHex },
    proof: { gate: session.lastProof.gate, slot: session.lastProof.slot },
    use: { callerIdentity: 'members_door_ui', purpose: 'Check in this app', nonce: nonceHex },
    nonceStore: gen,
    createXhr: fake.createXhr,
  });
  assert.equal(verdict.name, 'OK');

  const verified = Logic.applyVerificationResult(session, session.lastProof, verdict);
  assert.equal(verified.statusKind, 'valid');
  assert.equal(verified.statusBadge, 'OK');
  assert.match(verified.stage, /^OK: Valid:/);
  assert.equal(verified.actionsEnabled, true);
  assert.equal(Logic.isProblem(verified.stage), false);

  const pass = Logic.describePass(verified.lastProof, 'Door Pass', verified.lastVerdict, Networks.NETWORKS.testnet04.rpc);
  assert.equal(pass.verified, true);
  assert.equal(pass.outcomeCode, 'OK');
  assert.equal(pass.headline, 'Valid (OK)');
  assert.match(pass.establishes, /Holder of Door Pass, until 2025-11-18 22:10 UTC\./);
  assert.match(pass.trustNote, /testnet\.lez\.logos\.co/);

  // 3. Every non-OK outcome shows its real code and refuses the pass
  for (const code of ['NO_FACT', 'MALFORMED', 'BINDING_MISMATCH', 'NOT_YET_VALID', 'EXPIRED', 'RPC_UNAVAILABLE']) {
    const failed = Logic.applyVerificationResult(session, session.lastProof, {
      name: code, code: V.CODES.indexOf(code), fact: null, rpc: Networks.NETWORKS.testnet04.rpc, error: code === 'RPC_UNAVAILABLE' ? 'HTTP 503' : null,
    });
    assert.equal(failed.statusKind, 'refused', code);
    assert.equal(failed.statusBadge, code, code);
    assert.ok(failed.stage.startsWith(`${code}: `), `${code} stage: ${failed.stage}`);
    assert.equal(Logic.isProblem(failed.stage), true, `${code} must be problem`);
    const badPass = Logic.describePass(failed.lastProof, 'Door Pass', failed.lastVerdict, Networks.NETWORKS.testnet04.rpc);
    assert.equal(badPass.verified, false, code);
    assert.equal(badPass.outcomeCode, code, code);
    assert.equal(badPass.establishes, 'Nothing: the proof was not accepted.');
  }
});

// ── 5. Strict Qt QML V4 compatibility guard across ALL *.mjs and *.qml ──

function listQmlFiles(dir) {
  const out = [];
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    const st = statSync(full);
    if (st.isDirectory()) out.push(...listQmlFiles(full));
    else if (entry.endsWith('.mjs') || entry.endsWith('.qml')) out.push(full);
  }
  return out;
}

function stripCommentsAndStringsForSyntaxCheck(source) {
  // Strip block and line comments so prose comments ("no BigInt") don't false-trigger.
  return source
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/(^|[^:\\])\/\/.*$/gm, '$1');
}

test('Qt QML V4 syntax guard: no BigInt, ?., ??, TextEncoder, WebCrypto, or Java reserved identifiers in miniapp/basecamp/qml/', () => {
  const qmlRoot = fileURLToPath(new URL('../basecamp/qml', import.meta.url));
  const files = listQmlFiles(qmlRoot);
  assert.ok(files.length >= 4, `expected at least 4 QML/MJS files, found ${files.length}`);

  const javaReservedDecl = /\b(?:function|var|let|const|property\s+\w+)\s+(?:short|int|char|long|byte|float|double|final|abstract|boolean|goto|native|synchronized|throws|transient|volatile|package)\b/;

  for (const file of files) {
    const raw = readFileSync(file, 'utf8');
    const code = stripCommentsAndStringsForSyntaxCheck(raw);
    const rel = file.slice(qmlRoot.length + 1);

    assert.ok(!/\b\d+n\b/.test(code), `${rel}: BigInt literal is forbidden in Qt QML V4`);
    assert.ok(!/\bBigInt\s*\(/.test(code), `${rel}: BigInt() call is forbidden in Qt QML V4`);
    assert.ok(!/\bBigInt\b/.test(code), `${rel}: BigInt is forbidden in Qt QML V4`);
    assert.ok(!/\?\./.test(code), `${rel}: optional chaining (?.) is forbidden in Qt QML V4`);
    assert.ok(!/\?\?/.test(code), `${rel}: nullish coalescing (??) is forbidden in Qt QML V4`);
    assert.ok(!/\bTextEncoder\b/.test(code), `${rel}: TextEncoder is forbidden in Qt QML V4`);
    assert.ok(!/\bTextDecoder\b/.test(code), `${rel}: TextDecoder is forbidden in Qt QML V4`);
    assert.ok(!/crypto\.subtle|getRandomValues/.test(code), `${rel}: WebCrypto is forbidden in Qt QML V4`);
    assert.ok(!javaReservedDecl.test(code), `${rel}: Java reserved word used as identifier`);
  }
});
