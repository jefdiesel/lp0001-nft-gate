// SPDX-License-Identifier: MIT OR Apache-2.0
// Unit tests for miniapp/basecamp/qml/chunk.mjs and zstd.mjs (ChunkTech CID, Borsh PublicTransaction,
// Manifest v1/v2, Merkle verification, RFC 8878 Zstandard decompression, NFT Definition chain-first loading).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';

import * as Chunk from '../basecamp/qml/chunk.mjs';
import * as Zstd from '../basecamp/qml/zstd.mjs';
import * as Verify from '../basecamp/qml/verify.mjs';
import * as Networks from '../basecamp/qml/networks.mjs';

const ZSTD_ART_CID = 'zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw';
const ZSTD_ART_URI = 'cid://' + ZSTD_ART_CID;
const ZSTD_ART_SHA256 = '2e0db54149523ab75e4cd3f55d0a5fc8420e6934c5e6a250c856ef77c6b5b836';
const ZSTD_ART_SIZE = 37088;

const RAW_TEST_CID = 'zz3MgqSM56BvtHTCyJwkKAeL32VED4iufsWVzFTX9gQTDv3VHf1mF';
const RAW_TEST_SHA256 = '5ea1165f45870184553115f5a59d2e7946b98dbed7f7613065d4db721f16c0c5';
const RAW_TEST_SIZE = 36440;

const CHUNK_PROG_V2 = 'Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb';
const CHUNK_PROG_V1 = 'G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE';
const OTHER_PROG = '2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je';
const SAMPLE_SENDER = '9XuNhcevJC8jh14aaHavtwVJPfGCKdWdpu62m5DEqE6b';

function loadFixture(name) {
  return JSON.parse(readFileSync(new URL(`./fixtures/${name}`, import.meta.url), 'utf8'));
}

const fxZstdManifest = loadFixture('v2-zstd-manifest.json');
const fxZstdPiece = loadFixture('v2-zstd-piece-0.json');
const fxRawManifest = loadFixture('raw-test-manifest.json');
const fxRawPiece = loadFixture('raw-test-piece-0.json');
const fxZstdVectors = loadFixture('zstd-vectors.json');

function sha256Hex(bytes) {
  return createHash('sha256').update(Buffer.from(bytes)).digest('hex');
}

function u32le(n) {
  const v = n >>> 0;
  return [v & 255, (v >>> 8) & 255, (v >>> 16) & 255, (v >>> 24) & 255];
}

function u64le(lo, hi = 0) {
  return [...u32le(lo), ...u32le(hi)];
}

function borshStr(s) {
  const b = Verify.utf8(s);
  return [...u32le(b.length), ...b];
}

/** Build a valid Borsh LeeTransaction::Public carrying `message` to `programB58`. */
function makePublicTx(programB58, messageBytes, senderB58 = SAMPLE_SENDER) {
  const acct = Verify.b58decode32(senderB58);
  const prog = Verify.b58decode32(programB58);
  const body = [
    ...u32le(1), ...acct, ...prog, 1,       // actors: 1 Signer
    ...u32le(1), ...acct,                   // authorized_accounts: 1
    ...u32le(0),                            // promotions: 0
    ...u32le(0),                            // private_signers: 0
    ...acct, ...prog,                       // root.to: Actor
    ...u32le(messageBytes.length), ...messageBytes,
    ...u32le(0), 0, ...u32le(0), ...u32le(0), // trailing nonces/fee/evidence/witness placeholders
  ];
  const txBytes = [0, ...body];
  const txHash = sha256Hex(body);
  const b64 = Chunk.b64encode(txBytes);
  return { hash: txHash, bytes: txBytes, rpcResult: [b64, 20000] };
}

function encodePieceInstruction(rootBytes, index, total, dataBytes) {
  return [0, ...rootBytes, ...u32le(index), ...u32le(total), ...u32le(dataBytes.length), ...dataBytes];
}

function encodeManifestInstruction({
  version = 1,
  rootBytes,
  totalSizeLo,
  totalSizeHi = 0,
  pieceSize,
  total,
  fileShaBytes,
  filename = 'art.png',
  mime = 'image/png',
  pieceTxsBytes,
  encoding = 0,
  originalSizeLo,
  originalSizeHi = 0,
}) {
  const out = [
    1,
    version & 255,
    ...rootBytes,
    ...u64le(totalSizeLo, totalSizeHi),
    ...u32le(pieceSize),
    ...u32le(total),
    ...fileShaBytes,
    ...borshStr(filename),
    ...borshStr(mime),
    ...u32le(pieceTxsBytes.length),
  ];
  for (const h of pieceTxsBytes) out.push(...h);
  if (version === 2) {
    out.push(encoding & 255);
    out.push(...u64le(originalSizeLo !== undefined ? originalSizeLo : totalSizeLo, originalSizeHi));
  }
  return out;
}

