// SPDX-License-Identifier: MIT OR Apache-2.0
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  createMembershipClient, validateRequest, sanitizeProof, toStatus, parseWalletReply,
  isValidB58AccountId, METHODS, MAX_PURPOSE,
} from '../src/membership.mjs';

const PROG = 'DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w';
const COLL = '7yaKPERvgp931U3nPq5ZWnF82uVbfQo4DDH7spFGKCuY';
const GATE = 'ErycMYqXUUtducaYmpHZjRgdbLXchrMiV4NZRnmRDNmu';
const NONCE = 'ab'.repeat(32);
const SUB_ID = 'a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa';
const SLOT = '51'.repeat(32);
const TX_HASH = '42'.repeat(32);
const VALID_PROOF = {
  gate: GATE,
  slot: SLOT,
  not_before: 1_763_500_200_000,
  expires_at: 1_763_503_800_000,
  tx_hash: TX_HASH,
};

/** Mirrors `provider_proof::app_view()` output shape. */
function appView(state, status) {
  return {
    request: 'r1',
    kind: 'membership_proof',
    state,
    collection: COLL,
    status,
    created: 1_763_500_200_000,
    expires: 1_763_500_800_000,
  };
}

const ok = (value) => JSON.stringify({ success: true, value, error: null });
const busy = () => JSON.stringify({ success: false, busy: true, value: null, error: 'The wallet is busy; still working.' });
const refused = (error) => JSON.stringify({ success: false, value: null, error });

/** A fake wallet module: scripted replies per method, records calls. */
function fakeWallet(script) {
  const calls = [];
  return {
    calls,
    async call(method, ...args) {
      calls.push([method, ...args]);
      const q = script[method];
      if (!q || q.length === 0) throw new Error(`unexpected ${method}`);
      const next = q.length > 1 ? q.shift() : q[0];
      if (typeof next === 'function') return next(...args);
      return next;
    },
  };
}

const opts = { backoffMs: 1, intervalMs: 1 };

test('a request carries program, collection, nonce, purpose, ttl (no account/audience/context) and returns only a request id', async () => {
  const w = fakeWallet({ [METHODS.request]: [ok({ request: 'r1', state: 'awaiting-approval' })] });
  const mp = createMembershipClient(w, opts);
  const r = await mp.requestMembershipProof({ program: PROG, collection: COLL, purpose: 'Check in', nonce: NONCE, ttl: 3600000 });
  assert.deepEqual(r, { requestId: 'r1' });
  const sent = JSON.parse(w.calls[0][1]);
  assert.deepEqual(Object.keys(sent).sort(), ['collection', 'nonce', 'program', 'purpose', 'ttl']);
  assert.equal(sent.program, PROG);
});

test('double-encoded JSON string replies unwrap up to 2 levels', async () => {
  const doubleEncoded = JSON.stringify(ok({ request: 'r-dbl', state: 'awaiting-approval' }));
  assert.deepEqual(parseWalletReply(doubleEncoded).value.request, 'r-dbl');
  const w = fakeWallet({ [METHODS.request]: [doubleEncoded] });
  const mp = createMembershipClient(w, opts);
  assert.deepEqual(
    await mp.requestMembershipProof({ program: PROG, collection: COLL, purpose: 'Check in', nonce: NONCE, ttl: 3600000 }),
    { requestId: 'r-dbl' },
  );
});

test('busy is retried; a refusal is final', async () => {
  const w = fakeWallet({ [METHODS.request]: [busy(), busy(), ok({ request: 'r2', state: 'awaiting-approval' })] });
  const mp = createMembershipClient(w, opts);
  assert.deepEqual(await mp.requestMembershipProof({ program: PROG, collection: COLL, purpose: 'x', nonce: NONCE, ttl: 1 }), { requestId: 'r2' });
  assert.equal(w.calls.length, 3);
  const w2 = fakeWallet({ [METHODS.request]: [refused('the membership-proof capability is not granted')] });
  await assert.rejects(createMembershipClient(w2, opts).requestMembershipProof({ program: PROG, collection: COLL, purpose: 'x', nonce: NONCE, ttl: 1 }), /not granted/);
  assert.equal(w2.calls.length, 1);
});

