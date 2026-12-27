// SPDX-License-Identifier: MIT OR Apache-2.0
// Completion NFTs (0.8.1): the sheet's choice and lines, a Completion copy's picture and game
// lines, the start's NFT, and the stub screens the Qt render uses.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as FinUi from '../basecamp/qml/finisher_ui.mjs';
import * as ColUi from '../basecamp/qml/collections_ui.mjs';
import * as Networks from '../basecamp/qml/networks.mjs';
import * as Stub from '../basecamp/qml/StubModule.mjs';
import { loadMain } from './main-qml-harness.mjs';

const MAIN_QML = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
const FINISHER_RS = readFileSync(new URL('../basecamp/core/rust-lib/core/src/finisher.rs', import.meta.url), 'utf8');
const CONFIG_RS = readFileSync(new URL('../basecamp/core/rust-lib/core/src/config.rs', import.meta.url), 'utf8');

const MINT_V4 = '2FrbT6PkM9En9ZkYV8CYxVwNXRRqibEsKvnv1PmXngP9';
const PICTURE = 'cid://zz3MgqSM5AH2jidPakyHUtFB4uzGpsT6sWvjSibMWkRmWpSSY2a9k';
const NOTE = { game: 'santarun', character: 'Elf', picture: PICTURE, score: '9970', time: '8:32.25',
  time_ms: '512250', lives: '9', lives_lost: '0', replay: 'cid://zz3MgqSM4yjSNfRrxaXMZxMWBzk9negaamJKbSycaiuzB8C91yQBn' };
const COPY = { config: '7AqYKzSyprCQsza39wT2vbMsUthP7MDEvvWWuQyJKT7Y', name: 'Santa Run Completion',
  uri: 'cid://zz3MgqSM55yNC17GLjvRzmeErPk7aSLj8hv5ngWbck32EKQxWGEQt', holding: 'AwtAn33aoRQbNjT4CMHc7djkzpJ6QUq1srjj4CjcJLUv',
  copy_number: 1, records_copies: true, completion: NOTE, verified_on_chain: true };

// The words a Rust const holds (one string literal, possibly over two lines).
function rustWords(src, name) {
  const m = new RegExp(`pub const ${name}: &str =\\s*"((?:[^"\\\\]|\\\\.)*)";`).exec(src);
  assert.ok(m, name);
  return m[1];
}

test('mint v4 is on for the official testnet only, the same id as the core default', () => {
  const cfg = Networks.resolveConfig(Networks.NETWORKS[Networks.DEFAULT_NETWORK], {});
  const m = CONFIG_RS.match(/mint_program_v4:\s*"([1-9A-HJ-NP-Za-km-z]{32,44})"\.to_owned\(\)/);
  assert.ok(m, 'config.rs has a mint v4 default');
  assert.equal(cfg.mintProgramV4, m[1]);
  assert.equal(cfg.mintProgramV4, MINT_V4);
  assert.notEqual(cfg.mintProgramV4, cfg.mintProgramV3);
  for (const id of Object.keys(Networks.NETWORKS)) {
    if (id === Networks.DEFAULT_NETWORK) continue;
    const other = Networks.resolveConfig(Networks.NETWORKS[id], {});
    assert.equal(other.mintProgramV4, '', `${id}: off`);
  }
  // An override that isn't an id leaves it off; a good one is taken.
  assert.equal(Networks.resolveConfig(Networks.NETWORKS[Networks.DEFAULT_NETWORK], { mintProgramV4: 'nope' }).mintProgramV4, '');
  assert.equal(Networks.resolveConfig(Networks.NETWORKS[Networks.DEFAULT_NETWORK], { mintProgramV4: ' ' }).mintProgramV4, MINT_V4);
});

