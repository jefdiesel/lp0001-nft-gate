#!/usr/bin/env node
// SPDX-License-Identifier: MIT OR Apache-2.0
// Decodes the committed Logos Pioneers ChunkTech v2-zstd fixtures once into a verified PNG.
// Reuses `miniapp/basecamp/qml/chunk.mjs` so Merkle + SHA-256 + RFC 8878 zstd verification
// matches the Basecamp app identically.

import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as Chunk from '../../miniapp/basecamp/qml/chunk.mjs';

const EXPECTED_SHA256 = '2e0db54149523ab75e4cd3f55d0a5fc8420e6934c5e6a250c856ef77c6b5b836';
const EXPECTED_CID = 'cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw';
const CHUNK_PROGRAMS = [
  'Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb',
  'G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE',
];

const __dirname = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(__dirname, '../..');
const outPath = resolve(process.argv[2] || resolve(repoRoot, 'out/pioneers/.pioneers-art.png'));

function sha256Hex(buf) {
  return createHash('sha256').update(buf).digest('hex');
}

// Fast path: already decoded and verified.
if (existsSync(outPath)) {
  const existing = readFileSync(outPath);
  if (sha256Hex(existing) === EXPECTED_SHA256) {
    process.exit(0);
  }
}

const fixturesDir = resolve(repoRoot, 'miniapp/test/fixtures');
const manifestFx = JSON.parse(readFileSync(resolve(fixturesDir, 'v2-zstd-manifest.json'), 'utf8'));
const piece0Fx = JSON.parse(readFileSync(resolve(fixturesDir, 'v2-zstd-piece-0.json'), 'utf8'));

const txTable = {
  [manifestFx.hash]: manifestFx.result,
  [piece0Fx.hash]: piece0Fx.result,
};

function rpcCall(method, params, cb) {
  if (method !== 'getTransaction') {
    cb('unexpected method: ' + method, null);
    return;
  }
  const hash = Array.isArray(params) ? params[0] : '';
  const hit = txTable[hash];
  if (!hit) {
    cb('fixture tx not found: ' + hash, null);
    return;
  }
  cb(null, hit);
}

Chunk.loadChunkFile(
  '',
  EXPECTED_CID,
  function (res) {
    if (!res || !res.ok || !res.bytes) {
      console.error('decode-art: failed to decode fixture art:', res && res.error ? res.error : 'unknown error');
      process.exit(1);
    }
    const buf = Buffer.from(res.bytes);
    const digest = sha256Hex(buf);
    if (digest !== EXPECTED_SHA256) {
      console.error(`decode-art: SHA-256 mismatch: got ${digest}, expected ${EXPECTED_SHA256}`);
      process.exit(1);
    }
    mkdirSync(dirname(outPath), { recursive: true });
    const tmpPath = `${outPath}.tmp.${process.pid}`;
    writeFileSync(tmpPath, buf);
    renameSync(tmpPath, outPath);
    console.log(`decode-art: wrote ${outPath} (${buf.length} bytes, sha256=${digest})`);
  },
  { programs: CHUNK_PROGRAMS, rpcCall }
);
