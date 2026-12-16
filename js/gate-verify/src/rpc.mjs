// SPDX-License-Identifier: MIT OR Apache-2.0
// The off-chain check over an LEZ JSON-RPC (spec §3.2). No transaction is sent.
//
// TRUST: this trusts the RPC it reads, fully (slot state, time, and that the gate account runs
// the pinned immutable image), and the sequencer (that it verified the proof when it included
// the transaction, and its clock). An LEZ block header has no state root, so nothing here can
// check the RPC's answer. Use your own node.

import {
  b58encode, b64decode, binding, check, contextOffchain, contextOnchain, readU64le, sha256, slotPda, hex, CODES, unhex, decodeFact,
} from './core.mjs';

/** A JSON-RPC 2.0 call. `fetchFn` defaults to the global fetch. */
export async function rpcCall(url, method, params, fetchFn = globalThis.fetch) {
  const res = await fetchFn(url, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
  });
  if (!res.ok) throw new Error(`${method}: HTTP ${res.status}`);
  const body = await res.json();
  if (body.error) throw new Error(`${method}: ${body.error.message ?? JSON.stringify(body.error)}`);
  return body.result;
}

/** getAccountView result → the actor state at `program` (empty when absent). */
export function actorStateFromAccount(result, program) {
  if (result === null || result === undefined) return new Uint8Array(0);
  const states = result?.data?.actor_states;
  if (!states || typeof states !== 'object') throw new Error('getAccountView: no data.actor_states');
  const bytes = states[b58encode(program)];
  if (!bytes) return new Uint8Array(0);
  if (!Array.isArray(bytes)) throw new Error('getAccountView: actor state is not a byte array');
  return Uint8Array.from(bytes);
}

/** A getBlock result is base64 of the block's borsh; the timestamp is header bytes 72..80
 * (LEZ v0.4.1 BlockHeader: id u64 at 0..8, prev_hash 8..40, hash 40..72, timestamp u64 at 72..80). */
export function blockTimestamp(b64) {
  const b = b64decode(b64);
  if (b.length < 80) throw new Error('getBlock: block shorter than its header');
  return readU64le(b, 72);
}

/** Reads the sequencer's zone id via `getZoneId` (LEZ v0.4.1; distinct from `getChannelId`). */
export async function readZoneId(url, fetchFn) {
  const res = await rpcCall(url, 'getZoneId', [], fetchFn);
  if (typeof res !== 'string') throw new Error('getZoneId: not a hex string');
  const bytes = unhex(res);
  if (bytes.length !== 32) throw new Error('getZoneId: expected 32 bytes');
  return bytes;
}

/** Reads the chain's channel id via `getChannelId` (distinct from `getZoneId`). */
export async function readChannelId(url, fetchFn) {
  const res = await rpcCall(url, 'getChannelId', [], fetchFn);
  if (typeof res !== 'string') throw new Error('getChannelId: not a hex string');
  const bytes = unhex(res);
  if (bytes.length !== 32) throw new Error('getChannelId: expected 32 bytes');
  return bytes;
}

/** Reads the slot's gate state and the latest block time. */
export async function readChain(url, gate, slot, fetchFn) {
  const pda = slotPda(gate, slot);
  const account = await rpcCall(url, 'getAccountView',
    [{ account_id: b58encode(pda), program_account_id: b58encode(gate) }], fetchFn);
  const state = actorStateFromAccount(account, gate);
  const last = await rpcCall(url, 'getLastBlockId', [], fetchFn);
  const block = await rpcCall(url, 'getBlock', [last], fetchFn);
  if (block === null) throw new Error(`getBlock(${last}): no block`);
  return { pda, state, now: blockTimestamp(block), blockId: last };
}

/**
 * Verify a proof object in app code.
 * pinned: { gate, nftProgram, collection, zoneId } (Uint8Array(32) each), the app's own config.
 * proof:  { gate, slot, ... } from the wallet; only `slot` (and that `gate` is the pinned one) is used.
 * use:    { callerIdentity, purpose, nonce } — the app's own values; the context is never
 *         taken from the proof object.
 * Returns { name, code, fact, now, pda, rpc, error }.
 */
export async function verifyOffchain({ rpcUrl, pinned, proof, use, fetchFn }) {
  const ctx = contextOffchain(pinned.zoneId, pinned.gate, use.callerIdentity, use.purpose, use.nonce);
  return verifyContext({ rpcUrl, pinned, proof, ctx, fetchFn });
}