test('the sheet says which NFT it offers, and why a run with Continue gets the Finisher NFT', () => {
  const base = { ok: true, title: 'Santa Run', account: 'BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH', balance: '25000000',
    costs: { storage: '3100000', holding: '2000000', total: '5100000' }, replay_bytes: 4000,
    collection: { description: 'For finishing Santa Run (lns://santarun) on three lives, with no Continue.' } };
  const cmp = FinUi.sheetModel({ ...base, nft: 'completion', completion: true, reason: 'completion' });
  assert.equal(cmp.title, 'Claim your Completion NFT for Santa Run');
  assert.equal(cmp.completion, true);
  assert.equal(cmp.nft, 'Completion NFT');
  assert.equal(cmp.reasonLine, '');
  assert.equal(cmp.noteLine, FinUi.COMPLETION_NOTE_LINE);
  assert.match(cmp.noteLine, /without Continue/);
  assert.match(cmp.noteLine, /character, score and time/);

  const cont = FinUi.sheetModel({ ...base, nft: 'finisher', completion: false, reason: 'continue' });
  assert.equal(cont.title, 'Claim your Finisher NFT for Santa Run');
  assert.equal(cont.completion, false);
  assert.equal(cont.reasonLine, 'This run used Continue, so it earns the Finisher NFT. For the Completion NFT, finish without Continue: when your lives run out, start again from level 1.');
  assert.equal(cont.noteLine, FinUi.SHEET_NOTE_LINE);
  // Only one NFT is ever offered: the title names it, the lines never offer the other.
  for (const s of [cmp, cont]) {
    const other = s.completion ? 'Finisher NFT' : 'Claim your Completion';
    assert.ok(!s.title.includes(other), s.title);
  }

  // A quote from a game with no Completion NFT (or a 0.8.0-style one): as before.
  const plain = FinUi.sheetModel({ ...base, title: 'Gauntlet Run' });
  assert.equal(plain.title, 'Claim your Finisher NFT for Gauntlet Run');
  assert.equal(plain.reasonLine, '');
  assert.equal(plain.noteLine, FinUi.SHEET_NOTE_LINE);
  assert.equal(FinUi.sheetTitle('Gauntlet Run'), 'Claim your Finisher NFT for Gauntlet Run');
  assert.equal(FinUi.sheetTitle('', true), 'Claim your Completion NFT for this game');
  assert.equal(FinUi.sheetTitle('Santa‮Run', true), 'Claim your Completion NFT for SantaRun');
});

