// SPDX-License-Identifier: MIT OR Apache-2.0
// Extracts and runs every ```js snippet in docs/INTEGRATION-GUIDE.md and js/gate-verify/README.md
// against the real local exports and a fake LEZ RPC / Names Wallet bridge so doc examples cannot rot.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import * as gateVerify from '../src/index.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(HERE, '../../..');

const PACKAGE_MAP = {
  '@lp0001-nft-gate/gate-verify': resolve(REPO_ROOT, 'js/gate-verify/src/index.mjs'),
  '@lp0001-nft-gate/wallet-shim': resolve(REPO_ROOT, 'js/wallet-shim/src/membership.mjs'),
};

/** Extract all ```js fenced code blocks from a markdown file. */
function extractJsSnippets(mdPath) {
  const src = readFileSync(mdPath, 'utf8');
  const blocks = [];
  const re = /```js\r?\n([\s\S]*?)```/g;
  let m;
  while ((m = re.exec(src)) !== null) {
    blocks.push(m[1]);
  }
  return blocks;
}

/**
 * Resolve every static `import { ... } from '...'` statement in a snippet against real local files,
 * asserting that every named export actually exists, and return `{ code, bindings }`.
 */
async function resolveSnippetImports(code, mdPath) {
  const bindings = {};
  const importRe = /^import\s*\{([^}]+)\}\s*from\s*['"]([^'"]+)['"]\s*;?\s*$/gm;
  const matches = [...code.matchAll(importRe)];
  for (const m of matches) {
    const names = m[1].split(',').map((s) => s.trim()).filter(Boolean);
    const spec = m[2];
    const targetPath = PACKAGE_MAP[spec] ?? resolve(dirname(mdPath), spec);
    const mod = await import(pathToFileURL(targetPath).href);
    for (const rawName of names) {
      const [orig, alias] = rawName.split(/\s+as\s+/).map((s) => s.trim());
      assert.ok(
        orig in mod,
        `doc snippet in ${mdPath} imports missing export '${orig}' from '${spec}' (${targetPath})`,
      );
      bindings[alias ?? orig] = mod[orig];
    }
  }
  const stripped = code.replace(importRe, '');
  return { code: stripped, bindings };
}

/** Build a fake LEZ v0.4.1 borsh BlockHeader (base64) with timestamp at bytes 72..80. */
function fakeBlockB64(blockId, timestampMs) {
  const buf = new Uint8Array(80);
  const dv = new DataView(buf.buffer);
  dv.setBigUint64(0, BigInt(blockId), true);
  dv.setBigUint64(72, BigInt(timestampMs), true);
  return Buffer.from(buf).toString('base64');
}

/** Create a fake LEZ sequencer + indexer fetch implementation backed by live off-chain & on-chain state. */
function makeFakeFetch({ gate, slotBytesByPda, blockTimeMs, eventRecord, receiptSuccess = true, actTxB64, consumer, consumerState, actor }) {
  const gateB58 = gateVerify.b58encode(gate);
  const consumerB58 = consumer ? gateVerify.b58encode(consumer) : null;
  const actorB58 = actor ? gateVerify.b58encode(actor) : null;

  return async (_url, opts) => {
    const req = JSON.parse(opts.body);
    const { method, params } = req;
    let result;
    if (method === 'getAccountView') {
      const { account_id, program_account_id } = params[0];
      if (program_account_id === gateB58 && slotBytesByPda.has(account_id)) {
        result = { data: { actor_states: { [gateB58]: Array.from(slotBytesByPda.get(account_id)) } } };
      } else if (consumerB58 && program_account_id === consumerB58 && account_id === actorB58) {
        result = { data: { actor_states: { [consumerB58]: Array.from(consumerState) } } };
      } else {
        result = null;
      }
    } else if (method === 'getLastBlockId') {
      result = 42;
    } else if (method === 'getBlock') {
      result = fakeBlockB64(params[0], blockTimeMs);
    } else if (method === 'getEvents') {
      result = eventRecord ? [eventRecord] : [];
    } else if (method === 'getTransactionReceipt') {
      result = { success: receiptSuccess };
    } else if (method === 'getTransaction') {
      result = actTxB64 ? [actTxB64, 42] : null;
    } else {
      throw new Error(`unexpected RPC method in docs snippet test: ${method}`);
    }
    return {
      ok: true,
      status: 200,
      json: async () => ({ jsonrpc: '2.0', id: req.id, result }),
    };
  };
}

