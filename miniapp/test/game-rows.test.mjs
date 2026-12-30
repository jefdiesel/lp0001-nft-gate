// SPDX-License-Identifier: MIT OR Apache-2.0
// Game NFTs with labelled rows (0.9.0), first for Parallel Shelf darts: a copy's rows on its
// card and in the item view (then "Printed in block N"), the referee's list version 2, a game
// that needs a newer Logos Pioneers, and a game's earlier collection. The rows of the first
// darts copy are a real testnet copy's; the rest of the stub data is made up.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as ColUi from '../basecamp/qml/collections_ui.mjs';
import * as FinUi from '../basecamp/qml/finisher_ui.mjs';
import * as Ui from '../basecamp/qml/pioneers_ui.mjs';
import * as Stub from '../basecamp/qml/StubModule.mjs';
import { loadMain } from './main-qml-harness.mjs';

const MAIN_QML = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
const FINISHER_RS = readFileSync(new URL('../basecamp/core/rust-lib/core/src/finisher.rs', import.meta.url), 'utf8');
const META = JSON.parse(readFileSync(new URL('../basecamp/metadata.json', import.meta.url), 'utf8'));
const CORE = Ui.CORE_MODULE;
const DARTS_GAME = '5f0c2a9e7d3b4e61a8c4f2d19b6e0a37';
const DARTS_V4_DEF = 'E1zTKGY4YAiyuKW5Ss33aXFRsGWm9sQdW6ZS5svfG3Wd';
const DARTS_V4_CFG = '6Xfx2wrjHuifg4vRS2komV6xos58voJrJZ6bqPDdeY3n';
const DARTS_V3_CFG = '7MTJ6y94KtdcJF9JNz8m3KVs9e5Xt9Uvq8VNHHJmgheD';
// The live copy's note rows (Darts test v4 #1, printed in block 31575).
const LIVE_ROWS = [['Game', '501'], ['Score', '501 to 156'], ['Darts', '9']];

function screen(mode) {
  const bridge = Stub.createStubBridge(mode);
  const list = JSON.parse(bridge.callModule(CORE, 'collections_list', []));
  const state = JSON.parse(bridge.callModule(CORE, 'collections_state', []));
  return { bridge, list, state };
}

function answerAll(h, bridge, method) {
  while (h.waiting(method) > 0) {
    const c = h.take(method);
    c.reply(bridge.callModule(CORE, method, c.args));
  }
}

test('rows: a held copy with rows on its card and in the item view', () => {
  const copy = { name: 'Parallel Shelf Darts', copy_number: 1, block: 31575, holding: 'iru9UFgRbr1GQkcouM2n2yowpj4rjssWu3FSjPoQSB9',
    definition: DARTS_V4_DEF, completion: null, rows: LIVE_ROWS };
  assert.equal(ColUi.completionShortLine(copy), 'Game 501 · Score 501 to 156 · Darts 9');
  assert.equal(ColUi.completionLine(copy), 'Game 501 · Score 501 to 156 · Darts 9');
  assert.equal(ColUi.completionTraitLine(copy), '');
  const v = ColUi.copyView(copy);
  assert.equal(v.title, 'Parallel Shelf Darts · #1');
  assert.deepEqual(v.values, [
    { label: 'Game', value: '501' },
    { label: 'Score', value: '501 to 156' },
    { label: 'Darts', value: '9' }
  ]);
  assert.equal(v.hasRows, true);
  assert.equal(v.blockLine, 'Printed in block 31,575');
  assert.equal(v.replay, '');
  // The item view shows the block line right after the rows.
  const rowsAt = MAIN_QML.indexOf('model: copyViewCol.view ? copyViewCol.view.values : []');
  const blockAt = MAIN_QML.indexOf('visible: copyViewCol.view !== null && copyViewCol.view.hasRows && copyViewCol.view.blockLine !== ""');
  const kindAt = MAIN_QML.indexOf('readonly property string kindLine: FinUi.copyKindLine(');
  assert.ok(rowsAt > 0 && blockAt > rowsAt && kindAt > blockAt);
  // A Completion copy keeps its run values; a copy with neither shows none.
  assert.equal(ColUi.copyView({ name: 'x', rows: [] }).hasRows, false);
  assert.deepEqual(ColUi.copyView({ name: 'x' }).values, []);
});