test('bad requests never reach the wallet (program, purpose 1-120 no ctrl, 32-byte base58)', () => {
  const base = { program: PROG, collection: COLL, purpose: 'p', nonce: NONCE, ttl: 1000 };
  for (const field of ['audience', 'callerIdentity', 'caller_identity', 'account', 'actor', 'context']) {
    assert.throws(
      () => validateRequest({ ...base, [field]: 'mine' }),
      new RegExp(`${field}: the wallet sets the audience`),
      `dApp set ${field}`,
    );
  }
  assert.deepEqual(Object.keys(validateRequest({ ...base, extra: 'ignored' })).sort(), ['collection', 'nonce', 'program', 'purpose', 'ttl']);
  // Missing or invalid program
  assert.throws(() => validateRequest({ collection: COLL, purpose: 'p', nonce: NONCE, ttl: 1000 }), /program/);
  assert.throws(() => validateRequest({ ...base, program: 'z'.repeat(44) }), /program/);
  // Overlong base58 (>32 bytes) rejected for collection & onchain.consumer
  assert.equal(isValidB58AccountId('z'.repeat(44)), false);
  assert.throws(() => validateRequest({ ...base, collection: 'z'.repeat(44) }), /collection/);
  assert.throws(() => validateRequest({ ...base, collection: 'not-base58!' }), /collection/);
  assert.throws(() => validateRequest({ ...base, onchain: { consumer: 'z'.repeat(44), submission_id: SUB_ID } }), /onchain\.consumer/);
  // Purpose length (MAX_PURPOSE = 120) and control chars
  assert.equal(MAX_PURPOSE, 120);
  assert.ok(validateRequest({ ...base, purpose: 'a'.repeat(120) }));
  assert.throws(() => validateRequest({ ...base, purpose: 'a'.repeat(121) }), /purpose/);
  assert.throws(() => validateRequest({ ...base, purpose: '' }), /purpose/);
  assert.throws(() => validateRequest({ ...base, purpose: 'line1\nline2' }), /purpose/);
  assert.throws(() => validateRequest({ ...base, purpose: 'nul\x00byte' }), /purpose/);
  // Nonce, ttl, onchain (consumer + submission_id, normalised lowercase, no extra fields)
  assert.throws(() => validateRequest({ ...base, nonce: 'AB'.repeat(32) }), /nonce/);
  assert.throws(() => validateRequest({ ...base, nonce: 'ab' }), /nonce/);
  assert.throws(() => validateRequest({ ...base, ttl: 86400001 }), /ttl/);
  assert.throws(() => validateRequest({ ...base, onchain: { consumer: COLL } }), /onchain\.submission_id/);
  assert.throws(() => validateRequest({ ...base, onchain: { consumer: COLL, submission_id: '' } }), /onchain\.submission_id/);
  assert.throws(() => validateRequest({ ...base, onchain: { consumer: COLL, submission_id: 'zz'.repeat(32) } }), /onchain\.submission_id/);
  assert.throws(() => validateRequest({ ...base, onchain: { consumer: COLL, submission_id: 'ab'.repeat(31) } }), /onchain\.submission_id/);
  assert.throws(() => validateRequest({ ...base, onchain: { consumer: COLL, submission_id: `0x${SUB_ID}` } }), /onchain\.submission_id/);
  assert.throws(() => validateRequest({ ...base, onchain: { consumer: COLL, submission_id: 1234 } }), /onchain\.submission_id/);
  assert.throws(
    () => validateRequest({ ...base, onchain: { consumer: COLL, submission_id: SUB_ID, actor: COLL } }),
    /acting account is chosen in the wallet/,
  );
  assert.deepEqual(
    validateRequest({ ...base, onchain: { consumer: COLL, submission_id: SUB_ID } }).onchain,
    { consumer: COLL, submission_id: SUB_ID },
  );
  assert.deepEqual(
    validateRequest({ ...base, onchain: { consumer: COLL, submission_id: SUB_ID.toUpperCase() } }).onchain,
    { consumer: COLL, submission_id: SUB_ID },
  );
});