function encodeNftDefinition(name, supplyLo, standardTag, uri, creators) {
  return [
    0,
    ...borshStr(name),
    ...u64le(supplyLo, 0), ...u64le(0, 0),
    standardTag & 255,
    ...borshStr(uri),
    ...borshStr(creators),
  ];
}

function makeFakeXhr(handler) {
  const calls = [];
  function createXhr() {
    const xhr = {
      readyState: 0,
      status: 0,
      responseText: '',
      onreadystatechange: null,
      onerror: null,
      ontimeout: null,
      open(method, url) { xhr._url = url; },
      setRequestHeader() {},
      send(body) {
        const req = JSON.parse(body);
        calls.push(req);
        queueMicrotask(() => {
          const reply = handler(req, xhr._url);
          if (reply && reply.networkError) {
            if (xhr.onerror) xhr.onerror();
            return;
          }
          xhr.readyState = 4;
          xhr.status = reply && reply.status ? reply.status : 200;
          xhr.responseText = JSON.stringify({ jsonrpc: '2.0', id: req.id, ...(reply || { result: null }) });
          if (xhr.onreadystatechange) xhr.onreadystatechange();
        });
      },
    };
    return xhr;
  }
  return { createXhr, calls };
}

function loadChunkAsync(rpcUrl, cid, opts) {
  return new Promise((resolve) => {
    Chunk.loadChunkFile(rpcUrl, cid, resolve, opts);
  });
}

function loadCollectionArtAsync(args) {
  return new Promise((resolve) => {
    Chunk.loadCollectionArt(args, resolve);
  });
}

// ── 1. CID encode / decode & error handling ─────────────────────────────────────

test('decodeCid and encodeCid round-trip with and without cid:// prefix, and refuse bad CIDs', () => {
  assert.equal(Chunk.decodeCid(ZSTD_ART_CID), fxZstdManifest.hash);
  assert.equal(Chunk.decodeCid(ZSTD_ART_URI), fxZstdManifest.hash);
  assert.equal(Chunk.decodeCid('  CID://' + ZSTD_ART_CID + '  '), fxZstdManifest.hash);
  assert.equal(Chunk.encodeCid(fxZstdManifest.hash), ZSTD_ART_CID);
  assert.equal(Chunk.encodeCid('0x' + fxZstdManifest.hash.toUpperCase()), ZSTD_ART_CID);

  assert.equal(Chunk.decodeCid(RAW_TEST_CID), fxRawManifest.hash);
  assert.equal(Chunk.encodeCid(fxRawManifest.hash), RAW_TEST_CID);
  assert.equal(Chunk.tryDecodeCid(ZSTD_ART_URI), fxZstdManifest.hash);
  assert.equal(Chunk.tryDecodeCid('https://example.com/art.png'), null);

  // Leading-zero digest round-trip
  const zeroHash = '00'.repeat(32);
  assert.equal(Chunk.decodeCid(Chunk.encodeCid(zeroHash)), zeroHash);

  const badCids = [
    '',
    '   ',
    'cid://',
    'bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi', // base32, not 'z'
    'z', // empty body
    'z0OIl', // invalid base58 chars
    'z' + Verify.b58encode([0x02, 0x81, 0x98, 0xc0, 0x01, 0x12, 0x20, ...new Array(32).fill(1)]), // CIDv2
    'z' + Verify.b58encode([0x01, 0x55, 0x12, 0x20, ...new Array(32).fill(1)]), // wrong multicodec (raw)
    'z' + Verify.b58encode([0x01, 0x81, 0x98, 0xc0, 0x01, 0x13, 0x20, ...new Array(32).fill(1)]), // wrong multihash
    'z' + Verify.b58encode([0x01, 0x81, 0x98, 0xc0, 0x01, 0x12, 0x20, ...new Array(31).fill(1)]), // 31 bytes
    'z' + Verify.b58encode([0x01, 0x81, 0x98, 0xc0, 0x01, 0x12, 0x20, ...new Array(33).fill(1)]), // 33 bytes
    'z' + Verify.b58encode([0x81, 0x00, 0x81, 0x98, 0xc0, 0x01, 0x12, 0x20, ...new Array(32).fill(1)]), // non-minimal uvarint
    null,
    42,
  ];
  for (const bad of badCids) {
    assert.throws(() => Chunk.decodeCid(bad), `expected decodeCid to refuse ${JSON.stringify(bad)}`);
  }
});

// ── 2. Recorded live RPC fixtures: v2 zstd (pinned art) & v1 raw ────────────────