test('rows: the same limits as the core, each bad row left out on its own', () => {
  const rows = ColUi.noteRows;
  const eight = Array.from({ length: 8 }, (_, i) => ['L' + (i + 1), String(i + 1)]);
  assert.equal(rows(eight).length, 6);
  assert.deepEqual(rows(eight)[5], { label: 'L6', value: '6' });
  assert.deepEqual(rows([['é'.repeat(24), '😀'.repeat(48)]]), [{ label: 'é'.repeat(24), value: '😀'.repeat(48) }]);
  assert.deepEqual(rows([['L'.repeat(25), '1']]), [], 'never cut');
  assert.deepEqual(rows([['Score', '9'.repeat(49)]]), []);
  assert.deepEqual(rows([['', '1']]), []);
  assert.deepEqual(rows([['   ', '1']]), []);
  assert.deepEqual(rows([['Sc‮ore', '501⁦ to 156'], ['Da\u0007rts', '\n9\t']]),
    [{ label: 'Score', value: '501 to 156' }, { label: 'Darts', value: '9' }]);
  assert.deepEqual(rows([['‮⁦‏', '1']]), []);
  assert.deepEqual(rows([['L'.repeat(24) + '‮'.repeat(10), '1']]), [{ label: 'L'.repeat(24), value: '1' }]);
  const mixed = [['Game', '501'], ['Darts', 9], ['a', 'b', 'c'], ['only'], { label: 'x', value: 'y' }, null, [null, '1'], ['Score', '501 to 156']];
  assert.deepEqual(rows(mixed), [{ label: 'Game', value: '501' }, { label: 'Score', value: '501 to 156' }]);
  const late = Array.from({ length: 6 }, () => ['', '']).concat([['Game', '301']]);
  assert.deepEqual(rows(late), [{ label: 'Game', value: '301' }]);
  // A Repeater's modelData hands nested lists over as Qt-converted lists: read the same.
  const qtList = (a) => { const o = { length: a.length }; a.forEach((v, i) => { o[i] = v; }); return o; };
  assert.deepEqual(rows(qtList([qtList(['Game', '501']), qtList(['Darts', '9'])])),
    [{ label: 'Game', value: '501' }, { label: 'Darts', value: '9' }]);
  assert.equal(ColUi.completionShortLine({ rows: qtList([qtList(['Game', '501'])]) }), 'Game 501');
  assert.deepEqual(rows('Game 501'), []);
  assert.deepEqual(rows({ length: 1, 0: 'Game 501' }), []);
  assert.deepEqual(rows(null), []);
  assert.equal(ColUi.rowsLine([]), '');
  // The core's limits are the app's.
  for (const [name, n] of [['NOTE_MAX_ROWS', 6], ['NOTE_MAX_ROW_LABEL_CHARS', 24], ['NOTE_MAX_ROW_VALUE_CHARS', 48]]) {
    assert.equal(ColUi[name], n);
    const core = readFileSync(new URL('../basecamp/core/rust-lib/core/src/collections.rs', import.meta.url), 'utf8');
    assert.ok(core.includes(`pub const ${name}: usize = ${n};`), name);
  }
});