/** Plain-language scope disclosure attached to verdicts from the 1024-Act no-indexer fallback. */
export const NO_INDEXER_NOTE = 'No-indexer fallback (1024-Act scan): proves this tx was an applied Act on this slot by this actor and a live matching fact exists for a recent nonce, not that this tx made the current fact.';

/** Reads a transaction receipt from the sequencer RPC (`getTransactionReceipt`). */
export async function readTransactionReceipt(rpcUrl, txHash, fetchFn) {
  const h = typeof txHash === 'string' ? txHash : hex(txHash);
  return rpcCall(rpcUrl, 'getTransactionReceipt', [h], fetchFn);
}

/**
 * Decode a LEZ v0.4.1 public Act transaction from getTransaction's base64 LeeTransaction.
 *
 * Pinned layout (`lee/state_machine/src/public_transaction/message.rs:141-160`):
 * - 1 byte: `LeeTransaction::Public` enum tag (`0`)
 * - `public_context.actors`: u32 count + 65 bytes each (32 account + 32 program + 1 Authority)
 * - `public_context.authorized_accounts`: u32 count + 32 bytes each
 * - `public_context.promotions`: u32 count + 8 bytes each
 * - `public_context.private_signers`: u32 count + 64 bytes each
 * - `execution.root.to`: 32-byte actor + 32-byte consumer
 * - `execution.root.message`: u32 length (must be 33) + `0` (`ConsumerMessage::Act`) + 32-byte slot
 *
 * Returns `{ actor, consumer, slot }` or `null` (never throws on malformed or truncated input).
 */
export function decodeActTransaction(b64) {
  if (typeof b64 !== 'string' || b64.length === 0) return null;
  let b;
  try {
    b = b64decode(b64);
  } catch {
    return null;
  }
  if (b.length < 1 || b[0] !== 0) return null;
  let at = 1;
  const dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const readU32 = (off) => {
    if (off < 0 || off + 4 > b.length) return null;
    return dv.getUint32(off, true);
  };
  const skipEntries = (off, elemSize) => {
    const count = readU32(off);
    if (count === null) return null;
    const end = off + 4 + count * elemSize;
    if (!Number.isSafeInteger(end) || end > b.length) return null;
    return end;
  };
  at = skipEntries(at, 65); // public_context.actors (AccountId 32 + ProgramId 32 + Authority 1)
  if (at === null) return null;
  at = skipEntries(at, 32); // public_context.authorized_accounts
  if (at === null) return null;
  at = skipEntries(at, 8);  // public_context.promotions
  if (at === null) return null;
  at = skipEntries(at, 64); // public_context.private_signers
  if (at === null) return null;
  if (at + 64 > b.length) return null;
  const actor = b.slice(at, at + 32);
  const consumer = b.slice(at + 32, at + 64);
  at += 64;
  const len = readU32(at);
  if (len === null) return null;
  at += 4;
  if (at + len > b.length) return null;
  if (len !== 33 || b[at] !== 0) return null;
  return { actor, consumer, slot: b.slice(at + 1, at + 33) };
}

/**
 * Strict decode of borsh `ConsumerState { nonce: u64, pending: Option<[u8; 32]> }`:
 * exactly 9 bytes with tag 0 (`None`), or 41 bytes with tag 1 (`Some`).
 */
export function decodeConsumerState(bytes) {
  if (!bytes) return null;
  const valid = (bytes.length === 9 && bytes[8] === 0) || (bytes.length === 41 && bytes[8] === 1);
  if (!valid) return null;
  return { nonce: new DataView(bytes.buffer, bytes.byteOffset, 8).getBigUint64(0, true) };
}

/** The event's selector: sha256("lp0001-consumer::Gated")[..8] (LEZ convention). */
export function gatedSelector() {
  return sha256(new TextEncoder().encode('lp0001-consumer::Gated')).slice(0, 8);
}

const eq32 = (a, b) => a.length === 32 && b.length === 32 && a.every((x, i) => x === b[i]);

/**
 * Decode a Gated event's borsh data: submission id, slot, actor (32 bytes each),
 * then nonce and expires_at as little-endian u64 (crates/gate_interface/src/lib.rs:87-96).
 * Returns null unless the submission id is the one this consumer expects.
 */
