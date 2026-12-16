// SPDX-License-Identifier: MIT OR Apache-2.0
// Members' door (working name): the mini-app's own logic, apart from the page so node tests
// run the same code the page does. Spec §5.

import { b58decode32, b58encode, hex, unhex, PLAIN } from '../../js/gate-verify/src/core.mjs';
import {
  decodeActTransaction, readTransactionReceipt, rpcCall,
  verifyOffchain, verifyOnchainTx, verifyOnchainUse,
} from '../../js/gate-verify/src/rpc.mjs';

const HEX32 = /^[0-9a-f]{64}$/i;

/** Default submission_id pinned by the deployed LP-0001 consumer: sha256("lp-0001:names-wallet"). */
export const DEFAULT_SUBMISSION_ID = 'a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa';

/** Build the `onchain` object `{ consumer, submission_id }` from deployment config or defaults. */
export function buildOnchainRequest(raw) {
  const subRaw = raw?.submission_id !== undefined && raw?.submission_id !== null && String(raw.submission_id).trim() !== ''
    ? String(raw.submission_id).trim()
    : DEFAULT_SUBMISSION_ID;
  return {
    consumer: raw?.consumer,
    submission_id: subRaw.toLowerCase(),
  };
}

/** 32 random bytes as hex: the app's nonce for one session. */
export function newNonce(rand = (n) => crypto.getRandomValues(new Uint8Array(n))) {
  return hex(rand(32));
}

/** What screen 2 shows for a verdict: valid or the code, what it establishes, what it does not reveal, and the trust note. */
export function describeVerdict(verdict, { collectionName, rpc }) {
  const ok = verdict.name === 'OK';
  const until = verdict.fact ? new Date(Number(verdict.fact.expiresAt)).toISOString().replace('.000Z', 'Z') : null;
  return {
    ok,
    headline: ok ? 'Valid' : `${verdict.name}: ${PLAIN[verdict.name] ?? 'unknown outcome'}`,
    establishes: ok ? `Holder of ${collectionName}, until ${until}.` : 'Nothing: the proof was not accepted.',
    doesNotReveal: 'Which NFT, which account.',
    trust: `Read from ${rpc}. That RPC is trusted for this answer: block headers carry no state root, so it cannot be checked here.`,
  };
}

/** The progress line (spec §4.5): one stage and a timer. */
export function progressLine(status, elapsedSeconds = 0) {
  const t = `${Math.floor(elapsedSeconds / 60)}:${String(elapsedSeconds % 60).padStart(2, '0')}`;
  switch (status.status) {
    case 'awaiting-approval': return 'Waiting for you to approve in the wallet…';
    case 'checking': return `Checking your NFT… ${t}`;
    case 'proving': return `Proving (about 10 minutes)… ${t}`;
    case 'sending': return `Sending… ${t}`;
    case 'waiting-for-block': return `Waiting for the block… ${t}`;
    case 'ready': return 'Ready.';
    case 'failed': return `Not done: ${status.plainMessage}`;
    default: return 'Preparing…';
  }
}

/** One pending request per acting account (spec §5; limit L8). */
export class PendingGuard {
  constructor() { this.busy = new Set(); }
  take(key) { if (this.busy.has(key)) return false; this.busy.add(key); return true; }
  release(key) { this.busy.delete(key); }
}

/**
 * Runs `fn(release)` while holding `pending` for `key`. If `fn` throws synchronously or rejects,
 * `pending.release(key)` is always called so the guard cannot leak on error.
 */
export async function withPendingGuard(pending, key, fn) {
  if (!pending.take(key)) throw new Error('A request is already waiting; finish or cancel it first.');
  let released = false;
  const release = () => {
    if (!released) {
      released = true;
      pending.release(key);
    }
  };
  try {
    return await fn(release);
  } catch (e) {
    release();
    throw e;
  }
}

/** Single-use off-chain nonce store (spec §2.8.5): each nonce is marked used before any RPC call. */
export class NonceStore {
  constructor() { this.used = new Set(); }
  consume(nonceHex) {
    const norm = String(nonceHex ?? '').trim().toLowerCase();
    if (!HEX32.test(norm)) throw new Error('nonce must be 64 hex characters');
    if (this.used.has(norm)) return false;
    this.used.add(norm);
    return true;
  }
  has(nonceHex) {
    return this.used.has(String(nonceHex ?? '').trim().toLowerCase());
  }
}

/**
 * Verifies an off-chain proof, marking its nonce used BEFORE the RPC call.
 * A reused nonce is refused immediately with zero network requests.
 */