test('on-chain request passes consumer and normalised submission_id through to the wallet', async () => {
  const w = fakeWallet({ [METHODS.request]: [ok({ request: 'r-on', state: 'awaiting-approval' })] });
  const mp = createMembershipClient(w, opts);
  const r = await mp.requestMembershipProof({
    program: PROG,
    collection: COLL,
    purpose: "Sign the members' book",
    nonce: NONCE,
    ttl: 3600000,
    onchain: { consumer: COLL, submission_id: SUB_ID.toUpperCase() },
  });
  assert.deepEqual(r, { requestId: 'r-on' });
  const sent = JSON.parse(w.calls[0][1]);
  assert.deepEqual(sent.onchain, { consumer: COLL, submission_id: SUB_ID });
});

test('canonical Names Wallet app_view() states map to spec statuses', () => {
  assert.deepEqual(toStatus(appView('pending', { state: 'awaiting-approval' })), { status: 'awaiting-approval' });
  assert.deepEqual(toStatus(appView('approved', { state: 'checking' })), { status: 'checking' });
  assert.deepEqual(
    toStatus(appView('approved', { state: 'proving', elapsed_seconds: 90 })),
    { status: 'proving', elapsedSeconds: 90 },
  );
  assert.deepEqual(toStatus(appView('approved', { state: 'sending' })), { status: 'sending' });
  assert.deepEqual(toStatus(appView('approved', { state: 'waiting-for-block' })), { status: 'waiting-for-block' });
  assert.deepEqual(
    toStatus(appView('done', { state: 'ready', proof: VALID_PROOF })),
    { status: 'ready', proof: VALID_PROOF },
  );
  const notMember = toStatus(appView('failed', { state: 'failed', code: 'NOT_A_MEMBER', plain_message: 'No matching NFT found.' }));
  assert.deepEqual(notMember, { status: 'failed', code: 'NOT_A_MEMBER', plainMessage: 'No matching NFT found.' });
  assert.equal(toStatus(appView('failed', { state: 'failed', code: 'something internal' })).code, 'UNEXPECTED_OUTCOME');
  assert.equal(toStatus(appView('rejected', { state: 'rejected' })).code, 'REJECTED');
  assert.equal(toStatus(appView('expired', { state: 'expired' })).code, 'EXPIRED');
  assert.equal(toStatus(appView('cancelled', { state: 'cancelled' })).code, 'CANCELLED');
});

test('a ready proof keeps only proof fields, drops extras, and rejects missing/incomplete proofs', () => {
  const s = toStatus(appView('done', {
    state: 'ready',
    proof: { ...VALID_PROOF, account: 'Private/xyz', nullifier: 'n' },
  }));
  assert.equal(s.status, 'ready');
  assert.deepEqual(s.proof, VALID_PROOF);
  assert.deepEqual(s.dropped.sort(), ['account', 'nullifier']);
  assert.deepEqual(sanitizeProof({ act_tx_hash: TX_HASH }).proof, { act_tx_hash: TX_HASH });

  // Missing or incomplete proof on done/ready must fail closed (never ready with {}).
  for (const badProof of [
    undefined,
    null,
    {},
    { ...VALID_PROOF, gate: 'z'.repeat(44) },
    { ...VALID_PROOF, slot: 'short' },
    { ...VALID_PROOF, tx_hash: undefined },
    { ...VALID_PROOF, expires_at: VALID_PROOF.not_before },
  ]) {
    const res = toStatus(appView('done', { state: 'ready', proof: badProof }));
    assert.equal(res.status, 'failed', `expected failed for ${JSON.stringify(badProof)}`);
    assert.equal(res.code, 'UNEXPECTED_OUTCOME');
  }
});