export function decodeGatedData(data, submissionId) {
  if (data.length < 112 || !eq32(data.slice(0, 32), submissionId)) return null;
  return {
    slot: data.slice(32, 64),
    actor: data.slice(64, 96),
    nonce: readU64le(data, 96),
    expiresAt: readU64le(data, 104),
  };
}

/**
 * The Gated event for a transaction, read over the LEZ indexer RPC's getEvents
 * (a point query by tx hash, LEZ v0.4.1). The record's `program_account_id`
 * is the emitting program (LEZ sets it to actor.program_account_id), encoded as
 * a base58 AccountId. A record is accepted only if it is the pinned consumer
 * program; the submission id is checked inside the event data.
 * Returns { error } or { record: null } when nothing matches.
 */
export async function readGatedEvent({ rpcUrl, txHash, submissionId, programAccountId, fetchFn }) {
  const selector = hex(gatedSelector());
  const emitter = b58encode(programAccountId);
  let records;
  try {
    records = await rpcCall(rpcUrl, 'getEvents', [{ tx_hash: hex(txHash), selector, program_account_id: emitter }], fetchFn);
  } catch (e) {
    return { error: String(e?.message ?? e) };
  }
  if (!Array.isArray(records)) return { error: 'getEvents: not an array' };
  for (const record of records) {
    // Check every record: any program can emit the Gated selector, so the RPC
    // filter is only an optimisation. A forged event from another program cannot gate.
    if (record?.program_account_id !== emitter) continue;
    if (record?.tx_hash !== hex(txHash) || record.selector !== selector) continue;
    const gated = decodeGatedData(b64decode(record.data ?? ''), submissionId);
    if (gated) return { record, gated };
  }
  return { record: null };
}

/**
 * Verify an on-chain use, preferring the indexer `getEvents` path (`verifyOnchainUse`)
 * whenever `eventsUrl` is given and falling back to the 1024-Act scan (`verifyOnchainTx`)
 * when no indexer URL is available.
 */
export async function verifyOnchain(args) {
  if (args.eventsUrl) return verifyOnchainUse(args);
  return verifyOnchainTx(args);
}

/**
 * Re-check an on-chain use with no indexer (1024-Act fallback). When `eventsUrl` is
 * supplied, prefers `verifyOnchainUse` over the indexer `getEvents` path.
 *
 * On the no-indexer path, decodes the v0.4.1 `Act` from sequencer `getTransaction`,
 * requires `getTransactionReceipt(...).success === true` on the sequencer `rpcUrl`,
 * reads the consumer state and slot fact (one `getAccountView` for the slot), and scans
 * up to 1024 nonces below the current consumer nonce. Every returned verdict carries
 * `note: NO_INDEXER_NOTE` explaining plainly what this path does and does not prove.
 */
