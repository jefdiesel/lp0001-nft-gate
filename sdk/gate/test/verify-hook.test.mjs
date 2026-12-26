// SPDX-License-Identifier: MIT OR Apache-2.0
// The `rpc(method, params, done)` hook in miniapp/basecamp/qml/verify.mjs (copied unchanged to
// sdk/gate/verify.mjs; sync.test.mjs checks the copy):
//   1. every check_case (26) and consumer_case (10) in vectors/gate-vectors.json gives its
//      expected outcome when the chain is read through the hook (readChainXhr + check);
//   2. both off-chain derivation vectors verify OK end to end through verifyOffchainXhr with
//      the hook, and fail BINDING_MISMATCH for another app, purpose or nonce;
//   3. with the hook, no XMLHttpRequest is ever made and an empty rpcUrl is fine;
//   4. hook errors and throws become RPC_UNAVAILABLE;
//   5. without the hook, the old behaviour stands (empty rpcUrl -> RPC_UNAVAILABLE, XHR used).

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as V from '../../../miniapp/basecamp/qml/verify.mjs';

const VECTORS = JSON.parse(readFileSync(new URL('../../../vectors/gate-vectors.json', import.meta.url), 'utf8'));

function blockB64(blockId, timestampMs) {
  const b = new Uint8Array(89);
  const dv = new DataView(b.buffer);
  dv.setBigUint64(0, BigInt(blockId), true);
  dv.setBigUint64(72, BigInt(timestampMs), true);
  return Buffer.from(b).toString('base64');
}

/** A fake chain behind the hook: one slot PDA holding `state` bytes (or nothing). */
function chainHook({ gate, slot, state, now, blockId = 31089, async = true }) {
  const gateB58 = V.b58encode(gate);
  const pdaB58 = V.b58encode(V.slotPda(gate, slot));
  const calls = [];
  const rpc = (method, params, done) => {
    calls.push({ method, params });
    const answer = () => {
      if (method === 'getAccountView') {
        assert.equal(params[0].account_id, pdaB58);
        assert.equal(params[0].program_account_id, gateB58);
        const states = state && state.length ? { [gateB58]: Array.from(state) } : {};
        done(null, { nonce: 0, data: { actor_states: states } });
        return;
      }
      if (method === 'getLastBlockId') { done(null, blockId); return; }
      if (method === 'getBlock') {
        assert.deepEqual(params, [blockId]);
        done(null, blockB64(blockId, now));
        return;
      }
      done('unexpected method ' + method);
    };
    if (async) setTimeout(answer, 0); else answer();
  };
  return { rpc, calls };
}

const noXhr = () => { throw new Error('no XMLHttpRequest may be made when the hook is given'); };

function readThroughHook(gate, slot, hook) {
  return new Promise((resolve) => V.readChainXhr('', gate, slot, (err, chain) => resolve({ err, chain }),
    { rpc: hook.rpc, createXhr: noXhr }));
}

/** A time inside a fact's window (cases with no clock are the on-chain form; see the report). */
function insideWindow(stateBytes, fallback) {
  const fact = V.decodeFact(stateBytes);
  return fact ? fact.notBefore + 1000 : fallback;
}

test('every check_case in gate-vectors.json gives its expected outcome through the rpc hook', async () => {
  assert.equal(VECTORS.check_cases.length, 26);
  const gate = V.unhex(VECTORS.derivations[0].gate);
  const slot = V.unhex(VECTORS.derivations[0].slot);
  let ran = 0;
  for (const c of VECTORS.check_cases) {
    const state = c.state === '' ? [] : V.unhex(c.state);
    const timed = c.now !== null && c.now !== undefined;
    const now = timed ? Number(c.now) : insideWindow(state, 1763500200000);
    const hook = chainHook({ gate, slot, state, now });
    const { err, chain } = await readThroughHook(gate, slot, hook);
    assert.equal(err, null, c.name);
    assert.deepEqual(hook.calls.map((x) => x.method), ['getAccountView', 'getLastBlockId', 'getBlock'], c.name);
    assert.equal(chain.now, now, c.name);
    assert.deepEqual(chain.state, state, c.name);
    const verdict = V.check(chain.state, V.unhex(c.expected_binding), chain.now);
    assert.equal(verdict.name, c.outcome, `${c.name}: ${c.why}`);
    ran++;
  }
  assert.equal(ran, 26);
});

test('every consumer_case in gate-vectors.json gives its expected outcome through the rpc hook', async () => {
  assert.equal(VECTORS.consumer_cases.length, 10);
  const gate = V.unhex(VECTORS.derivations[1].gate);
  const slot = V.unhex(VECTORS.derivations[1].slot);
  let ran = 0;
  for (const c of VECTORS.consumer_cases) {
    const state = c.state === '' ? [] : V.unhex(c.state);
    const now = insideWindow(state, 1763500200000);
    const hook = chainHook({ gate, slot, state, now, async: false });
    const { err, chain } = await readThroughHook(gate, slot, hook);
    assert.equal(err, null, c.name);
    const verdict = V.check(chain.state, V.unhex(c.expected_binding), chain.now);
    assert.equal(verdict.name, c.onchain_outcome, `${c.name}: ${c.why}`);
    ran++;
  }
  assert.equal(ran, 10);
});