test('onProofStatus reports each change once and stops at ready', async () => {
  const w = fakeWallet({
    [METHODS.status]: [
      ok(appView('pending', { state: 'awaiting-approval' })),
      ok(appView('pending', { state: 'awaiting-approval' })),
      ok(appView('approved', { state: 'checking' })),
      ok(appView('approved', { state: 'proving', elapsed_seconds: 1 })),
      ok(appView('approved', { state: 'sending' })),
      ok(appView('approved', { state: 'waiting-for-block' })),
      ok(appView('done', { state: 'ready', proof: VALID_PROOF })),
    ],
  });
  const seen = [];
  const mp = createMembershipClient(w, opts);
  await new Promise((resolve) => {
    mp.onProofStatus('r1', (s) => { seen.push(s.status); if (s.status === 'ready') resolve(); });
  });
  assert.deepEqual(seen, ['awaiting-approval', 'checking', 'proving', 'sending', 'waiting-for-block', 'ready']);
});

test('onProofStatus survives transient status errors (bounded retries) and fails when exhausted', async () => {
  // 2 transient errors then recovers to ready (maxPollErrors: 3).
  const wOk = fakeWallet({
    [METHODS.status]: [
      ok(appView('approved', { state: 'proving', elapsed_seconds: 5 })),
      () => { throw new Error('temporary hiccup 1'); },
      () => { throw new Error('temporary hiccup 2'); },
      ok(appView('done', { state: 'ready', proof: VALID_PROOF })),
    ],
  });
  const seenOk = [];
  const mpOk = createMembershipClient(wOk, { ...opts, maxPollErrors: 3 });
  await new Promise((resolve) => {
    mpOk.onProofStatus('r1', (s) => {
      seenOk.push(s.status);
      if (s.status === 'ready' || s.status === 'failed') resolve();
    });
  });
  assert.deepEqual(seenOk, ['proving', 'ready']);

  // Exceeding maxPollErrors (2) fails with RPC_UNREACHABLE on the 3rd consecutive error.
  const wFail = fakeWallet({
    [METHODS.status]: [
      () => { throw new Error('offline'); },
    ],
  });
  const seenFail = [];
  const mpFail = createMembershipClient(wFail, { ...opts, maxPollErrors: 2 });
  await new Promise((resolve) => {
    mpFail.onProofStatus('r1', (s) => {
      seenFail.push(s);
      if (s.status === 'failed') resolve();
    });
  });
  assert.equal(seenFail.length, 1);
  assert.equal(seenFail[0].code, 'RPC_UNREACHABLE');
  assert.equal(wFail.calls.length, 3);
});

test('stop() cancels an in-flight status poll so cb is never invoked afterward', async () => {
  let resolveInFlight;
  const w = {
    calls: [],
    call(method, ...args) {
      this.calls.push([method, ...args]);
      return new Promise((resolve) => { resolveInFlight = resolve; });
    },
  };
  const seen = [];
  const mp = createMembershipClient(w, opts);
  const stop = mp.onProofStatus('r1', (s) => seen.push(s));
  // Wait a microtask so the first status() call is in flight.
  await new Promise((r) => setTimeout(r, 5));
  assert.equal(w.calls.length, 1);
  stop();
  resolveInFlight(ok(appView('done', { state: 'ready', proof: VALID_PROOF })));
  await new Promise((r) => setTimeout(r, 15));
  assert.deepEqual(seen, [], 'cb must not fire after stop()');
  assert.equal(w.calls.length, 1, 'no further polls after stop()');
});

test('no status reads while the app is hidden', async () => {
  const w = fakeWallet({ [METHODS.status]: [ok(appView('pending', { state: 'awaiting-approval' }))] });
  const mp = createMembershipClient(w, { ...opts, isVisible: () => false });
  const stop = mp.onProofStatus('r1', () => {});
  await new Promise((r) => setTimeout(r, 20));
  stop();
  assert.equal(w.calls.length, 0);
});