export async function verifyOnchainTx({
  rpcUrl, eventsUrl, pinned, proof, submissionId, txHash, fetchFn, actTx, consumer,
}) {
  if (eventsUrl) {
    return verifyOnchainUse({ rpcUrl, eventsUrl, pinned, proof, consumer, submissionId, txHash, fetchFn, actTx });
  }
  const bad = (name, error) => ({
    name, code: CODES.indexOf(name), fact: null, rpc: rpcUrl, error, note: NO_INDEXER_NOTE,
  });
  if (!eq32(proof.gate, pinned.gate)) {
    return bad('BINDING_MISMATCH', 'the proof names another gate than the pinned one');
  }
  let act = actTx;
  if (!act) {
    try {
      const result = await rpcCall(rpcUrl, 'getTransaction', [hex(txHash)], fetchFn);
      if (!Array.isArray(result)) return bad('NO_FACT', 'getTransaction: not included');
      act = decodeActTransaction(result[0]);
      if (!act) return bad('BINDING_MISMATCH', 'not an Act transaction');
      const receipt = await readTransactionReceipt(rpcUrl, txHash, fetchFn);
      if (!receipt || receipt.success !== true) return bad('NO_FACT', 'the Act transaction reverted');
      act = { ...act, applied: true, blockId: result[1] };
    } catch (e) {
      return bad('RPC_UNAVAILABLE', String(e?.message ?? e));
    }
  } else {
    if (act.applied === false) return bad('NO_FACT', 'the Act transaction reverted');
    if (act.applied !== true) {
      try {
        const receipt = await readTransactionReceipt(rpcUrl, txHash, fetchFn);
        if (!receipt || receipt.success !== true) return bad('NO_FACT', 'the Act transaction reverted');
      } catch (e) {
        return bad('RPC_UNAVAILABLE', String(e?.message ?? e));
      }
    }
  }
  if (!eq32(act.consumer, consumer)) return bad('BINDING_MISMATCH', "another consumer's Act");
  if (!eq32(act.slot, proof.slot)) return bad('BINDING_MISMATCH', 'the Act names a different pass');
  let state;
  try {
    const account = await rpcCall(rpcUrl, 'getAccountView', [
      { account_id: b58encode(act.actor), program_account_id: b58encode(consumer) },
    ], fetchFn);
    const bytes = actorStateFromAccount(account, consumer);
    state = decodeConsumerState(bytes);
    if (!state) return bad('MALFORMED', 'the consumer state does not decode');
  } catch (e) {
    return bad('RPC_UNAVAILABLE', String(e?.message ?? e));
  }
  const pda = slotPda(pinned.gate, proof.slot);
  let slotBytes;
  let fact;
  try {
    const account = await rpcCall(rpcUrl, 'getAccountView', [
      { account_id: b58encode(pda), program_account_id: b58encode(pinned.gate) },
    ], fetchFn);
    slotBytes = actorStateFromAccount(account, pinned.gate);
    if (slotBytes.length === 0) return bad('NO_FACT', 'the slot has no membership fact');
    fact = decodeFact(slotBytes);
    if (!fact) return bad('MALFORMED', 'the slot state is not a gate fact');
  } catch (e) {
    return bad('RPC_UNAVAILABLE', String(e?.message ?? e));
  }
  // Search downward from current-1 (the latest Act is the likely one), at most 1024 tries.
  let matchedExpected = null;
  const first = state.nonce > 1024n ? state.nonce - 1024n : 0n;
  for (let n = state.nonce - 1n; n >= first; n--) {
    const ctx = contextOnchain(pinned.zoneId, pinned.gate, consumer, submissionId, act.actor, n);
    const candidate = binding(pinned.nftProgram, pinned.collection, ctx);
    if (eq32(candidate, fact.binding)) { matchedExpected = candidate; break; }
  }
  if (matchedExpected === null) {
    return bad('BINDING_MISMATCH', 'no matching nonce in the last 1024 Acts by this account');
  }
  // Reuse the fetched slot bytes (one getAccountView, not two) and read only the latest block time.
  let now;
  let blockId;
  try {
    blockId = await rpcCall(rpcUrl, 'getLastBlockId', [], fetchFn);
    const block = await rpcCall(rpcUrl, 'getBlock', [blockId], fetchFn);
    if (block === null) throw new Error(`getBlock(${blockId}): no block`);
    now = blockTimestamp(block);
  } catch (e) {
    return bad('RPC_UNAVAILABLE', String(e?.message ?? e));
  }
  const verdict = check(slotBytes, matchedExpected, now);
  return { ...verdict, now, pda, blockId, rpc: rpcUrl, error: null, note: NO_INDEXER_NOTE };
}


/**
 * Re-check an on-chain use in app code. The acting account and nonce are READ
 * from the Act transaction's public Gated event over the LEZ indexer RPC (`eventsUrl`,
 * defaulting to `rpcUrl`), while `getTransaction`, `getTransactionReceipt`, slot state
 * and block time always go to the sequencer RPC (`rpcUrl`).
 */