function offchainArgs(d, overrides = {}) {
  return {
    rpcUrl: '',
    pinned: {
      gate: V.unhex(d.gate),
      nftProgram: V.unhex(d.nft_program),
      collection: V.unhex(d.collection),
      zoneId: d.zone_id,
    },
    proof: { gate: V.b58encode(V.unhex(d.gate)), slot: overrides.slot || '51'.repeat(32) },
    use: {
      callerIdentity: overrides.caller || V.unhex(d.caller_identity),
      purpose: overrides.purpose !== undefined ? overrides.purpose : V.unhex(d.purpose),
      nonce: overrides.nonce || d.app_nonce,
    },
    createXhr: noXhr,
  };
}

test('both off-chain derivation vectors verify OK end to end through verifyOffchainXhr with the hook', async () => {
  const offchain = VECTORS.derivations.filter((d) => d.name.startsWith('offchain-'));
  assert.equal(offchain.length, 2);
  for (const d of offchain) {
    const gate = V.unhex(d.gate);
    const slot = V.unhex('51'.repeat(32));
    const nb = 1763500200000;
    const fact = V.encodeFact({ binding: V.unhex(d.binding), notBefore: nb, expiresAt: nb + 3600000 });
    const run = (overrides) => {
      const hook = chainHook({ gate, slot, state: fact, now: nb + 5000 });
      return new Promise((resolve) => V.verifyOffchainXhr({ ...offchainArgs(d, overrides), rpc: hook.rpc },
        (verdict) => resolve({ verdict, hook })));
    };
    const ok = await run({});
    assert.equal(ok.verdict.name, 'OK', d.name);
    assert.equal(ok.verdict.fact.notBefore, nb);
    assert.equal(ok.verdict.fact.expiresAt, nb + 3600000);
    assert.equal(ok.verdict.now, nb + 5000);
    assert.equal(ok.hook.calls.length, 3);

    const otherApp = await run({ caller: 'someone_else_ui' });
    assert.equal(otherApp.verdict.name, 'BINDING_MISMATCH', d.name + ' other app');
    const otherPurpose = await run({ purpose: 'Something else' });
    assert.equal(otherPurpose.verdict.name, 'BINDING_MISMATCH', d.name + ' other purpose');
    const otherNonce = await run({ nonce: '00'.repeat(32) });
    assert.equal(otherNonce.verdict.name, 'BINDING_MISMATCH', d.name + ' other nonce');
  }
});

test('hook errors and throws become RPC_UNAVAILABLE; a synchronous hook works; done twice counts once', async () => {
  const d = VECTORS.derivations.find((x) => x.name === 'offchain-1');
  const verify = (rpc) => new Promise((resolve) => V.verifyOffchainXhr({ ...offchainArgs(d), rpc }, resolve));

  const refused = await verify((method, params, done) => done('the backend is not running'));
  assert.equal(refused.name, 'RPC_UNAVAILABLE');
  assert.match(refused.error, /^getAccountView: the backend is not running$/);

  const thrown = await verify(() => { throw new Error('boom'); });
  assert.equal(thrown.name, 'RPC_UNAVAILABLE');
  assert.match(thrown.error, /boom/);

  const errObject = await verify((method, params, done) => done(new Error('timed out')));
  assert.equal(errObject.name, 'RPC_UNAVAILABLE');
  assert.match(errObject.error, /timed out/);

  let answers = 0;
  const twice = await verify((method, params, done) => {
    if (method === 'getAccountView') { answers++; done(null, null); done(null, null); return; }
    if (method === 'getLastBlockId') { done(null, 7); return; }
    done(null, blockB64(7, 1763500201000));
  });
  assert.equal(twice.name, 'NO_FACT');
  assert.equal(answers, 1);

  const noBlock = await verify((method, params, done) => {
    if (method === 'getAccountView') { done(null, { data: { actor_states: {} } }); return; }
    if (method === 'getLastBlockId') { done(null, 7); return; }
    done(null, null);
  });
  assert.equal(noBlock.name, 'RPC_UNAVAILABLE');
});

test('without the hook, verify.mjs behaves as before', async () => {
  const d = VECTORS.derivations.find((x) => x.name === 'offchain-1');
  const args = offchainArgs(d);
  delete args.createXhr;
  const noUrl = await new Promise((resolve) => V.verifyOffchainXhr(args, resolve));
  assert.equal(noUrl.name, 'RPC_UNAVAILABLE');
  assert.match(noUrl.error, /no RPC URL/);

  let made = 0;
  const viaXhr = await new Promise((resolve) => V.verifyOffchainXhr({
    ...args,
    rpcUrl: 'https://rpc.invalid',
    createXhr: () => { made++; throw new Error('xhr factory reached'); },
  }, resolve));
  assert.equal(made, 1);
  assert.equal(viaXhr.name, 'RPC_UNAVAILABLE');
  assert.match(viaXhr.error, /xhr factory reached/);
});