/** Encode a Gated event (112 bytes borsh) as base64. */
function encodeGatedEventB64({ submissionId, slot, actor, nonce, expiresAt }) {
  const buf = gateVerify.concat(
    submissionId,
    slot,
    actor,
    gateVerify.u64le(nonce),
    gateVerify.u64le(expiresAt),
  );
  return Buffer.from(buf).toString('base64');
}

const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;

async function runSnippetCode(code, env) {
  const keys = Object.keys(env);
  const values = Object.values(env);
  const fn = new AsyncFunction(...keys, code);
  return fn(...values);
}

test('js/gate-verify/README.md: every JS snippet runs against real exports and fake RPC', async () => {
  const mdPath = resolve(REPO_ROOT, 'js/gate-verify/README.md');
  const snippets = extractJsSnippets(mdPath);
  assert.equal(snippets.length, 2, 'expected 2 JS snippets in js/gate-verify/README.md');

  const actVectors = JSON.parse(readFileSync(resolve(REPO_ROOT, 'vectors/act-tx-vector.json'), 'utf8'));
  const actOk = actVectors.find((v) => v.name === 'act-tx-ok-v041');
  assert.ok(actOk);

  const gateBytes = gateVerify.unhex(actOk.gate);
  const gateB58 = gateVerify.b58encode(gateBytes);
  const nftBytes = gateVerify.b58decode32('DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w');
  const collectionBytes = gateVerify.unhex(actOk.collection);
  const collectionB58 = gateVerify.b58encode(collectionBytes);
  const zoneBytes = gateVerify.unhex('52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb');
  const slotBytes = gateVerify.unhex(actOk.slot);
  const slotPdaB58 = gateVerify.b58encode(gateVerify.slotPda(gateBytes, slotBytes));
  const consumerBytes = gateVerify.unhex(actOk.consumer);
  const consumerB58 = gateVerify.b58encode(consumerBytes);
  const submissionIdBytes = gateVerify.unhex(actOk.submission_id);
  const actorBytes = gateVerify.unhex(actOk.expected_decode.actor);

  const notBefore = 1_763_500_200_000n;
  const expiresAt = 1_763_503_800_000n;
  const nowMs = 1_763_500_201_000n;

  // Deterministic nonce so we can pre-seed the matching off-chain Fact on the fake chain.
  const fixedNonce = new Uint8Array(32).fill(0x2a);
  const origGetRandomValues = globalThis.crypto.getRandomValues.bind(globalThis.crypto);
  const origFetch = globalThis.fetch;

  const offchainCtx = gateVerify.contextOffchain(
    zoneBytes,
    gateBytes,
    new TextEncoder().encode('members_door_ui'),
    new TextEncoder().encode('Check in this app'),
    fixedNonce,
  );
  const offchainFact = gateVerify.encodeFact({
    binding: gateVerify.binding(nftBytes, collectionBytes, offchainCtx),
    notBefore,
    expiresAt,
  });

  const onchainNonce = 4999n; // matches actOk.consumer_state [136, 19, ...] = 5000 -> previous nonce 4999
  const onchainCtx = gateVerify.contextOnchain(
    zoneBytes,
    gateBytes,
    consumerBytes,
    submissionIdBytes,
    actorBytes,
    onchainNonce,
  );
  const onchainFact = gateVerify.encodeFact({
    binding: gateVerify.binding(nftBytes, collectionBytes, onchainCtx),
    notBefore,
    expiresAt,
  });

  const walletProof = {
    gate: gateB58,
    slot: actOk.slot,
    not_before: Number(notBefore),
    expires_at: Number(expiresAt),
    tx_hash: actOk.tx_hash,
  };

  try {
    // 1) Off-chain snippet
    const shown1 = [];
    const s1 = await resolveSnippetImports(snippets[0], mdPath);
    globalThis.crypto.getRandomValues = (arr) => { arr.set(fixedNonce); return arr; };
    globalThis.fetch = makeFakeFetch({
      gate: gateBytes,
      slotBytesByPda: new Map([[slotPdaB58, offchainFact]]),
      blockTimeMs: nowMs,
    });
    await runSnippetCode(s1.code, {
      ...s1.bindings,
      GATE_B58: gateB58,
      COLLECTION_B58: collectionB58,
      walletProof,
      show: (...args) => shown1.push(args),
    });
    assert.equal(shown1.length, 1);
    assert.equal(shown1[0][0], 'Valid');
    assert.match(shown1[0][1], /trusted for this answer/);

    // 2) On-chain snippet (with indexer)
    const shown2 = [];
    const s2 = await resolveSnippetImports(snippets[1], mdPath);
    const eventRecord = {
      program_account_id: consumerB58,
      tx_hash: actOk.tx_hash,
      selector: gateVerify.hex(gateVerify.gatedSelector()),
      data: encodeGatedEventB64({
        submissionId: submissionIdBytes,
        slot: slotBytes,
        actor: actorBytes,
        nonce: onchainNonce,
        expiresAt,
      }),
      block_id: 42,
    };
    globalThis.fetch = makeFakeFetch({
      gate: gateBytes,
      slotBytesByPda: new Map([[slotPdaB58, onchainFact]]),
      blockTimeMs: nowMs,
      eventRecord,
      actTxB64: actOk.tx_b64,
      consumer: consumerBytes,
      consumerState: actOk.consumer_state,
      actor: actorBytes,
    });
    const pinned = {
      gate: gateBytes,
      nftProgram: nftBytes,
      collection: collectionBytes,
      zoneId: zoneBytes,
    };
    await runSnippetCode(s2.code, {
      ...s2.bindings,
      INDEXER_URL: 'https://indexer.example.test',
      pinned,
      walletProof,
      CONSUMER_B58: consumerB58,
      SUBMISSION_ID_HEX: actOk.submission_id,
      ACT_TX_HASH_HEX: actOk.tx_hash,
      show: (...args) => shown2.push(args),
    });
    assert.equal(shown2.length, 1);
    assert.equal(shown2[0][0], 'Valid');
    assert.match(shown2[0][1], /^actor /);

    // 2b) Same on-chain snippet without indexer (verifies NO_INDEXER_NOTE path too)
    const shown2NoIndexer = [];
    await runSnippetCode(s2.code, {
      ...s2.bindings,
      INDEXER_URL: undefined,
      pinned,
      walletProof,
      CONSUMER_B58: consumerB58,
      SUBMISSION_ID_HEX: actOk.submission_id,
      ACT_TX_HASH_HEX: actOk.tx_hash,
      show: (...args) => shown2NoIndexer.push(args),
    });
    assert.equal(shown2NoIndexer.length, 1);
    assert.equal(shown2NoIndexer[0][0], 'Valid');
    assert.equal(shown2NoIndexer[0][1], gateVerify.NO_INDEXER_NOTE);
  } finally {
    globalThis.crypto.getRandomValues = origGetRandomValues;
    globalThis.fetch = origFetch;
  }
});

