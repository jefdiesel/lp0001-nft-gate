// SPDX-License-Identifier: MIT OR Apache-2.0
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  DEFAULT_SUBMISSION_ID, buildOnchainRequest,
  describeVerdict, progressLine, PendingGuard, withPendingGuard, NonceStore,
  verifyOffchainOnce, verifyGatedAction, gatedFromAct, bothWays, parseProofObject, newNonce,
} from '../web/logic.mjs';
import { validateRequest } from '../../js/wallet-shim/src/membership.mjs';
import * as Q from '../basecamp/qml/logic.mjs';
import * as g from '../../js/gate-verify/src/core.mjs';
import { NO_INDEXER_NOTE } from '../../js/gate-verify/src/rpc.mjs';

const V = JSON.parse(readFileSync(new URL('../../vectors/gate-vectors.json', import.meta.url)));
const ACT_VECTORS = JSON.parse(readFileSync(new URL('../../vectors/act-tx-vector.json', import.meta.url)));

test('screen 2: valid, what it establishes, what it does not reveal, the RPC trusted', () => {
  const d = describeVerdict({ name: 'OK', fact: { expiresAt: 1763503800000n } }, { collectionName: 'Door Pass', rpc: 'http://127.0.0.1:3310' });
  assert.equal(d.headline, 'Valid');
  assert.equal(d.establishes, 'Holder of Door Pass, until 2025-11-18T22:10:00Z.');
  assert.equal(d.doesNotReveal, 'Which NFT, which account.');
  assert.match(d.trust, /127\.0\.0\.1:3310.*trusted/);
  const e = describeVerdict({ name: 'EXPIRED', fact: null }, { collectionName: 'X', rpc: 'r' });
  assert.equal(e.ok, false);
  assert.match(e.headline, /^EXPIRED: Expired/);
});

test('progress lines', () => {
  assert.equal(progressLine({ status: 'proving' }, 125), 'Proving (about 10 minutes)… 2:05');
  assert.equal(progressLine({ status: 'failed', plainMessage: 'No.' }), 'Not done: No.');
  assert.equal(progressLine({ status: 'whatever' }), 'Preparing…');
});

test('one pending request per acting account', () => {
  const p = new PendingGuard();
  assert.ok(p.take('A'));
  assert.ok(!p.take('A'));
  assert.ok(p.take('B'));
  p.release('A');
  assert.ok(p.take('A'));
});

test('a gated action read from its real LEZ v0.4.1 Act transaction via js/gate-verify', () => {
  const okCase = ACT_VECTORS.find((c) => c.name === 'act-tx-ok-v041');
  const r = gatedFromAct([okCase.tx_b64, 77]);
  assert.equal(r.actor, g.b58encode(g.unhex(okCase.expected_decode.actor)));
  assert.equal(r.consumer, g.b58encode(g.unhex(okCase.expected_decode.consumer)));
  assert.equal(r.slot, okCase.expected_decode.slot);
  assert.equal(r.blockId, 77);
  assert.throws(() => gatedFromAct([Buffer.from(Uint8Array.of(1)).toString('base64'), 1]), /not a valid LEZ v0\.4\.1 Act/);
  const truncatedCase = ACT_VECTORS.find((c) => c.name === 'act-tx-truncated');
  assert.throws(() => gatedFromAct([truncatedCase.tx_b64, 1]), /not a valid LEZ v0\.4\.1 Act/);
});