test('every reason has its own plain line', () => {
  const seen = new Set();
  for (const r of ['continue', 'upgrade', 'earlier_finisher', 'stored_earlier', 'earlier_clean']) {
    const line = FinUi.reasonLine(r);
    assert.ok(line.length > 0 && line.endsWith('.'), r);
    assert.ok(!seen.has(line), r);
    seen.add(line);
    assert.ok(!/[{}]|undefined|null/.test(line), r);
  }
  for (const r of ['', 'completion', 'odd', undefined, null, 7]) assert.equal(FinUi.reasonLine(r), '', String(r));
  assert.match(FinUi.reasonLine('upgrade'), /You hold this game's Finisher NFT/);
});

test('the start is asked for the NFT the sheet offered, never both', () => {
  const p = Stub.stubFinisherParams('completion-sheet');
  const args = FinUi.startArgs(p, { nft: 'completion' });
  assert.equal(args.nft, 'completion');
  assert.equal(args.replay, p.replay);
  assert.equal(p.nft, undefined, 'LNS Browser\'s params are left as they are');
  assert.equal(FinUi.startArgs(p, { nft: 'finisher' }).nft, 'finisher');
  for (const q of [null, {}, { nft: 'both' }, { nft: 'Completion' }]) assert.equal(FinUi.startArgs(p, q).nft, 'finisher', JSON.stringify(q));
  // An "nft" in LNS Browser's own params is never what decides.
  assert.equal(FinUi.startArgs({ ...p, nft: 'completion' }, { nft: 'finisher' }).nft, 'finisher');
});

test('0.8.2: a game whose Completion copies carry "no" (a random picture) never says the character is on it', () => {
  const SANTA_CMP_DEF = '7zJXMMgQHH4fm6NYF44L7CU4EkPWYbv9E6LwBNdsR32V';
  const cfg = Networks.resolveConfig(Networks.NETWORKS[Networks.DEFAULT_NETWORK], {});
  assert.deepEqual(cfg.randomPictureCompletions, [SANTA_CMP_DEF]);
  assert.deepEqual(Networks.resolveConfig(Networks.NETWORKS.rc3, {}).randomPictureCompletions, []);
  assert.deepEqual(Networks.resolveConfig({ id: 'x', randomPictureCompletions: ['nope', ' ' + SANTA_CMP_DEF + ' ', 7] }, {}).randomPictureCompletions,
    [SANTA_CMP_DEF], 'only ids are kept');
  assert.deepEqual(Networks.resolveConfig(null, {}).randomPictureCompletions, []);
  const base = { ok: true, title: 'Santa Run', account: 'BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH', balance: '25000000',
    costs: { storage: '3100000', holding: '2000000', total: '5100000' }, replay_bytes: 4000, nft: 'completion', completion: true,
    reason: 'completion', collection: { definition: SANTA_CMP_DEF, description: 'For finishing Santa Run on three lives, with no Continue.' } };
  // Its copies carry "no": score and time, never the character.
  const random = FinUi.sheetModel(base, undefined, cfg.randomPictureCompletions);
  assert.equal(random.noteLine, FinUi.COMPLETION_NOTE_RANDOM_LINE);
  assert.equal(random.noteLine, 'The referee replays your run with its own copy of the game. If it finished the game without Continue, the referee prints your Completion NFT at no cost, with your score and time on it.');
  assert.ok(!/character/.test(random.noteLine));
  // A game without "no": its character, score and time, as before.
  const other = FinUi.sheetModel({ ...base, collection: { definition: 'GMXMrzxPGUChufZjTKQoCxQpPxHAGeMtqnhGnwow4sgo' } }, undefined, cfg.randomPictureCompletions);
  assert.equal(other.noteLine, FinUi.COMPLETION_NOTE_LINE);
  assert.match(other.noteLine, /with your character, score and time on it\.$/);
  assert.equal(FinUi.sheetModel(base).noteLine, FinUi.COMPLETION_NOTE_LINE, 'no list: as before');
  assert.equal(FinUi.sheetModel({ ...base, collection: null }, undefined, cfg.randomPictureCompletions).noteLine, FinUi.COMPLETION_NOTE_LINE);
  // The Finisher NFT of the same game says neither.
  assert.equal(FinUi.sheetModel({ ...base, nft: 'finisher', completion: false, reason: 'continue' }, undefined, cfg.randomPictureCompletions).noteLine,
    FinUi.SHEET_NOTE_LINE);
  assert.equal(FinUi.randomPictureQuote({ nft: 'completion', collection: { definition: SANTA_CMP_DEF } }, [SANTA_CMP_DEF]), true);
  assert.equal(FinUi.randomPictureQuote({ nft: 'finisher', collection: { definition: SANTA_CMP_DEF } }, [SANTA_CMP_DEF]), false);
  // The sheet reads the network's list (set at start from networks.mjs).
  const h = loadMain({ stubMode: '', collectionsLoaded: true, proverReady: true, finRandomPictureCompletions: cfg.randomPictureCompletions });
  h.main.respondIntent = () => {};
  h.main.finisherIntentArrived('req-1', Stub.stubFinisherParams('completion-sheet'), 'LNS Browser');
  h.take('finisher', 'quote').reply(base);
  assert.equal(h.main.finSheet.noteLine, FinUi.COMPLETION_NOTE_RANDOM_LINE);
  assert.ok(MAIN_QML.includes('FinUi.sheetModel(finIntent.quote, finLiveBalance, finRandomPictureCompletions)'));
  assert.ok(MAIN_QML.includes('finRandomPictureCompletions = defNet.randomPictureCompletions'));
  // The stub sheet's own collection carries no "no": its render keeps the character words.
  const bridge = Stub.createStubBridge('completion-sheet');
  const quote = JSON.parse(bridge.callModule('logos_pioneers_core', 'finisher', ['quote', JSON.stringify(Stub.stubFinisherParams('completion-sheet'))]));
  assert.equal(FinUi.sheetModel(quote, undefined, cfg.randomPictureCompletions).noteLine, FinUi.COMPLETION_NOTE_LINE);
});

test('approving a Completion sheet starts the Completion claim; a Continue sheet the Finisher one', () => {
  for (const [mode, nft] of [['completion-sheet', 'completion'], ['completion-continue', 'finisher']]) {
    const h = loadMain({ stubMode: '', collectionsLoaded: true, proverReady: true });
    h.main.respondIntent = () => {};
    const bridge = Stub.createStubBridge(mode);
    const params = Stub.stubFinisherParams(mode);
    const quote = JSON.parse(bridge.callModule('logos_pioneers_core', 'finisher', ['quote', JSON.stringify(params)]));
    h.main.finisherIntentArrived('req-1', params, 'LNS Browser');
    h.take('finisher', 'quote').reply(quote);
    assert.equal(h.main.finSheet.title, nft === 'completion' ? 'Claim your Completion NFT for Santa Run' : 'Claim your Finisher NFT for Santa Run');
    h.main.approveFinisher();
    const start = h.take('start');
    assert.equal(start.args[0], 'finisher_claim');
    assert.equal(JSON.parse(start.args[1]).nft, nft, mode);
    assert.equal(h.main.finClaimBusy, true, 'Claim answers at once');
  }
  assert.ok(MAIN_QML.includes('startFinisherJob(FinUi.startArgs(finIntent.params, finIntent.quote)'));
  assert.ok(MAIN_QML.includes('root.finSheet.reasonLine'));
  assert.ok(MAIN_QML.includes('root.finSheet.noteLine'));
});

test('the referee\'s USED_CONTINUE words are the core\'s, and plain', () => {
  assert.equal(FinUi.USED_CONTINUE_LINE, rustWords(FINISHER_RS, 'USED_CONTINUE_WORDS'));
  assert.match(FinUi.USED_CONTINUE_LINE, /Nothing more was paid/);
  assert.match(FinUi.USED_CONTINUE_LINE, /holding is kept/);
  for (const name of ['CONTINUE_WAITS_WORDS', 'COMPLETION_NOT_LISTED_WORDS', 'RUN_EARNED_WORDS', 'CLAIM_CHANGED_WORDS']) {
    const w = rustWords(FINISHER_RS, name);
    assert.ok(w.endsWith('.'), name);
    assert.ok(!/Completion nft|completion NFT/.test(w), `${name}: the NFT is "Completion NFT"`);
  }
});

test('claim rows and list rows name the Completion NFT', () => {
  assert.equal(FinUi.claimRow({ title: 'Santa Run', state: 'landed', number: '1', completion: true }).line, 'You hold Completion NFT #1.');
  assert.equal(FinUi.claimRow({ title: 'Santa Run', state: 'verified', number: '1', completion: true }).line, 'Verified. Completion NFT #1 is on its way.');
  assert.equal(FinUi.claimRow({ title: 'Santa Run', state: 'sent', completion: true, unreachable: true }).line,
    'Verified, but the referee couldn\'t be reached just now to say where your Completion NFT is. Press Check now in a few minutes.');
  assert.equal(FinUi.claimRow({ title: 'Gauntlet Run', state: 'landed', number: '2' }).line, 'You hold Finisher NFT #2.');
  // The card's heading names Finisher claims as before, and both kinds once a Completion claim is listed.
  assert.equal(FinUi.claimsHeading([{ title: 'Gauntlet Run' }]), 'Your Finisher claims');
  assert.equal(FinUi.claimsHeading([]), 'Your Finisher claims');
  assert.equal(FinUi.claimsHeading(null), 'Your Finisher claims');
  assert.equal(FinUi.claimsHeading([{ title: 'Gauntlet Run' }, { title: 'Santa Run', completion: true }]), 'Your game NFT claims');
  assert.equal(FinUi.claimsHeading([{ completion: 'true' }]), 'Your Finisher claims');
  // 0.8.1: the heading names the rows that show (a landed claim is in Your copies instead).
  assert.ok(MAIN_QML.includes('text: FinUi.claimsHeading(root.finClaimsShown)'));
  assert.equal(FinUi.finishToEarnLine('Santa Run', true), 'Finish Santa Run without Continue in LNS Browser to earn one');
  assert.equal(FinUi.finishToEarnLine('Santa Run'), 'Finish Santa Run in LNS Browser to earn one');
  const raw = JSON.parse(Stub.createStubBridge('completion-sheet').callModule('logos_pioneers_core', 'collections_list', [])).collections;
  const list = ColUi.mergeCollectionsList(raw, [], 'BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH').items;
  const cmp = list.find((c) => c.name === 'Santa Run Completion');
  const fin = list.find((c) => c.name === 'Santa Run Finishers');
  assert.equal(cmp.finisher.completion, true);
  assert.equal(fin.finisher.completion, undefined, 'a Finisher row is as in 0.8.0');
  assert.deepEqual(fin.finisher, { gameId: 'dfb2ccd1339fafc10196520a6a6b31a4', name: 'santarun', title: 'Santa Run' });
  assert.equal(ColUi.showsClaim(cmp, true), false, 'only the referee prints Completion copies');
  assert.equal(FinUi.finishToEarnLine(cmp.finisher.title, cmp.finisher.completion), 'Finish Santa Run without Continue in LNS Browser to earn one');
  // 0.9.0: through earnLine, which gives the same line for a game that needs no update.
  assert.ok(MAIN_QML.includes('text: FinUi.earnLine(modelData.finisher)'));
  assert.equal(FinUi.earnLine(cmp.finisher), 'Finish Santa Run without Continue in LNS Browser to earn one');
  assert.equal(FinUi.earnLine(fin.finisher), 'Finish Santa Run in LNS Browser to earn one');
  assert.equal(FinUi.earnLine(null), FinUi.MINTER_ONLY_LINE);
});

test('a Completion copy shows its own picture and its run: character, score, time, lives lost', () => {
  assert.equal(ColUi.heldCopyPicture(COPY), PICTURE);
  assert.equal(ColUi.completionLine(COPY), 'Elf · Score 9,970 · Time 8:32.25 · 0 lives lost');
  assert.equal(ColUi.completionLine({ ...COPY, completion: { ...NOTE, lives_lost: '1' } }), 'Elf · Score 9,970 · Time 8:32.25 · 1 life lost');
  assert.equal(ColUi.completionLine({ ...COPY, completion: { ...NOTE, score: '2147483647', lives_lost: '12000', time: '119:59.99' } }),
    'Elf · Score 2,147,483,647 · Time 119:59.99 · 12,000 lives lost');
  // No note, or one that fails: the collection's picture (as uri#N, as 0.8.0) and no game lines.
  for (const note of [null, undefined, 'Elf', {}, { ...NOTE, character: '' }, { ...NOTE, score: '-1' }, { ...NOTE, score: '1e9' },
    { ...NOTE, time: '8:32' }, { ...NOTE, time: '8:61.00' }, { ...NOTE, lives_lost: 'x' }, { ...NOTE, score: '99999999999' }]) {
    const c = { ...COPY, completion: note };
    assert.equal(ColUi.completionLine(c), '', JSON.stringify(note));
    assert.equal(ColUi.heldCopyPicture(c), COPY.uri + '#1', JSON.stringify(note));
  }
  // A readable note with a picture that isn't a CID: its lines, the collection's picture.
  for (const picture of ['', 'https://x/elf.png', 'cid://0OIl', 'cid://' + 'z'.repeat(130)]) {
    const c = { ...COPY, completion: { ...NOTE, picture } };
    assert.equal(ColUi.heldCopyPicture(c), COPY.uri + '#1', picture);
    assert.equal(ColUi.completionLine(c), 'Elf · Score 9,970 · Time 8:32.25 · 0 lives lost');
  }
  // Text loses control characters (the core already took direction characters out).
  assert.equal(ColUi.completionLine({ ...COPY, completion: { ...NOTE, character: 'El\u0007f' } }), 'El f · Score 9,970 · Time 8:32.25 · 0 lives lost');
  // Copies of v1/v2/v3 collections are as in 0.8.0.
  assert.equal(ColUi.heldCopyPicture({ uri: 'cid://zX', copy_number: 3, records_copies: true }), 'cid://zX#3');
  assert.equal(ColUi.heldCopyPicture({ uri: 'cid://zX', copy_number: 3, records_copies: false }), 'cid://zX');
  assert.equal(ColUi.heldCopyPicture({ uri: 'cid://zX', copy_number: 0, records_copies: true }), 'cid://zX#0');
  assert.equal(ColUi.completionLine({ uri: 'cid://zX', copy_number: 3 }), '');
  assert.ok(MAIN_QML.includes('readonly property string picUri: ColUi.heldCopyPicture(modelData)'));
  // 0.8.1: the grid card has the short run line; the item view the labelled values.
  assert.ok(MAIN_QML.includes('readonly property string gameLine: ColUi.completionShortLine(modelData)'));
  // The run line sits in the copy's text column under its name (0.8.1 review); since 0.8.2 the
  // copy's trait line (only when it gives traits) comes between them.
  assert.ok(/font\.weight: Font\.DemiBold\n\s*wrapMode: Text\.Wrap\n\s*\}\n\n\s*\/\/ Its traits \(0\.8\.2\)[^\n]*\n\s*Text \{\n\s*textFormat: Text\.PlainText\n\s*visible: heldCard\.traitLine !== ""[^}]*\}\n\n\s*\/\/ A Completion copy's run[^\n]*\n[^\n]*\n\s*Text \{\n\s*textFormat: Text\.PlainText\n\s*visible: heldCard\.gameLine !== ""/.test(MAIN_QML));
  assert.ok(MAIN_QML.includes('ensureCidThumb(ColUi.heldCopyPicture(heldCopies[j]))'));
});