test('docs/INTEGRATION-GUIDE.md: every JS snippet runs end-to-end against real exports and fake wallet/RPC', async () => {
  const mdPath = resolve(REPO_ROOT, 'docs/INTEGRATION-GUIDE.md');
  const snippets = extractJsSnippets(mdPath);
  assert.equal(snippets.length, 5, 'expected 5 JS snippets in docs/INTEGRATION-GUIDE.md');

  // Resolve and validate every snippet's imports independently first.
  const allBindings = {};
  const strippedBodies = [];
  for (const snippet of snippets) {
    const { code, bindings } = await resolveSnippetImports(snippet, mdPath);
    Object.assign(allBindings, bindings);
    strippedBodies.push(code);
  }

  const actVectors = JSON.parse(readFileSync(resolve(REPO_ROOT, 'vectors/act-tx-vector.json'), 'utf8'));
  const actOk = actVectors.find((v) => v.name === 'act-tx-ok-v041');

  const gateBytes = gateVerify.unhex(actOk.gate);
  const gateB58 = gateVerify.b58encode(gateBytes);
  const nftB58 = 'DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w';
  const nftBytes = gateVerify.b58decode32(nftB58);
  const collectionBytes = gateVerify.unhex(actOk.collection);
  const collectionB58 = gateVerify.b58encode(collectionBytes);
  const zoneBytes = gateVerify.unhex('52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb');
  const slotBytes = gateVerify.unhex(actOk.slot);
  const slotPdaB58 = gateVerify.b58encode(gateVerify.slotPda(gateBytes, slotBytes));
  const consumerBytes = gateVerify.unhex(actOk.consumer);
  const consumerB58 = gateVerify.b58encode(consumerBytes);
  const submissionIdBytes = gateVerify.unhex(actOk.submission_id);
  const actorBytes = gateVerify.unhex(actOk.expected_decode.actor);

  const notBefore = 1_763_500_200_000n;
  const expiresAt = 1_763_503_800_000n;
  const nowMs = 1_763_500_201_000n;
  const onchainNonce = 4999n;

  const slotBytesByPda = new Map();
  let lastIssuedNonceBytes = null;
  let lastPurpose = null;
  const okReply = (value) => JSON.stringify({ success: true, value, error: null });

  const fakeLogos = {
    callModuleAsync(modName, method, args, cb) {
      assert.equal(modName, 'names');
      if (method === 'request_membership_proof') {
        const body = JSON.parse(args[0]);
        assert.equal(body.program, nftB58);
        assert.equal(body.collection, collectionB58);
        lastPurpose = body.purpose;
        lastIssuedNonceBytes = gateVerify.unhex(body.nonce);
        // Seed the matching off-chain Fact on the fake chain.
        const ctx = gateVerify.contextOffchain(
          zoneBytes,
          gateBytes,
          new TextEncoder().encode('members_door_ui'),
          new TextEncoder().encode(lastPurpose),
          lastIssuedNonceBytes,
        );
        const fact = gateVerify.encodeFact({
          binding: gateVerify.binding(nftBytes, collectionBytes, ctx),
          notBefore,
          expiresAt,
        });
        slotBytesByPda.set(slotPdaB58, fact);
        cb(okReply({ request: 'req-proof-1', state: 'awaiting-approval' }));
      } else if (method === 'membership_proof_status') {
        assert.equal(args[0], 'req-proof-1');
        cb(okReply({
          request: 'req-proof-1',
          kind: 'membership_proof',
          state: 'done',
          collection: collectionB58,
          status: {
            state: 'ready',
            proof: {
              gate: gateB58,
              slot: actOk.slot,
              not_before: Number(notBefore),
              expires_at: Number(expiresAt),
              tx_hash: actOk.tx_hash,
            },
          },
          created: Number(notBefore),
          expires: Number(expiresAt),
        }));
      } else if (method === 'request_nft_access') {
        cb(okReply({ request: 'req-nft-1', state: 'pending' }));
      } else if (method === 'nft_request_status') {
        if (args[0] === 'req-nft-1' || args[0] === 'req-xfer-grant') {
          cb(okReply({ request: args[0], state: 'done' }));
        } else if (args[0] === 'req-xfer-1') {
          cb(okReply({ request: 'req-xfer-1', state: 'done', tx: 'ab'.repeat(32) }));
        } else {
          throw new Error(`unexpected nft_request_status id ${args[0]}`);
        }
      } else if (method === 'granted_nfts') {
        cb(okReply({
          accounts: ['Private/~deadbeef'],
          nfts: [{
            program: nftB58,
            account: 'Private/~deadbeef',
            account_kind: 'private',
            definition: collectionB58,
            token: 'copy',
            print_balance: 1,
            collection: { name: 'Door Pass' },
          }],
        }));
      } else if (method === 'nft_membership') {
        cb(okReply({ member: true, count: 1 }));
      } else if (method === 'request_nft_transfers') {
        cb(okReply({ request: 'req-xfer-grant', state: 'pending' }));
      } else if (method === 'propose_nft_transfer') {
        cb(okReply({ request: 'req-xfer-1', state: 'pending' }));
      } else {
        throw new Error(`unexpected Names Wallet method: ${method}`);
      }
    },
  };

  // Before snippet 2 runs, swap slot bytes to the on-chain Fact for verifyOnchain.
  const onchainCtx = gateVerify.contextOnchain(
    zoneBytes,
    gateBytes,
    consumerBytes,
    submissionIdBytes,
    actorBytes,
    onchainNonce,
  );
  const onchainFact = gateVerify.encodeFact({
    binding: gateVerify.binding(nftBytes, collectionBytes, onchainCtx),
    notBefore,
    expiresAt,
  });
  const eventRecord = {
    program_account_id: consumerB58,
    tx_hash: actOk.tx_hash,
    selector: gateVerify.hex(gateVerify.gatedSelector()),
    data: encodeGatedEventB64({
      submissionId: submissionIdBytes,
      slot: slotBytes,
      actor: actorBytes,
      nonce: onchainNonce,
      expiresAt,
    }),
    block_id: 42,
  };

  const origFetch = globalThis.fetch;
  const shown = [];
  try {
    globalThis.fetch = makeFakeFetch({
      gate: gateBytes,
      slotBytesByPda,
      blockTimeMs: nowMs,
      eventRecord,
      actTxB64: actOk.tx_b64,
      consumer: consumerBytes,
      consumerState: actOk.consumer_state,
      actor: actorBytes,
    });

    // Combine snippets 0..4 in one sequential scope (wrapping snippet 1 & 2 in blocks so `const v` doesn't collide),
    // switching the fake slot to the on-chain fact between snippet 1 (off-chain) and snippet 2 (on-chain).
    const combined = [
      strippedBodies[0],
      `{ ${strippedBodies[1]} }`,
      `switchToOnchainFact();`,
      `{ ${strippedBodies[2]} }`,
      strippedBodies[3],
      strippedBodies[4],
    ].join('\n');

    await runSnippetCode(combined, {
      ...allBindings,
      logos: fakeLogos,
      GATE_B58: gateB58,
      COLLECTION_B58: collectionB58,
      INDEXER_URL: 'https://indexer.example.test',
      CONSUMER_B58: consumerB58,
      SUBMISSION_ID_HEX: actOk.submission_id,
      ACT_TX_HASH_HEX: actOk.tx_hash,
      walletProof: {
        gate: gateB58,
        slot: actOk.slot,
        not_before: Number(notBefore),
        expires_at: Number(expiresAt),
        tx_hash: actOk.tx_hash,
      },
      switchToOnchainFact: () => slotBytesByPda.set(slotPdaB58, onchainFact),
      show: (...args) => shown.push(args),
    });

    assert.ok(shown.some((args) => args[0] === 'Status: ready'), 'expected ready status');
    assert.ok(shown.some((args) => args[0] === 'Valid'), 'expected off-chain Valid verdict');
    assert.ok(shown.some((args) => typeof args[0] === 'string' && args[0].startsWith('Valid (')), 'expected on-chain Valid verdict');
    assert.ok(
      shown.some((args) => Array.isArray(args[0]) && args[0][0] === 'Door Pass: copy (1) on Private/~deadbeef' && args[1] === 'member=true count=1'),
      'expected granted_nfts + nft_membership output',
    );
    assert.ok(
      shown.some((args) => args[0] === `Sent. Transaction ${'ab'.repeat(32)}`),
      'expected polled transfer tx output',
    );
  } finally {
    globalThis.fetch = origFetch;
  }
});