test('R4-12: off-chain nonce is marked used before RPC; reused nonce makes zero network calls', async () => {
  const T = (b) => new Uint8Array(32).fill(b);
  const NB = 1763500200000n;
  const pinned = { gate: T(0x6a), nftProgram: T(0xaa), collection: T(0xc0), zoneId: T(0x2e) };
  const enc = new TextEncoder();
  const callerIdentity = enc.encode('members_door_ui');
  const purpose = enc.encode('Check in this app');
  const nonceHex = '07'.repeat(32);
  const slot = T(0x51);
  const ctx = g.contextOffchain(pinned.zoneId, pinned.gate, callerIdentity, purpose, g.unhex(nonceHex));
  const fact = g.encodeFact({ binding: g.binding(pinned.nftProgram, pinned.collection, ctx), notBefore: NB, expiresAt: NB + 3600000n });
  const pda = g.slotPda(pinned.gate, slot);

  let rpcCalls = 0;
  const fetchFn = async (_url, init) => {
    rpcCalls += 1;
    const req = JSON.parse(init.body);
    let result = null;
    if (req.method === 'getAccountView') {
      result = req.params[0].account_id === g.b58encode(pda)
        ? { nonce: 0, data: { actor_states: { [g.b58encode(pinned.gate)]: Array.from(fact) } } }
        : null;
    } else if (req.method === 'getLastBlockId') {
      result = 1;
    } else if (req.method === 'getBlock') {
      const b = new Uint8Array(89);
      const dv = new DataView(b.buffer);
      dv.setBigUint64(0, 1n, true);
      dv.setBigUint64(72, NB + 10n, true);
      result = Buffer.from(b).toString('base64');
    }
    return { ok: true, json: async () => ({ jsonrpc: '2.0', id: 1, result }) };
  };

  const nonces = new NonceStore();
  const first = await verifyOffchainOnce({
    rpcUrl: 'http://seq', pinned, proof: { gate: pinned.gate, slot },
    callerIdentity, purpose, nonceHex, nonces, fetchFn,
  });
  assert.equal(first.reused, false);
  assert.equal(first.verdict.name, 'OK');
  assert.equal(rpcCalls, 3);

  // Replaying the same nonce must be refused with ZERO network calls.
  const second = await verifyOffchainOnce({
    rpcUrl: 'http://seq', pinned, proof: { gate: pinned.gate, slot },
    callerIdentity, purpose, nonceHex, nonces, fetchFn,
  });
  assert.equal(second.reused, true);
  assert.equal(second.verdict.name, 'BINDING_MISMATCH');
  assert.equal(rpcCalls, 3, 'reused nonce must not hit the network');
});

test('R4-12: PendingGuard releases on every error path and app.mjs avoids innerHTML & sends program', async () => {
  const guard = new PendingGuard();
  await assert.rejects(
    withPendingGuard(guard, 'offchain', async () => { throw new Error('wallet rejected'); }),
    /wallet rejected/,
  );
  // Guard must be released after failure so the next request succeeds.
  assert.equal(guard.take('offchain'), true);
  guard.release('offchain');

  const appSrc = readFileSync(new URL('../web/app.mjs', import.meta.url), 'utf8');
  assert.ok(!appSrc.includes('innerHTML'), 'app.mjs must never assign innerHTML');
  assert.ok(appSrc.includes('program: raw.nft_program'), 'app.mjs must send the required program field');
  assert.ok(appSrc.includes('onchain: buildOnchainRequest(raw)'), 'app.mjs must send consumer and submission_id for on-chain requests');
  const htmlSrc = readFileSync(new URL('../web/index.html', import.meta.url), 'utf8');
  assert.ok(!htmlSrc.includes('7vU4ES'), 'index.html must not reference dropped lez_nft v3');
  assert.ok(!htmlSrc.includes('id="actnonce"'), 'dead #actnonce input removed');
});