test('rows: the referee\'s list version 2 as cards, with the collection\'s picture', () => {
  const { bridge, list } = screen('collection-view-rows');
  const res = JSON.parse(bridge.callModule(CORE, 'finisher', ['copies', JSON.stringify({ game_id: DARTS_GAME })]));
  const got = ColUi.printedCopiesFrom(res, DARTS_GAME, DARTS_V4_DEF);
  assert.equal(got.state, 'ok');
  assert.equal(got.copies.length, 3);
  assert.deepEqual(got.copies.map((c) => c.block), [31575, 31590, 0]);
  assert.deepEqual(ColUi.copySortsFor(got.copies), ['number']);
  assert.equal(ColUi.shownSort('score', got.copies), 'number');
  assert.equal(ColUi.shownSort('time', []), 'time');
  const item = list.collections.find((c) => c.config === DARTS_V4_CFG);
  const cards = ColUi.printedCopyCards(got.copies, 'number', [], 12, item.uri);
  assert.deepEqual(cards.map((c) => c.numberLine), ['#1', '#2', '#3']);
  assert.equal(cards[0].runLine, 'Game 501 · Score 501 to 156 · Darts 9');
  assert.equal(cards[1].runLine, 'Game 301 · Score 301 to 188 · Darts 7');
  assert.equal(cards[0].picture, item.uri);
  // Bad entries: no row that reads, a bad holding, a repeated number; a bad block alone is dropped.
  const c = res.copies[0];
  const bad = [{ ...c, rows: [['', '']] }, { ...c, rows: 'x', number: '2' }, { ...c, holding: 'short', number: '3' }, { ...c }];
  const checked = ColUi.printedCopiesFrom({ ...res, copies: [c].concat(bad) }, DARTS_GAME, DARTS_V4_DEF);
  assert.equal(checked.copies.length, 1);
  assert.equal(checked.dropped, 4);
  for (const block of ['0', '-1', '1.5', 'x', '1000000000001', null]) {
    const one = ColUi.printedCopiesFrom({ ...res, copies: [{ ...c, block }] }, DARTS_GAME, DARTS_V4_DEF);
    assert.equal(one.copies[0].block, 0, String(block));
  }
  // A Completion list keeps its sorts, its pictures and its run lines.
  const cmp = screen('collection-view-completion');
  const santa = JSON.parse(cmp.bridge.callModule(CORE, 'finisher', ['copies', JSON.stringify({ game_id: 'dfb2ccd1339fafc10196520a6a6b31a4' })]));
  const sc = ColUi.printedCopiesFrom(santa, 'dfb2ccd1339fafc10196520a6a6b31a4', santa.collection);
  assert.deepEqual(ColUi.copySortsFor(sc.copies), ['score', 'time', 'number']);
  const scards = ColUi.printedCopyCards(sc.copies, 'score', [], 12, 'cid://ignored');
  assert.match(scards[0].runLine, /^Score /);
  assert.notEqual(scards[0].picture, 'cid://ignored');
});

test('rows: a Finisher collection with rows opens with the referee\'s list', () => {
  assert.equal(ColUi.collectionViewKind({ finisher: { noted: true } }, false), 'completion');
  assert.equal(ColUi.collectionViewKind({ finisher: { completion: true } }, false), 'completion');
  assert.equal(ColUi.collectionViewKind({ finisher: {} }, false), 'other');
  assert.ok(MAIN_QML.includes('if (item.finisher && (item.finisher.completion === true || item.finisher.noted === true)) loadColViewCopies()'));
  const s = screen('collection-view-rows');
  const h = loadMain({ stubMode: '', collectionsLoaded: true, roomEntered: true });
  h.main.refreshCollections(null);
  h.take('collections_list').reply(s.list);
  h.take('collections_state').reply(s.state);
  answerAll(h, s.bridge, 'cid_pixels');
  const item = h.main.mergedCollections.find((c) => c.config === DARTS_V4_CFG);
  assert.equal(item.finisher.noted, true);
  h.main.openCollectionView(DARTS_V4_CFG);
  const ask = h.take('finisher', 'copies');
  ask.reply(s.bridge.callModule(CORE, 'finisher', ask.args));
  assert.equal(h.main.colViewKind, 'completion');
  assert.deepEqual(h.main.colViewCards.map((c) => c.runLine), [
    'Game 501 · Score 501 to 156 · Darts 9', 'Game 301 · Score 301 to 188 · Darts 7', 'Game 501 · Score 501 to 41 · Darts 12']);
  // Your copy is marked as yours.
  assert.equal(h.main.colViewCards[0].yours, true);
});