test('docs/WALLET-INTEGRATION.md: JS snippet runs against real exports and fake wallet/RPC', async () => {
  const mdPath = resolve(REPO_ROOT, 'docs/WALLET-INTEGRATION.md');
  const snippets = extractJsSnippets(mdPath);
  assert.equal(snippets.length, 1, 'expected 1 JS snippet in docs/WALLET-INTEGRATION.md');
  const { code, bindings } = await resolveSnippetImports(snippets[0], mdPath);

  const actVectors = JSON.parse(readFileSync(resolve(REPO_ROOT, 'vectors/act-tx-vector.json'), 'utf8'));
  const actOk = actVectors.find((v) => v.name === 'act-tx-ok-v041');
  const gateBytes = gateVerify.unhex(actOk.gate);
  const gateB58 = gateVerify.b58encode(gateBytes);
  const nftB58 = 'DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w';
  const nftBytes = gateVerify.b58decode32(nftB58);
  const collectionBytes = gateVerify.unhex(actOk.collection);
  const collectionB58 = gateVerify.b58encode(collectionBytes);
  const zoneBytes = gateVerify.unhex('52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb');
  const slotBytes = gateVerify.unhex(actOk.slot);
  const slotPdaB58 = gateVerify.b58encode(gateVerify.slotPda(gateBytes, slotBytes));
  const notBefore = 1_763_500_200_000n;
  const expiresAt = 1_763_503_800_000n;
  const nowMs = 1_763_500_201_000n;
  const slotBytesByPda = new Map();
  const okReply = (value) => JSON.stringify({ success: true, value, error: null });

  const fakeLogos = {
    callModuleAsync(modName, method, args, cb) {
      assert.equal(modName, 'names');
      if (method === 'request_membership_proof') {
        const body = JSON.parse(args[0]);
        const ctx = gateVerify.contextOffchain(
          zoneBytes,
          gateBytes,
          new TextEncoder().encode('members_door_ui'),
          new TextEncoder().encode(body.purpose),
          gateVerify.unhex(body.nonce),
        );
        const fact = gateVerify.encodeFact({
          binding: gateVerify.binding(nftBytes, collectionBytes, ctx),
          notBefore,
          expiresAt,
        });
        slotBytesByPda.set(slotPdaB58, fact);
        cb(okReply({ request: 'req-w-1', state: 'awaiting-approval' }));
      } else if (method === 'membership_proof_status') {
        cb(okReply({
          request: 'req-w-1',
          kind: 'membership_proof',
          state: 'done',
          collection: collectionB58,
          status: {
            state: 'ready',
            proof: {
              gate: gateB58,
              slot: actOk.slot,
              not_before: Number(notBefore),
              expires_at: Number(expiresAt),
              tx_hash: actOk.tx_hash,
            },
          },
          created: Number(notBefore),
          expires: Number(expiresAt),
        }));
      } else {
        throw new Error(`unexpected method: ${method}`);
      }
    },
  };

  const origFetch = globalThis.fetch;
  let resolveVerdict;
  const verdictDone = new Promise((r) => { resolveVerdict = r; });
  const shown = [];
  try {
    globalThis.fetch = makeFakeFetch({
      gate: gateBytes,
      slotBytesByPda,
      blockTimeMs: nowMs,
    });
    const stopCode = `${code}\nreturn stop;`;
    const stop = await runSnippetCode(stopCode, {
      ...bindings,
      logos: fakeLogos,
      appIsInFront: true,
      NFT_PROGRAM_B58: nftB58,
      COLLECTION_B58: collectionB58,
      MY_MODULE_NAME: 'members_door_ui',
      rpcUrl: 'https://testnet.lez.logos.co',
      pinned: { gate: gateBytes, nftProgram: nftBytes, collection: collectionBytes, zoneId: zoneBytes },
      show: (val) => {
        shown.push(val);
        if (val && typeof val === 'object' && 'name' in val) resolveVerdict(val);
      },
    });
    const verdict = await verdictDone;
    stop();
    assert.equal(verdict.name, 'OK');
    assert.ok(shown.some((s) => s?.status === 'ready'));
  } finally {
    globalThis.fetch = origFetch;
  }
});