test('Recorded live v2 zstd art fixture loads, verifies, decompresses, and matches sha256', async () => {
  const byHash = {
    [fxZstdManifest.hash]: fxZstdManifest.result,
    [fxZstdPiece.hash]: fxZstdPiece.result,
  };
  const fake = makeFakeXhr((req) => {
    if (req.method === 'getTransaction') return { result: byHash[req.params[0]] || null };
    return { result: null };
  });

  const res = await loadChunkAsync('https://testnet.lez.logos.co', ZSTD_ART_URI, { createXhr: fake.createXhr });
  assert.equal(res.ok, true, res.error || '');
  assert.equal(res.cid, ZSTD_ART_CID);
  assert.equal(res.program, CHUNK_PROG_V2);
  assert.equal(res.version, 2);
  assert.equal(res.encoding, Chunk.ENCODING_ZSTD);
  assert.equal(res.mime, 'image/png');
  assert.equal(res.storedSize, 33573);
  assert.equal(res.size, ZSTD_ART_SIZE);
  assert.equal(res.pieces, 1);
  assert.equal(res.sha256, ZSTD_ART_SHA256);
  assert.equal(sha256Hex(res.bytes), ZSTD_ART_SHA256);
  assert.ok(res.dataUrl.startsWith('data:image/png;base64,'));
  const decoded = Verify.b64decode(res.dataUrl.slice('data:image/png;base64,'.length));
  assert.equal(decoded.length, ZSTD_ART_SIZE);
  assert.deepEqual(decoded.slice(0, 8), [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  assert.equal(sha256Hex(decoded), ZSTD_ART_SHA256);
  assert.equal(fake.calls.length, 2);
});

test('Recorded live v1 raw art fixture loads, verifies, and matches sha256', async () => {
  const byHash = {
    [fxRawManifest.hash]: fxRawManifest.result,
    [fxRawPiece.hash]: fxRawPiece.result,
  };
  const fake = makeFakeXhr((req) => {
    if (req.method === 'getTransaction') return { result: byHash[req.params[0]] || null };
    return { result: null };
  });

  const res = await loadChunkAsync('https://testnet.lez.logos.co', RAW_TEST_CID, { createXhr: fake.createXhr });
  assert.equal(res.ok, true, res.error || '');
  assert.equal(res.version, 1);
  assert.equal(res.encoding, Chunk.ENCODING_NONE);
  assert.equal(res.mime, 'image/png');
  assert.equal(res.size, RAW_TEST_SIZE);
  assert.equal(res.sha256, RAW_TEST_SHA256);
  assert.equal(sha256Hex(res.bytes), RAW_TEST_SHA256);
  assert.ok(res.dataUrl.startsWith('data:image/png;base64,'));
});

// ── 3. Zstandard decoder tests (real piece, 19 libzstd fixtures, limits, corrupt)

test('zstdDecompress: live 3e65d85f piece + 19 libzstd vectors (levels 1/3/19, empty..1 MiB text..PNG)', () => {
  // (1) the owner's real stored bytes from 3e65d85f piece fixture
  const pieceTxBytes = Verify.b64decode(fxZstdPiece.result[0]);
  const pieceParsed = Chunk.parsePublicTx(pieceTxBytes);
  const pieceInst = Chunk.parseInstruction(pieceParsed.message);
  const decompressedPng = Zstd.zstdDecompress(pieceInst.data, ZSTD_ART_SIZE);
  assert.equal(decompressedPng.length, ZSTD_ART_SIZE);
  assert.equal(sha256Hex(decompressedPng), ZSTD_ART_SHA256);

  // (2) Spread of libzstd-compressed fixtures (levels 1, 3, 19; empty, tiny, 1 MiB text, random, repetitive, PNG, multi-frame)
  assert.ok(fxZstdVectors.cases.length >= 19);
  for (const tc of fxZstdVectors.cases) {
    const comp = Verify.b64decode(tc.compressedBase64);
    const out = Zstd.zstdDecompress(comp, Zstd.MAX_OUTPUT_SIZE);
    assert.equal(out.length, tc.originalSize, `${tc.name}: length mismatch`);
    assert.equal(sha256Hex(out), tc.originalSha256, `${tc.name}: sha256 mismatch`);
  }
});

test('zstdDecompress: refuses window > 8 MiB, output > 4 MiB, dictionaries, truncated & corrupt streams without hanging', () => {
  // Window > 8 MiB: Window_Descriptor exponent = 14 => 2^(10+14) = 16 MiB
  const bigWindow = [0x28, 0xb5, 0x2f, 0xfd, 0x00, 14 << 3, 0x01, 0x00, 0x00];
  assert.throws(() => Zstd.zstdDecompress(bigWindow, Zstd.MAX_OUTPUT_SIZE), /window size exceeds 8 MiB/i);

  // Output > 4 MiB via declared FCS (5 MiB)
  const bigFcs = [0x28, 0xb5, 0x2f, 0xfd, 0xa0, 0x00, 0x00, 0x50, 0x00, 0x01, 0x00, 0x00];
  assert.throws(() => Zstd.zstdDecompress(bigFcs, Zstd.MAX_OUTPUT_SIZE), /exceeds size limit/i);

  // Output > 4 MiB via undeclared stream of RLE blocks (33 * 128 KiB = 4.125 MiB)
  const rleBomb = [0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x00]; // non-single-segment, 1 KiB window, no FCS
  for (let i = 0; i < 33; i++) {
    const last = i === 32 ? 1 : 0;
    const bh = (131072 << 3) | (1 << 1) | last; // RLE_Block, 128 KiB
    rleBomb.push(bh & 255, (bh >>> 8) & 255, (bh >>> 16) & 255, 0x41);
  }
  assert.throws(() => Zstd.zstdDecompress(rleBomb, Zstd.MAX_OUTPUT_SIZE), /exceeds size limit/i);

  // Dictionary ID refused
  const withDict = [0x28, 0xb5, 0x2f, 0xfd, 0x21, 0x01, 0x00, 0x01, 0x00, 0x00];
  assert.throws(() => Zstd.zstdDecompress(withDict, Zstd.MAX_OUTPUT_SIZE), /dictionaries are not supported/i);

  // Bad magic, reserved block type, empty input
  assert.throws(() => Zstd.zstdDecompress([], 1024));
  assert.throws(() => Zstd.zstdDecompress([0x00, 0x01, 0x02, 0x03], 1024));
  assert.throws(() => Zstd.zstdDecompress([0x28, 0xb5, 0x2f, 0xfd, 0x20, 0x01, 0x07, 0x00, 0x00], 1024), /reserved block type/i);

  // Every prefix truncation of a real compressed stream fails cleanly (no hang)
  const realHtml = Verify.b64decode(fxZstdVectors.cases.find((c) => c.name === 'png-36KiB-l19').compressedBase64);
  for (const cut of [1, 3, 4, 5, 7, 10, 20, 64, 500, realHtml.length - 1]) {
    assert.throws(() => Zstd.zstdDecompress(realHtml.slice(0, cut), Zstd.MAX_OUTPUT_SIZE));
  }
  // Corrupt header/bitstream bytes
  for (const idx of [4, 7, 8, 12, realHtml.length - 1]) {
    const mutated = realHtml.slice();
    mutated[idx] = (mutated[idx] ^ 0xff) & 255;
    if (idx === realHtml.length - 1 && mutated[idx] === 0) {
      assert.throws(() => Zstd.zstdDecompress(mutated, Zstd.MAX_OUTPUT_SIZE));
    } else {
      // Either throws during decode OR produces mismatched output (which ChunkTech catches via sha256)
      try {
        const res = Zstd.zstdDecompress(mutated, Zstd.MAX_OUTPUT_SIZE);
        assert.notEqual(sha256Hex(res), fxZstdVectors.cases.find((c) => c.name === 'png-36KiB-l19').originalSha256);
      } catch (e) {
        assert.ok(String(e.message).includes('zstd:'));
      }
    }
  }
});

// ── 4. Security & validation failure cases on loadChunkFile ─────────────────────

test('loadChunkFile refuses lying RPC (wrong tx for manifest hash or piece hash)', async () => {
  // Wrong tx for manifest hash: returns raw-test-manifest when asked for v2-zstd-manifest
  const fakeBadManifest = makeFakeXhr(() => ({ result: fxRawManifest.result }));
  const r1 = await loadChunkAsync('https://testnet.lez.logos.co', ZSTD_ART_CID, { createXhr: fakeBadManifest.createXhr });
  assert.equal(r1.ok, false);
  assert.match(r1.error, /different transaction/i);

  // Wrong tx for piece hash: returns raw-test-piece when asked for v2-zstd-piece
  const fakeBadPiece = makeFakeXhr((req) => {
    if (req.params[0] === fxZstdManifest.hash) return { result: fxZstdManifest.result };
    return { result: fxRawPiece.result };
  });
  const r2 = await loadChunkAsync('https://testnet.lez.logos.co', ZSTD_ART_CID, { createXhr: fakeBadPiece.createXhr });
  assert.equal(r2.ok, false);
  assert.match(r2.error, /different transaction/i);
});

test('loadChunkFile refuses manifest to non-ChunkTech program and piece to another program', async () => {
  const payload = [0x89, 0x50, 0x4e, 0x47, 1, 2, 3, 4];
  const root = Chunk.leafHash(0, payload);
  const fileSha = Verify.sha256([payload]);
  const pieceInst = encodePieceInstruction(root, 0, 1, payload);

  // Case A: Manifest sent to OTHER_PROG (not in ChunkTech allowlist)
  const pTxGood = makePublicTx(CHUNK_PROG_V2, pieceInst);
  const mInst = encodeManifestInstruction({
    version: 2, rootBytes: root, totalSizeLo: payload.length, pieceSize: 65536, total: 1,
    fileShaBytes: fileSha, mime: 'image/png', pieceTxsBytes: [Verify.unhex(pTxGood.hash)], encoding: 0,
  });
  const mTxWrongProg = makePublicTx(OTHER_PROG, mInst);
  const fakeA = makeFakeXhr((req) => ({
    result: req.params[0] === mTxWrongProg.hash ? mTxWrongProg.rpcResult : pTxGood.rpcResult,
  }));
  const resA = await loadChunkAsync('https://testnet.lez.logos.co', Chunk.encodeCid(mTxWrongProg.hash), { createXhr: fakeA.createXhr });
  assert.equal(resA.ok, false);
  assert.match(resA.error, /unrecognized program/i);
  assert.equal(fakeA.calls.length, 1, 'must refuse before fetching pieces');

  // Case B: Manifest to CHUNK_PROG_V2, piece to CHUNK_PROG_V1 (different program!)
  const pTxOther = makePublicTx(CHUNK_PROG_V1, pieceInst);
  const mInstB = encodeManifestInstruction({
    version: 2, rootBytes: root, totalSizeLo: payload.length, pieceSize: 65536, total: 1,
    fileShaBytes: fileSha, mime: 'image/png', pieceTxsBytes: [Verify.unhex(pTxOther.hash)], encoding: 0,
  });
  const mTxV2 = makePublicTx(CHUNK_PROG_V2, mInstB);
  const fakeB = makeFakeXhr((req) => ({
    result: req.params[0] === mTxV2.hash ? mTxV2.rpcResult : pTxOther.rpcResult,
  }));
  const resB = await loadChunkAsync('https://testnet.lez.logos.co', Chunk.encodeCid(mTxV2.hash), { createXhr: fakeB.createXhr });
  assert.equal(resB.ok, false);
  assert.match(resB.error, /not the manifest's program/i);
});

test('loadChunkFile refuses tampered piece byte, piece index mismatch, and piece total mismatch', async () => {
  const payload = [0x89, 0x50, 0x4e, 0x47, 10, 20, 30, 40];
  const root = Chunk.leafHash(0, payload);
  const fileSha = Verify.sha256([payload]);

  // 1. Tampered piece byte (tx hash matches manifest.pieceTxs, but payload byte flipped -> Merkle mismatch)
  const tampered = payload.slice();
  tampered[7] ^= 1;
  const pTampered = makePublicTx(CHUNK_PROG_V2, encodePieceInstruction(root, 0, 1, tampered));
  const mTampered = makePublicTx(CHUNK_PROG_V2, encodeManifestInstruction({
    version: 2, rootBytes: root, totalSizeLo: payload.length, pieceSize: 65536, total: 1,
    fileShaBytes: fileSha, mime: 'image/png', pieceTxsBytes: [Verify.unhex(pTampered.hash)], encoding: 0,
  }));
  const rTampered = await loadChunkAsync('https://testnet.lez.logos.co', Chunk.encodeCid(mTampered.hash), {
    createXhr: makeFakeXhr((req) => ({
      result: req.params[0] === mTampered.hash ? mTampered.rpcResult : pTampered.rpcResult,
    })).createXhr,
  });
  assert.equal(rTampered.ok, false);
  assert.match(rTampered.error, /Merkle root mismatch/i);

  // 2. Piece index mismatch (two-piece manifest, slot 0 piece claims index 1)
  const p0Data = [1, 2, 3, 4];
  const p1Data = [5, 6, 7];
  const l0 = Chunk.leafHash(0, p0Data);
  const l1 = Chunk.leafHash(1, p1Data);
  const root2 = Chunk.merkleRootFromLeaves([l0, l1]);
  const sha2 = Verify.sha256([p0Data, p1Data]);
  const pWrongIdx = makePublicTx(CHUNK_PROG_V2, encodePieceInstruction(root2, 1, 2, p0Data));
  const p1Good = makePublicTx(CHUNK_PROG_V2, encodePieceInstruction(root2, 1, 2, p1Data));
  const mWrongIdx = makePublicTx(CHUNK_PROG_V2, encodeManifestInstruction({
    version: 1, rootBytes: root2, totalSizeLo: 7, pieceSize: 4, total: 2,
    fileShaBytes: sha2, mime: 'image/png', pieceTxsBytes: [Verify.unhex(pWrongIdx.hash), Verify.unhex(p1Good.hash)],
  }));
  const rIdx = await loadChunkAsync('https://testnet.lez.logos.co', Chunk.encodeCid(mWrongIdx.hash), {
    createXhr: makeFakeXhr((req) => {
      if (req.params[0] === mWrongIdx.hash) return { result: mWrongIdx.rpcResult };
      if (req.params[0] === pWrongIdx.hash) return { result: pWrongIdx.rpcResult };
      return { result: p1Good.rpcResult };
    }).createXhr,
  });
  assert.equal(rIdx.ok, false);
  assert.match(rIdx.error, /out of order/i);

  // 3. Piece total mismatch (piece claims total 2 while manifest has total 1)
  const pWrongTotal = makePublicTx(CHUNK_PROG_V2, encodePieceInstruction(root, 0, 2, payload));
  const mWrongTotal = makePublicTx(CHUNK_PROG_V2, encodeManifestInstruction({
    version: 1, rootBytes: root, totalSizeLo: payload.length, pieceSize: 65536, total: 1,
    fileShaBytes: fileSha, mime: 'image/png', pieceTxsBytes: [Verify.unhex(pWrongTotal.hash)],
  }));
  const rTotal = await loadChunkAsync('https://testnet.lez.logos.co', Chunk.encodeCid(mWrongTotal.hash), {
    createXhr: makeFakeXhr((req) => ({
      result: req.params[0] === mWrongTotal.hash ? mWrongTotal.rpcResult : pWrongTotal.rpcResult,
    })).createXhr,
  });
  assert.equal(rTotal.ok, false);
  assert.match(rTotal.error, /claims total 2, manifest has 1/i);
});

test('loadChunkFile refuses oversize (> 4 MiB), > 64 pieces, disallowed MIME, and non-zero u64 high half', async () => {
  const dummy32 = new Array(32).fill(0x11);

  // 1. Over 4 MiB (originalSize = 4 MiB + 1 in v2 zstd manifest) -> refused before fetching pieces
  const mBigOrig = makePublicTx(CHUNK_PROG_V2, encodeManifestInstruction({
    version: 2, rootBytes: dummy32, totalSizeLo: 1000, pieceSize: 458752, total: 1,
    fileShaBytes: dummy32, mime: 'image/png', pieceTxsBytes: [dummy32],
    encoding: Chunk.ENCODING_ZSTD, originalSizeLo: Chunk.APP_MAX_BYTES + 1,
  }));
  const fakeBig = makeFakeXhr(() => ({ result: mBigOrig.rpcResult }));
  const rBig = await loadChunkAsync('https://testnet.lez.logos.co', Chunk.encodeCid(mBigOrig.hash), { createXhr: fakeBig.createXhr });
  assert.equal(rBig.ok, false);
  assert.match(rBig.error, /4 MiB/i);
  assert.equal(fakeBig.calls.length, 1);

  // 2. Over 64 pieces (65 pieces of 4 bytes) -> refused before fetching pieces
  const pieceTxs65 = [];
  for (let i = 0; i < 65; i++) pieceTxs65.push(dummy32);
  const mTooMany = makePublicTx(CHUNK_PROG_V2, encodeManifestInstruction({
    version: 1, rootBytes: dummy32, totalSizeLo: 65 * 4, pieceSize: 4, total: 65,
    fileShaBytes: dummy32, mime: 'image/png', pieceTxsBytes: pieceTxs65,
  }));
  const fake65 = makeFakeXhr(() => ({ result: mTooMany.rpcResult }));
  const r65 = await loadChunkAsync('https://testnet.lez.logos.co', Chunk.encodeCid(mTooMany.hash), { createXhr: fake65.createXhr });
  assert.equal(r65.ok, false);
  assert.match(r65.error, /65 pieces.*limit of 64/i);
  assert.equal(fake65.calls.length, 1);

  // 3. Disallowed MIME type (text/html, image/svg+xml) -> refused before fetching pieces
  for (const badMime of ['text/html', 'image/svg+xml', 'application/octet-stream']) {
    const mBadMime = makePublicTx(CHUNK_PROG_V2, encodeManifestInstruction({
      version: 1, rootBytes: dummy32, totalSizeLo: 10, pieceSize: 65536, total: 1,
      fileShaBytes: dummy32, mime: badMime, pieceTxsBytes: [dummy32],
    }));
    const fakeMime = makeFakeXhr(() => ({ result: mBadMime.rpcResult }));
    const rMime = await loadChunkAsync('https://testnet.lez.logos.co', Chunk.encodeCid(mBadMime.hash), { createXhr: fakeMime.createXhr });
    assert.equal(rMime.ok, false);
    assert.match(rMime.error, /Unsupported art media type/i);
    assert.equal(fakeMime.calls.length, 1);
  }

  // 4. u64 with non-zero high 32-bit half refused by parseInstruction
  const mHighU64 = encodeManifestInstruction({
    version: 1, rootBytes: dummy32, totalSizeLo: 10, totalSizeHi: 1, pieceSize: 65536, total: 1,
    fileShaBytes: dummy32, mime: 'image/png', pieceTxsBytes: [dummy32],
  });
  assert.throws(() => Chunk.parseInstruction(mHighU64), /exceeds 32-bit size limit/i);

  // 5. Non-public transaction refused
  assert.throws(() => Chunk.parsePublicTx([1, 0, 0, 0]), /not a public transaction/i);
  assert.throws(() => Chunk.publicTxHash([1, 0, 0, 0]), /not a public transaction/i);
});

// ── 5. Multi-piece v2 raw & Rust vectors.json cross-check ───────────────────────

test('v2 manifest layout (multi-piece odd Merkle tree) works end-to-end and matches lez_chunk_core vectors', async () => {
  // Multi-piece v2 raw image (3 pieces, odd Merkle tree: H(H(L0, L1), L2))
  const file = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0xaa, 0xbb, 0xcc];
  const p0 = file.slice(0, 4);
  const p1 = file.slice(4, 8);
  const p2 = file.slice(8, 11);
  const leaves = [Chunk.leafHash(0, p0), Chunk.leafHash(1, p1), Chunk.leafHash(2, p2)];
  const root = Chunk.merkleRootFromLeaves(leaves);
  const fileSha = Verify.sha256([file]);

  const tx0 = makePublicTx(CHUNK_PROG_V2, encodePieceInstruction(root, 0, 3, p0));
  const tx1 = makePublicTx(CHUNK_PROG_V2, encodePieceInstruction(root, 1, 3, p1));
  const tx2 = makePublicTx(CHUNK_PROG_V2, encodePieceInstruction(root, 2, 3, p2));
  const mTx = makePublicTx(CHUNK_PROG_V2, encodeManifestInstruction({
    version: 2,
    rootBytes: root,
    totalSizeLo: file.length,
    pieceSize: 4,
    total: 3,
    fileShaBytes: fileSha,
    filename: 'multi.webp',
    mime: 'image/webp',
    pieceTxsBytes: [Verify.unhex(tx0.hash), Verify.unhex(tx1.hash), Verify.unhex(tx2.hash)],
    encoding: Chunk.ENCODING_NONE,
    originalSizeLo: file.length,
  }));

  const map = {
    [mTx.hash]: mTx.rpcResult,
    [tx0.hash]: tx0.rpcResult,
    [tx1.hash]: tx1.rpcResult,
    [tx2.hash]: tx2.rpcResult,
  };
  const fake = makeFakeXhr((req) => ({ result: map[req.params[0]] || null }));
  const res = await loadChunkAsync('https://testnet.lez.logos.co', Chunk.encodeCid(mTx.hash), { createXhr: fake.createXhr });
  assert.equal(res.ok, true, res.error || '');
  assert.equal(res.version, 2);
  assert.equal(res.encoding, 0);
  assert.equal(res.pieces, 3);
  assert.equal(res.mime, 'image/webp');
  assert.deepEqual(res.bytes, file);
  assert.equal(res.sha256, sha256Hex(file));
  assert.equal(fake.calls.length, 4);

  // Exact v2-zstd-html manifest hex from lez_chunk_core/vectors.json
  const v2ZstdManifestHex = '01024233d87ab8171fa025034afed4b262164cfb1ff48e2610dd1323dc4a8abf0ee5680000000000000040000000020000003c21f4e14cf001d9033b65e41ddf8dca8028e2da0ffc28ba60825456d09e92fc0a000000696e6465782e68746d6c09000000746578742f68746d6c0200000061938b07fa704ef1aa811ac23e0b081e626fbc2cd4fbe873a5b6aeb01fdb9681f233004dc5512d16afca4807aa4e37062b7419d3b4dbcce7a47a0cfd4d18612e01b009000000000000';
  const parsedV2 = Chunk.parseInstruction(Verify.unhex(v2ZstdManifestHex));
  assert.equal(parsedV2.kind, 'manifest');
  assert.equal(parsedV2.version, 2);
  assert.equal(parsedV2.encoding, 1);
  assert.equal(parsedV2.totalSize, 104);
  assert.equal(parsedV2.originalSize, 2480);
  assert.equal(parsedV2.pieceSize, 64);
  assert.equal(parsedV2.total, 2);
  assert.equal(parsedV2.filename, 'index.html');
  assert.equal(parsedV2.mime, 'text/html');

  const storedHtml = Verify.unhex('28b52ffd60b008f5020044043c703e6c657a2d6368756e6b2076657273696f6e20322073746f72657320746869732070617261677261706820302077697468207a7374642e3c2f703e0a3132333435360800fbd7ae1f00720212139044403a01890924e106668002');
  const v2Pieces = [
    { kind: 'piece', root: parsedV2.root, index: 0, total: 2, data: storedHtml.slice(0, 64) },
    { kind: 'piece', root: parsedV2.root, index: 1, total: 2, data: storedHtml.slice(64) },
  ];
  const recovered = Chunk.verifyAndReassemble(parsedV2, v2Pieces);
  assert.equal(recovered.length, 2480);
  assert.equal(sha256Hex(recovered), parsedV2.fileSha256Hex);
});

// ── 6. NFT Definition decoding & chain-first loadCollectionArt ──────────────────

test('decodeNftDefinition and loadCollectionArt: chain URI preferred, pinned artCid fallback, networks.mjs pinned CID', async () => {
  // Check networks.mjs carries pinned artCid and chunkPrograms through resolveConfig
  assert.equal(Networks.DEPLOYED_TESTNET04.artCid, ZSTD_ART_URI);
  const resolved = Networks.resolveConfig(Networks.NETWORKS.testnet04, {});
  assert.equal(resolved.artCid, ZSTD_ART_URI);
  assert.deepEqual(resolved.chunkPrograms, [CHUNK_PROG_V2, CHUNK_PROG_V1]);

  // Decode exact live testnet collection state bytes (LP-0001 Members, supply 10000, Simple, empty uri)
  const liveColState = Verify.unhex('000f0000004c502d30303031204d656d6265727310270000000000000000000000000000000000000000000000');
  const liveDef = Chunk.decodeNftDefinition(liveColState);
  assert.equal(liveDef.name, 'LP-0001 Members');
  assert.equal(liveDef.metadata.standard, 'Simple');
  assert.equal(liveDef.metadata.uri, '');
  assert.equal(liveDef.metadata.creators, '');
  assert.equal(Chunk.decodeNftDefinition([]), null);
  assert.throws(() => Chunk.decodeNftDefinition([1, ...new Array(48).fill(0)]), /not an NFT collection definition/i);
  assert.throws(() => Chunk.decodeNftDefinition([...liveColState, 0]), /trailing bytes/i);

  const txMap = {
    [fxZstdManifest.hash]: fxZstdManifest.result,
    [fxZstdPiece.hash]: fxZstdPiece.result,
    [fxRawManifest.hash]: fxRawManifest.result,
    [fxRawPiece.hash]: fxRawPiece.result,
  };
  const nftProg = Networks.NETWORKS.testnet04.nftProgram;

  // Case 1: Empty collection URI on chain -> falls back to pinned artCid (v2 zstd)
  const fakeFallback = makeFakeXhr((req) => {
    if (req.method === 'getAccountView') return { result: { data: { actor_states: { [nftProg]: liveColState } } } };
    if (req.method === 'getTransaction') return { result: txMap[req.params[0]] || null };
    return { result: null };
  });
  const resPinned = await loadCollectionArtAsync({
    rpcUrl: resolved.rpc,
    nftProgram: resolved.nftProgram,
    collection: resolved.collection,
    fallbackCid: resolved.artCid,
    programs: resolved.chunkPrograms,
    createXhr: fakeFallback.createXhr,
  });
  assert.equal(resPinned.ok, true, resPinned.error || '');
  assert.equal(resPinned.source, 'pinned');
  assert.match(resPinned.sourceLabel, /Pinned art CID/i);
  assert.equal(resPinned.collectionName, 'LP-0001 Members');
  assert.equal(resPinned.cid, ZSTD_ART_CID);
  assert.equal(resPinned.sha256, ZSTD_ART_SHA256);

  // Case 2: Collection URI on chain IS a ChunkTech CID (with cid:// prefix) -> loads chain URI instead of pinned
  const chainDefWithPrefix = encodeNftDefinition('Chain Art', 100, 1, 'cid://' + RAW_TEST_CID, 'creator');
  const fakeChain = makeFakeXhr((req) => {
    if (req.method === 'getAccountView') return { result: { data: { actor_states: { [nftProg]: chainDefWithPrefix } } } };
    if (req.method === 'getTransaction') return { result: txMap[req.params[0]] || null };
    return { result: null };
  });
  const resChain = await loadCollectionArtAsync({
    rpcUrl: resolved.rpc,
    nftProgram: resolved.nftProgram,
    collection: resolved.collection,
    fallbackCid: resolved.artCid,
    programs: resolved.chunkPrograms,
    createXhr: fakeChain.createXhr,
  });
  assert.equal(resChain.ok, true, resChain.error || '');
  assert.equal(resChain.source, 'chain');
  assert.match(resChain.sourceLabel, /Collection definition URI on chain/i);
  assert.equal(resChain.collectionName, 'Chain Art');
  assert.equal(resChain.collectionUri, 'cid://' + RAW_TEST_CID);
  assert.equal(resChain.cid, RAW_TEST_CID);
  assert.equal(resChain.sha256, RAW_TEST_SHA256);

  // Case 3: Collection URI on chain is an https URL (not ChunkTech CID) -> never fetches https, falls back to pinned
  const chainDefHttps = encodeNftDefinition('Web Art', 5, 0, 'https://example.com/nope.png', '');
  const fakeHttps = makeFakeXhr((req) => {
    if (req.method === 'getAccountView') return { result: { data: { actor_states: { [nftProg]: chainDefHttps } } } };
    if (req.method === 'getTransaction') return { result: txMap[req.params[0]] || null };
    return { result: null };
  });
  const resHttps = await loadCollectionArtAsync({
    rpcUrl: resolved.rpc,
    nftProgram: resolved.nftProgram,
    collection: resolved.collection,
    fallbackCid: resolved.artCid,
    programs: resolved.chunkPrograms,
    createXhr: fakeHttps.createXhr,
  });
  assert.equal(resHttps.ok, true, resHttps.error || '');
  assert.equal(resHttps.source, 'pinned');
  assert.match(resHttps.sourceLabel, /not a ChunkTech CID/i);
  assert.equal(resHttps.cid, ZSTD_ART_CID);
});