test('web app buildOnchainRequest carries consumer and submission_id (config or default) accepted by wallet-shim', () => {
  const PROG = 'DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w';
  const COLL = '9XuNhcevJC8jh14aaHavtwVJPfGCKdWdpu62m5DEqE6b';
  const CONS = 'DBsDMikoWrG3XNycqcDCHKCzezk3AGATirxnrsejxukw';
  const NONCE = 'ab'.repeat(32);

  assert.equal(DEFAULT_SUBMISSION_ID, 'a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa');

  // Defaults to deployed consumer's submission_id when omitted from config.
  const fromDefault = buildOnchainRequest({ consumer: CONS });
  assert.deepEqual(fromDefault, { consumer: CONS, submission_id: DEFAULT_SUBMISSION_ID });
  assert.deepEqual(
    validateRequest({ program: PROG, collection: COLL, purpose: 'Sign', nonce: NONCE, ttl: 3600000, onchain: fromDefault }).onchain,
    { consumer: CONS, submission_id: DEFAULT_SUBMISSION_ID },
  );

  // Explicit uppercase submission_id from config is normalised to lowercase.
  const customSub = 'cd'.repeat(32);
  const fromConfig = buildOnchainRequest({ consumer: CONS, submission_id: customSub.toUpperCase() });
  assert.deepEqual(fromConfig, { consumer: CONS, submission_id: customSub });
  assert.deepEqual(
    validateRequest({ program: PROG, collection: COLL, purpose: 'Sign', nonce: NONCE, ttl: 3600000, onchain: fromConfig }).onchain,
    { consumer: CONS, submission_id: customSub },
  );

  // Invalid explicit submission_id is rejected by wallet-shim (never silently replaced with default).
  const bad = buildOnchainRequest({ consumer: CONS, submission_id: 'not-hex' });
  assert.throws(
    () => validateRequest({ program: PROG, collection: COLL, purpose: 'Sign', nonce: NONCE, ttl: 3600000, onchain: bad }),
    /onchain\.submission_id/,
  );
});

test('R4-13: verifyGatedAction decodes v0.4.1 Act, requires receipt & submission_id, never sends getEvents to sequencer', async () => {
  const okCase = ACT_VECTORS.find((c) => c.name === 'act-tx-ok-v041');
  const h = (k) => g.unhex(okCase[k]);
  const pinned = { gate: h('gate'), nftProgram: h('nft_program'), collection: h('collection'), zoneId: h('zone_id') };
  const consumer = h('consumer');
  const blockB64 = (() => {
    const b = new Uint8Array(89);
    const dv = new DataView(b.buffer);
    dv.setBigUint64(0, 42n, true);
    dv.setBigUint64(72, BigInt(okCase.now_ms), true);
    return Buffer.from(b).toString('base64');
  })();

  const makeFetch = (receiptSuccess) => {
    const calls = [];
    const fetchFn = async (url, init) => {
      const req = JSON.parse(init.body);
      calls.push([url, req.method]);
      let result = null;
      if (req.method === 'getTransaction') result = [okCase.tx_b64, 42];
      else if (req.method === 'getTransactionReceipt') result = { success: receiptSuccess };
      else if (req.method === 'getAccountView') {
        const prog = req.params[0].program_account_id;
        const bytes = prog === g.b58encode(consumer) ? okCase.consumer_state : okCase.fact;
        result = { nonce: 0, data: { actor_states: { [prog]: bytes } } };
      } else if (req.method === 'getLastBlockId') result = 42;
      else if (req.method === 'getBlock') result = blockB64;
      else throw new Error(`unexpected method ${req.method} at ${url}`);
      return { ok: true, json: async () => ({ jsonrpc: '2.0', id: 1, result }) };
    };
    return { fetchFn, calls };
  };

  // Missing submission_id must throw (no silent 00..00 default).
  const f0 = makeFetch(true);
  await assert.rejects(
    verifyGatedAction({
      rpcUrl: 'http://seq', pinned, consumer, submissionIdHex: undefined, txHashHex: okCase.tx_hash, fetchFn: f0.fetchFn,
    }),
    /submission_id/,
  );

  // Reverted receipt (success: false) is refused with NO_FACT.
  const fRev = makeFetch(false);
  const rev = await verifyGatedAction({
    rpcUrl: 'http://seq', pinned, consumer, submissionIdHex: okCase.submission_id, txHashHex: okCase.tx_hash, fetchFn: fRev.fetchFn,
  });
  assert.equal(rev.applied, false);
  assert.equal(rev.verdict.name, 'NO_FACT');

  // Applied v0.4.1 Act without eventsUrl verifies via sequencer fallback and NEVER calls getEvents.
  const fOk = makeFetch(true);
  const res = await verifyGatedAction({
    rpcUrl: 'http://seq', pinned, consumer, submissionIdHex: okCase.submission_id, txHashHex: okCase.tx_hash, fetchFn: fOk.fetchFn,
  });
  assert.equal(res.applied, true);
  assert.equal(res.verdict.name, 'OK');
  assert.equal(res.verdict.note, NO_INDEXER_NOTE);
  assert.ok(!fOk.calls.some(([, m]) => m === 'getEvents'), 'must not call getEvents on sequencer URL');
  assert.ok(fOk.calls.some(([u, m]) => u === 'http://seq' && m === 'getTransactionReceipt'));
});