export async function verifyOffchainOnce({
  rpcUrl, pinned, proof, callerIdentity, purpose, nonceHex, nonces, fetchFn,
}) {
  if (!nonces.consume(nonceHex)) {
    return {
      reused: true,
      verdict: {
        name: 'BINDING_MISMATCH',
        code: 3,
        fact: null,
        rpc: rpcUrl,
        error: 'This nonce was already used; issue a fresh nonce and prove again.',
      },
    };
  }
  const verdict = await verifyOffchain({
    rpcUrl,
    pinned,
    proof,
    use: { callerIdentity, purpose, nonce: unhex(nonceHex) },
    fetchFn,
  });
  return { reused: false, verdict };
}

/**
 * A gated action from its LEZ v0.4.1 Act transaction (`getTransaction` result `[base64 borsh, block id]`),
 * decoded through `js/gate-verify`'s `decodeActTransaction` (no second decoder).
 */
export function gatedFromAct(result) {
  if (!Array.isArray(result)) throw new Error('getTransaction: not included');
  const decoded = decodeActTransaction(result[0]);
  if (!decoded) throw new Error('not a valid LEZ v0.4.1 Act transaction');
  return {
    actor: b58encode(decoded.actor),
    consumer: b58encode(decoded.consumer),
    slot: hex(decoded.slot),
    blockId: result[1],
  };
}

/**
 * Reads and verifies an on-chain gated action from the sequencer (`rpcUrl`) and optional indexer
 * (`eventsUrl`). Decodes the v0.4.1 Act via `js/gate-verify`, requires `getTransactionReceipt`
 * `success === true`, requires an explicit 64-hex `submissionIdHex` (no silent zero default),
 * and never calls `getEvents` on the sequencer URL.
 */
export async function verifyGatedAction({
  rpcUrl, eventsUrl, pinned, consumer, submissionIdHex, txHashHex, fetchFn,
}) {
  const subText = String(submissionIdHex ?? '').trim().replace(/^0x/i, '');
  if (!HEX32.test(subText)) {
    throw new Error('deployment config is missing a valid 64-hex submission_id');
  }
  const txText = String(txHashHex ?? '').trim().replace(/^0x/i, '');
  if (!HEX32.test(txText)) {
    throw new Error('Act transaction hash must be 64 hex characters');
  }
  const submissionId = unhex(subText);
  const txHash = unhex(txText);
  const tx = await rpcCall(rpcUrl, 'getTransaction', [txText], fetchFn);
  const act = gatedFromAct(tx);
  const receipt = await readTransactionReceipt(rpcUrl, txText, fetchFn);
  if (!receipt || receipt.success !== true) {
    return {
      act,
      receipt,
      applied: false,
      usedIndexer: false,
      verdict: {
        name: 'NO_FACT',
        code: 1,
        fact: null,
        rpc: rpcUrl,
        error: 'the Act transaction reverted or has no receipt',
      },
    };
  }
  const proof = { gate: pinned.gate, slot: unhex(act.slot) };
  const indexer = typeof eventsUrl === 'string' && eventsUrl.trim().length > 0 ? eventsUrl.trim() : undefined;
  const verdict = indexer
    ? await verifyOnchainUse({ rpcUrl, eventsUrl: indexer, pinned, proof, consumer, submissionId, txHash, fetchFn })
    : await verifyOnchainTx({
      rpcUrl,
      pinned,
      proof,
      consumer,
      submissionId,
      txHash,
      fetchFn,
      actTx: {
        actor: b58decode32(act.actor),
        consumer: b58decode32(act.consumer),
        slot: unhex(act.slot),
        applied: true,
        blockId: act.blockId,
      },
    });
  return { act, receipt, applied: true, usedIndexer: Boolean(indexer), verdict };
}

/** "Same proof, both ways" (spec §5): the consumer's result and the library's, side by side. */
export function bothWays({ actApplied, consumerError }, verdict) {
  const onchain = actApplied ? 'OK' : (consumerError?.match(/consumer: ([A-Z_]+)/)?.[1] ?? 'REFUSED');
  return { onchain, offchain: verdict.name, agree: onchain === verdict.name };
}

/** Parse a pasted proof object (from the wallet or `gate-cli prove`). */
export function parseProofObject(text) {
  const p = JSON.parse(text);
  if (typeof p.gate !== 'string' || typeof p.slot !== 'string' || !/^[0-9a-f]{64}$/.test(p.slot)) {
    throw new Error('a proof object has gate (base58) and slot (64 hex)');
  }
  return { gate: b58decode32(p.gate), slot: Uint8Array.from(p.slot.match(/../g).map((h) => parseInt(h, 16))), raw: p };
}
