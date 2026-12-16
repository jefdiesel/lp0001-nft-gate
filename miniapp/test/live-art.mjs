// SPDX-License-Identifier: MIT OR Apache-2.0
// Live read-only check script (not part of the default *.test.mjs suite).
// Loads ChunkTech collection art directly from https://testnet.lez.logos.co
// using a Node XMLHttpRequest stand-in backed by fetch().
import { loadChunkFile, loadCollectionArt, ENCODING_ZSTD } from '../basecamp/qml/chunk.mjs';
import { NETWORKS, resolveConfig } from '../basecamp/qml/networks.mjs';

function makeNodeXhr() {
  const xhr = {
    readyState: 0,
    status: 0,
    responseText: '',
    timeout: 15000,
    onreadystatechange: null,
    onerror: null,
    ontimeout: null,
    _method: 'POST',
    _url: '',
    _headers: {},
    open(method, url) {
      xhr._method = method;
      xhr._url = url;
      xhr.readyState = 1;
    },
    setRequestHeader(k, v) {
      xhr._headers[k] = v;
    },
    send(body) {
      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), xhr.timeout || 15000);
      fetch(xhr._url, {
        method: xhr._method,
        headers: xhr._headers,
        body,
        signal: controller.signal,
      }).then(async (res) => {
        clearTimeout(timer);
        xhr.status = res.status;
        xhr.responseText = await res.text();
        xhr.readyState = 4;
        if (xhr.onreadystatechange) xhr.onreadystatechange();
      }).catch((err) => {
        clearTimeout(timer);
        if (err && err.name === 'AbortError') {
          if (xhr.ontimeout) xhr.ontimeout();
        } else if (xhr.onerror) {
          xhr.onerror();
        }
      });
    },
  };
  return xhr;
}

function runCollectionArt(args) {
  return new Promise((resolve) => loadCollectionArt(args, resolve));
}

function runChunkFile(rpcUrl, cid, opts) {
  return new Promise((resolve) => loadChunkFile(rpcUrl, cid, resolve, opts));
}

function printResult(res) {
  console.log('  cid:', res.cid);
  console.log('  program:', res.program);
  console.log('  format: v' + res.version + ' ' + (res.encoding === ENCODING_ZSTD ? 'zstd' : 'raw')
    + ' (stored ' + res.storedSize + ' bytes, ' + res.pieces + ' piece(s))');
  console.log('  mime:', res.mime);
  console.log('  size:', res.size);
  console.log('  sha256:', res.sha256);
  console.log('  dataUrl prefix:', res.dataUrl.slice(0, 48) + '… (len ' + res.dataUrl.length + ')');
}

const cfg = resolveConfig(NETWORKS.testnet04, {});
const customCid = process.argv[2];

if (customCid) {
  console.log('Live ChunkTech CID check (' + cfg.rpc + '):');
  const res = await runChunkFile(cfg.rpc, customCid, {
    programs: cfg.chunkPrograms,
    createXhr: makeNodeXhr,
  });
  if (!res.ok) {
    console.error('FAILED:', res.error);
    process.exit(1);
  }
  printResult(res);
  process.exit(0);
}

let failures = 0;

console.log('1) Live chain-first collection art check (' + cfg.rpc + '):');
const colRes = await runCollectionArt({
  rpcUrl: cfg.rpc,
  nftProgram: cfg.nftProgram,
  collection: cfg.collection,
  fallbackCid: cfg.artCid,
  programs: cfg.chunkPrograms,
  createXhr: makeNodeXhr,
});
console.log('  source:', colRes.source, '(' + colRes.sourceLabel + ')');
if (colRes.collectionName) console.log('  collection:', colRes.collectionName);
if (!colRes.ok) {
  console.error('  FAILED:', colRes.error);
  failures += 1;
} else {
  printResult(colRes);
  if (colRes.sha256 !== '2e0db54149523ab75e4cd3f55d0a5fc8420e6934c5e6a250c856ef77c6b5b836' || colRes.size !== 37088) {
    console.error('  UNEXPECTED pinned art digest/size');
    failures += 1;
  }
}

const RAW_TEST_CID = 'zz3MgqSM56BvtHTCyJwkKAeL32VED4iufsWVzFTX9gQTDv3VHf1mF';
console.log('\n2) Live raw v1 test CID check (' + RAW_TEST_CID + '):');
const rawRes = await runChunkFile(cfg.rpc, RAW_TEST_CID, {
  programs: cfg.chunkPrograms,
  createXhr: makeNodeXhr,
});
if (!rawRes.ok) {
  console.error('  FAILED:', rawRes.error);
  failures += 1;
} else {
  printResult(rawRes);
  if (rawRes.sha256 !== '5ea1165f45870184553115f5a59d2e7946b98dbed7f7613065d4db721f16c0c5' || rawRes.size !== 36440) {
    console.error('  UNEXPECTED raw test digest/size');
    failures += 1;
  }
}

if (failures > 0) {
  console.error('\nLive check finished with ' + failures + ' failure(s).');
  process.exit(1);
}
console.log('\nALL LIVE CHECKS PASSED.');