test('same proof, both ways', () => {
  assert.deepEqual(bothWays({ actApplied: true }, { name: 'OK' }), { onchain: 'OK', offchain: 'OK', agree: true });
  assert.equal(bothWays({ actApplied: false, consumerError: 'Guest panicked: consumer: BINDING_MISMATCH' }, { name: 'BINDING_MISMATCH' }).agree, true);
  assert.equal(bothWays({ actApplied: true }, { name: 'EXPIRED' }).agree, false);
});

test('proof objects and nonces', () => {
  const p = parseProofObject(JSON.stringify({ gate: '11111111111111111111111111111111', slot: 'ab'.repeat(32), not_before: 1 }));
  assert.equal(p.slot.length, 32);
  assert.throws(() => parseProofObject('{"gate":"x"}'), /proof object/);
  assert.match(newNonce((n) => new Uint8Array(n).fill(1)), /^(01){32}$/);
});

// The Basecamp skeleton's QML-safe logic (no BigInt, no TextEncoder, no crypto) against the
// same vector file and the JS package.
test('QML-safe logic: sha256, derivations and check() on every vector', () => {
  for (const n of [0, 1, 55, 56, 64, 200]) {
    const d = new Uint8Array(n).map((_, i) => (i * 31) & 255);
    assert.equal(Q.hex(Q.sha256([Array.from(d)])), g.hex(g.sha256(d)));
  }
  for (const c of V.check_cases) {
    const now = c.now === null ? null : Number(c.now);
    assert.equal(Q.check(Q.unhex(c.state), Q.unhex(c.expected_binding), now).name, c.outcome, c.name);
  }
  for (const d of V.derivations) {
    if (d.name.startsWith('offchain-')) {
      const ctx = Q.contextOffchain(Q.unhex(d.zone_id), Q.unhex(d.gate), Q.unhex(d.caller_identity), Q.unhex(d.purpose), Q.unhex(d.app_nonce));
      assert.equal(Q.hex(ctx), d.context, d.name);
      assert.equal(Q.hex(Q.binding(Q.unhex(d.nft_program), Q.unhex(d.collection), ctx)), d.binding, d.name);
    }
    if (d.name.startsWith('onchain-')) {
      const ctx = Q.contextOnchain(Q.unhex(d.zone_id), Q.unhex(d.gate), Q.unhex(d.consumer), Q.unhex(d.submission_id), Q.unhex(d.actor), d.nonce);
      assert.equal(Q.hex(ctx), d.context, d.name);
      assert.equal(Q.hex(Q.binding(Q.unhex(d.nft_program), Q.unhex(d.collection), ctx)), d.binding, d.name);
    }
    if (d.name.startsWith('slot-')) {
      assert.equal(Q.b58encode(Q.slotPda(Q.unhex(d.gate), Q.slot(Q.unhex(d.secret)))), d.pda_b58, d.name);
    }
  }
  assert.equal(Q.hex(Q.utf8('Check in ✓')), g.hex(new TextEncoder().encode('Check in ✓')));
  assert.equal(Q.hex(Q.b58decode32(V.observed_pda.pda_b58)), V.observed_pda.pda);
});
