// SPDX-License-Identifier: MIT OR Apache-2.0
// The package itself: the copied and generated files match their sources, the pinned ids are
// the ones in networks/lez-testnet.json and networks.mjs (never the channel, never the
// mislabelled collection), the version is one number everywhere, the Qt-safety lint passes
// (and catches what it should), and no public text has private details in it.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import * as Gate from '../gate.mjs';
import * as WalletSdk from '../wallet-sdk.mjs';
import { NETWORK, COLLECTIONS, WALLETS } from '../network.mjs';
import * as Networks from '../../../miniapp/basecamp/qml/networks.mjs';
import { drift } from '../tools/sync.mjs';
import { lintAll, lintSource, RULES } from '../tools/lint.mjs';

const read = (p) => readFileSync(new URL(p, import.meta.url), 'utf8');
const json = (p) => JSON.parse(read(p));

test('network.mjs, verify.mjs and wallet-sdk.mjs match their sources (tools/sync.mjs --check)', () => {
  assert.deepEqual(drift(), []);
  assert.equal(read('../verify.mjs'), read('../../../miniapp/basecamp/qml/verify.mjs'));
  assert.equal(read('../wallet-sdk.mjs'), read('../../../miniapp/basecamp/qml/NamesWalletSDK.mjs'));
  assert.equal(WalletSdk.SDK_VERSION, '1.1');
});

test('the pinned ids are the testnet\'s: zone id (not the channel), gate, NFT program, Pioneers collection', () => {
  const net = json('../../../networks/lez-testnet.json');
  assert.equal(NETWORK.rpc, net.rpc);
  assert.equal(NETWORK.zoneId, net.zone_id);
  assert.notEqual(NETWORK.zoneId, net.channel_id);
  assert.equal(NETWORK.gate, net.programs.gate);
  assert.equal(NETWORK.gateImageId, net.programs.gate_image_id);
  assert.equal(NETWORK.nftProgram, net.programs.nft);
  assert.equal(NETWORK.collection, Networks.PIONEERS_TESTNET04.collection);
  assert.notEqual(NETWORK.collection, Networks.DEPLOYED_TESTNET04.collection, 'not the "LP-0001 Members" collection');
  assert.equal(COLLECTIONS[NETWORK.collection], 'Logos Pioneers');
  const core = json('../../../miniapp/basecamp/core/metadata.json');
  const ui = json('../../../miniapp/basecamp/metadata.json');
  assert.deepEqual(WALLETS[0], { module: core.name, app: ui.name, display_name: core.display_name, label: ui.display_name });
  assert.equal(WALLETS[1].module, 'names');
});

test('one version: VERSION file, gate.mjs', () => {
  assert.equal(read('../VERSION').trim(), '0.1.0');
  assert.equal(Gate.VERSION, '0.1.0');
  assert.match(read('../MembersGate.qml'), /readonly property string version: Gate\.VERSION/);
});

test('Qt-safety lint: every runtime file is clean', () => {
  const { files, problems } = lintAll();
  assert.deepEqual(problems, []);
  assert.deepEqual(files.sort(), ['MembersGate.qml', 'gate.mjs', 'network.mjs', 'stub.mjs', 'verify.mjs', 'wallet-sdk.mjs', 'words.mjs']);
});

test('Qt-safety lint: each rule catches its pattern, and ignores comments, strings and regexes', () => {
  const bad = {
    'optional-chaining': 'var a = b?.c',
    nullish: 'var a = b ?? c',
    arrow: 'var f = (x) => x',
    spread: 'f(...args)',
    generator: 'function* g() { }',
    async: 'async function f() { }',
    bigint: 'var n = 0n',
    'reserved-after-dot': 'p.catch(f)',
    'java-reserved-name': 'var int = 1',
    'web-only': 'new TextEncoder()',
    're-export': 'export * from "./a.mjs"',
    sort: 'list.sort(function(a, b) { return a < b })',
    'math-random': 'var r = Math.random()',
  };
  assert.deepEqual(Object.keys(bad).sort(), RULES.map((r) => r[0]).sort(), 'one bad snippet per rule');
  for (const [rule, src] of Object.entries(bad)) {
    const found = lintSource('snippet.mjs', src).map((p) => p.rule);
    assert.ok(found.includes(rule), rule + ' not caught in: ' + src);
  }
  const clean = [
    '// a?.b, c ?? d, (x) => x, f(...a), 0n, p.catch, async',
    '/* list.sort() Math.random() */ var s = "a?.b ?? c => ... 0n p.default"',
    "var t = 'it\\'s ... fine'; var u = `also ... fine`",
    'var r = /\\.\\.\\.|=>|\\?\\?/g; var q = a ? .5 : 1; var d = x / y / z',
  ];
  for (const src of clean) assert.deepEqual(lintSource('clean.mjs', src), [], src);
  // The reviewed exceptions are per file and per count.
  assert.deepEqual(lintSource('wallet-sdk.mjs', 'a.sort(f)'), []);
  assert.equal(lintSource('wallet-sdk.mjs', 'a.sort(f)\nb.sort(f)').length, 1);
  assert.equal(lintSource('gate.mjs', 'a.sort(f)').length, 1);
});

test('no public text has local paths, local addresses or keys', () => {
  const dir = fileURLToPath(new URL('..', import.meta.url));
  const files = readdirSync(dir).filter((f) => /\.(mjs|qml|md)$|^VERSION$/.test(f));
  assert.ok(files.includes('README.md'));
  // Generic checks only; the maintainers' own pre-commit scan covers machine names.
  const banned = [/[\\/](?:Users|home)[\\/][a-z]/, /\b(?:10|172|192)\.\d{1,3}\.\d{1,3}\.\d{1,3}\b/, /BEGIN [A-Z ]*PRIVATE[ ]KEY/, /recovery words:/i];
  for (const f of files) {
    const text = readFileSync(dir + '/' + f, 'utf8');
    for (const b of banned) assert.ok(!b.test(text), f + ' contains ' + b);
    const walletFile = ['wallet', 'pass'].join('.');
    assert.ok(!text.includes(walletFile), f + ' names the wallet password file');
  }
});