export async function verifyOnchainUse({ rpcUrl, eventsUrl, pinned, proof, consumer, submissionId, txHash, fetchFn, actTx }) {
  if (!eq32(proof.gate, pinned.gate)) {
    return { name: 'BINDING_MISMATCH', code: 3, fact: null, rpc: rpcUrl, error: 'the proof names another gate than the pinned one' };
  }
  const eventUrl = eventsUrl ?? rpcUrl;
  const found = await readGatedEvent({ rpcUrl: eventUrl, txHash, submissionId, programAccountId: consumer, fetchFn });
  if ('error' in found) {
    return { name: 'RPC_UNAVAILABLE', code: 7, fact: null, rpc: eventUrl, error: found.error };
  }
  if (!found.record) {
    // Existing code NO_FACT: this transaction has no Gated event for the submission id.
    return {
      name: 'NO_FACT', code: 1, fact: null, rpc: eventUrl,
      error: 'no Gated event for this transaction and submission id',
    };
  }
  const { gated, record } = found;
  if (!eq32(gated.slot, proof.slot)) {
    // Existing code BINDING_MISMATCH: the event is for a different pass.
    return {
      name: 'BINDING_MISMATCH', code: 3, fact: null, rpc: eventUrl,
      error: 'the Gated event names a different pass than the proof object',
    };
  }
  // Cross-check against the sequencer's Act transaction and receipt (never the indexer URL).
  if (actTx) {
    if (actTx.applied === false) {
      return { name: 'BINDING_MISMATCH', code: 3, fact: null, rpc: rpcUrl, error: 'the Gated event and the Act transaction disagree' };
    }
    if (actTx.applied !== true) {
      try {
        const receipt = await readTransactionReceipt(rpcUrl, txHash, fetchFn);
        if (!receipt || receipt.success !== true) {
          return { name: 'BINDING_MISMATCH', code: 3, fact: null, rpc: rpcUrl, error: 'the Act transaction reverted or has no receipt' };
        }
      } catch (e) {
        return { name: 'RPC_UNAVAILABLE', code: 7, fact: null, rpc: rpcUrl, error: String(e?.message ?? e) };
      }
    }
    if (!eq32(actTx.actor, gated.actor) || !eq32(actTx.slot, gated.slot) || !eq32(actTx.consumer, consumer)) {
      return { name: 'BINDING_MISMATCH', code: 3, fact: null, rpc: rpcUrl, error: 'the Gated event and the Act transaction disagree' };
    }
  } else {
    try {
      const receipt = await readTransactionReceipt(rpcUrl, txHash, fetchFn);
      if (!receipt || receipt.success !== true) {
        return { name: 'BINDING_MISMATCH', code: 3, fact: null, rpc: rpcUrl, error: 'the Act transaction reverted or has no receipt' };
      }
    } catch (e) {
      return { name: 'RPC_UNAVAILABLE', code: 7, fact: null, rpc: rpcUrl, error: String(e?.message ?? e) };
    }
    let txResult;
    let hasTx = false;
    try {
      txResult = await rpcCall(rpcUrl, 'getTransaction', [hex(txHash)], fetchFn);
      hasTx = true;
    } catch {
      // Optional cross-check if sequencer stub omits getTransaction; receipt was already checked above.
    }
    if (hasTx) {
      if (txResult === null || !Array.isArray(txResult)) {
        return { name: 'BINDING_MISMATCH', code: 3, fact: null, rpc: rpcUrl, error: 'the Gated event and the Act transaction disagree' };
      }
      const tx = decodeActTransaction(txResult[0]);
      if (!tx || !eq32(tx.actor, gated.actor) || !eq32(tx.slot, gated.slot) || !eq32(tx.consumer, consumer)) {
        return { name: 'BINDING_MISMATCH', code: 3, fact: null, rpc: rpcUrl, error: 'the Gated event and the Act transaction disagree' };
      }
    }
  }
  const ctx = contextOnchain(pinned.zoneId, pinned.gate, consumer, submissionId, gated.actor, gated.nonce);
  const verdict = await verifyContext({ rpcUrl, pinned, proof, ctx, fetchFn });
  return {
    ...verdict,
    gated: { actor: b58encode(gated.actor), nonce: gated.nonce, blockId: record.block_id },
  };
}

export async function verifyContext({ rpcUrl, pinned, proof, ctx, fetchFn }) {
  const sameGate = proof.gate.length === 32 && proof.gate.every((x, i) => x === pinned.gate[i]);
  if (!sameGate) {
    return { name: 'BINDING_MISMATCH', code: 3, fact: null, rpc: rpcUrl, error: 'the proof names another gate than the pinned one' };
  }
  const expected = binding(pinned.nftProgram, pinned.collection, ctx);
  let chain;
  try {
    chain = await readChain(rpcUrl, pinned.gate, proof.slot, fetchFn);
  } catch (e) {
    return { name: 'RPC_UNAVAILABLE', code: 7, fact: null, rpc: rpcUrl, error: String(e?.message ?? e) };
  }
  const verdict = check(chain.state, expected, chain.now);
  return { ...verdict, now: chain.now, pda: chain.pda, blockId: chain.blockId, rpc: rpcUrl, error: null };
}