test('the three Completion stub screens', () => {
  for (const mode of ['completion-copy', 'completion-sheet', 'completion-continue']) {
    assert.ok(FinUi.isFinisherStubMode(mode), mode);
  }
  // completion-copy: both NFTs held, the Completion copy with its note and its own picture.
  const b = Stub.createStubBridge('completion-copy');
  const st = JSON.parse(b.callModule('logos_pioneers_core', 'collections_state', []));
  const cmp = st.copies.find((c) => c.completion);
  assert.equal(ColUi.completionLine(cmp), 'Elf · Score 9,970 · Time 8:32.25 · 0 lives lost');
  assert.equal(ColUi.heldCopyPicture(cmp), PICTURE);
  const px = JSON.parse(b.callModule('logos_pioneers_core', 'cid_pixels', [PICTURE, '128']));
  assert.equal(px.ok, true);
  assert.equal(px.value.source_width, 384);
  const rgba = Buffer.from(px.value.rgba_b64, 'base64');
  assert.equal(rgba.length, px.value.width * px.value.height * 4);
  assert.equal(rgba[3], 0, 'a transparent ground');
  const fin = st.copies.find((c) => !c.completion);
  assert.equal(ColUi.completionLine(fin), '');
  const list = JSON.parse(b.callModule('logos_pioneers_core', 'collections_list', []));
  assert.deepEqual(list.collections.slice(0, 2).map((c) => [c.name, c.finisher.completion]),
    [['Santa Run Finishers', false], ['Santa Run Completion', true]]);
  const claims = JSON.parse(b.callModule('logos_pioneers_core', 'finisher', ['claims', '{}']));
  assert.equal(FinUi.claimRow(claims.claims[0]).line, 'You hold Completion NFT #1.');

  // completion-sheet / completion-continue: a run without Continue, and one with.
  const clean = JSON.parse(Stub.stubFinisherParams('completion-sheet').replay);
  const cont = JSON.parse(Stub.stubFinisherParams('completion-continue').replay);
  assert.ok(clean.runs.every((r) => (r[0] & (512 | 1024)) === 0));
  assert.ok(cont.runs.some((r) => (r[0] & 512) !== 0));
  assert.equal(FinUi.checkParams(Stub.stubFinisherParams('completion-sheet')), '');
  assert.equal(FinUi.checkParams(Stub.stubFinisherParams('completion-continue')), '');
  const qs = JSON.parse(Stub.createStubBridge('completion-sheet').callModule('logos_pioneers_core', 'finisher',
    ['quote', JSON.stringify(Stub.stubFinisherParams('completion-sheet'))]));
  assert.deepEqual([qs.nft, qs.reason, qs.collection.name], ['completion', 'completion', 'Santa Run Completion']);
  const qc = JSON.parse(Stub.createStubBridge('completion-continue').callModule('logos_pioneers_core', 'finisher',
    ['quote', JSON.stringify(Stub.stubFinisherParams('completion-continue'))]));
  assert.deepEqual([qc.nft, qc.reason, qc.collection.name], ['finisher', 'continue', 'Santa Run Finishers']);
  assert.equal(FinUi.sheetModel(qc).reasonLine, FinUi.REASON_CONTINUE_LINE);
});