test('rows: a game that needs a newer app, and a game\'s earlier collection', () => {
  assert.equal(FinUi.earnLine({ title: 'Parallel Shelf Darts', updateNeeded: true }), "Update Logos Pioneers to claim this game's NFT.");
  assert.equal(FinUi.UPDATE_TO_CLAIM_LINE, "Update Logos Pioneers to claim this game's NFT.");
  assert.ok(FINISHER_RS.includes(`pub const UPDATE_TO_CLAIM_WORDS: &str = "${FinUi.UPDATE_TO_CLAIM_LINE}";`));
  assert.equal(FinUi.earnLine({ title: 'Parallel Shelf Darts', earlier: true }), FinUi.EARLIER_COLLECTION_LINE);
  assert.equal(FinUi.earnLine({ title: 'Parallel Shelf Darts' }), 'Finish Parallel Shelf Darts in LNS Browser to earn one');
  assert.equal(FinUi.reasonLine('moved'), FinUi.REASON_MOVED_LINE);
  assert.equal(FinUi.reasonLine('new_holding'), FinUi.REASON_NEW_HOLDING_LINE);
  assert.ok(FINISHER_RS.includes(`pub const NEW_HOLDING_WORDS: &str = "${FinUi.REASON_NEW_HOLDING_LINE}";`));
  // A new run's record is stored and paid for: its line doesn't say the record is kept.
  assert.equal(FinUi.reasonLine('new_holding_new_run'), FinUi.REASON_NEW_HOLDING_NEW_RUN_LINE);
  assert.ok(!/stored run record/.test(FinUi.REASON_NEW_HOLDING_NEW_RUN_LINE));
  assert.ok(FINISHER_RS.replace(/=\s+"/g, '= "').includes(`pub const NEW_HOLDING_NEW_RUN_WORDS: &str = "${FinUi.REASON_NEW_HOLDING_NEW_RUN_LINE}";`));
  assert.ok(FINISHER_RS.includes('pub const REASON_NEW_HOLDING_NEW_RUN: &str = "new_holding_new_run";'));
  // The core reads the flags; the app keeps them on each listed collection.
  const { list, state } = screen('copies-grid-rows');
  const merged = ColUi.mergeCollectionsList(list.collections, state.copies, '').items;
  const now = merged.find((c) => c.config === DARTS_V4_CFG);
  const old = merged.find((c) => c.config === DARTS_V3_CFG);
  assert.equal(now.finisher.noted, true);
  assert.equal(now.finisher.earlier, undefined);
  assert.equal(old.finisher.earlier, true);
  assert.equal(FinUi.earnLine(old.finisher), FinUi.EARLIER_COLLECTION_LINE);
  const raw = { ...list.collections[0], finisher: { ...list.collections[0].finisher, update_needed: true } };
  assert.equal(ColUi.mergeCollectionsList([raw], [], '').items[0].finisher.updateNeeded, true);
  assert.ok(MAIN_QML.includes('text: FinUi.earnLine(modelData.finisher)'));
  assert.ok(MAIN_QML.includes('&& (modelData.heldCopy === null || (!!modelData.finisher && modelData.finisher.earlier === true))'));
  assert.ok(MAIN_QML.includes('text: FinUi.earnLine(colViewHeadCol.item ? colViewHeadCol.item.finisher : null)'));
  // The version the core compares min_pioneers with is never newer than the app's own (an app
  // release that keeps its core leaves it behind).
  const num = (v) => v.split('.').reduce((n, x) => n * 1000 + Number(x), 0);
  const core = /pub const PIONEERS_APP_VERSION: &str = "([0-9.]+)";/.exec(FINISHER_RS);
  assert.ok(core && num(core[1]) <= num(META.version));
});

test('rows: the stub screens', () => {
  for (const mode of ['copies-grid-rows', 'copy-view-rows', 'collection-view-rows']) {
    assert.ok(ColUi.isViewStubMode(mode), mode);
    const { state } = screen(mode);
    const darts = state.copies.find((c) => c.config === DARTS_V4_CFG);
    assert.deepEqual(darts.rows, LIVE_ROWS, mode);
    assert.equal(ColUi.completionShortLine(darts), 'Game 501 · Score 501 to 156 · Darts 9');
  }
  assert.equal(Stub.stubViewHolding('copy-view-rows'), 'iru9UFgRbr1GQkcouM2n2yowpj4rjssWu3FSjPoQSB9');
  assert.equal(Stub.stubViewConfig('collection-view-rows'), DARTS_V4_CFG);
});
