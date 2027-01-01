// SPDX-License-Identifier: MIT OR Apache-2.0
// The item and collection views (0.8.1): Your copies as a grid, one copy big, one collection with
// its printed copies (the referee's list for a Completion collection), and the claims card
// without the claims that landed. All stub data here is made up.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as ColUi from '../basecamp/qml/collections_ui.mjs';
import * as FinUi from '../basecamp/qml/finisher_ui.mjs';
import * as Ui from '../basecamp/qml/pioneers_ui.mjs';
import * as Stub from '../basecamp/qml/StubModule.mjs';
import { loadMain } from './main-qml-harness.mjs';

const MAIN_QML = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
const GAME = 'dfb2ccd1339fafc10196520a6a6b31a4';
const CORE = Ui.CORE_MODULE;
const CID_RE = /^cid:\/\/[1-9A-HJ-NP-Za-km-z]{20,120}$/;

function stubAnswer(bridge, method, args) {
  return bridge.callModule(CORE, method, args);
}

function screen(mode) {
  const bridge = Stub.createStubBridge(mode);
  const list = JSON.parse(stubAnswer(bridge, 'collections_list', []));
  const state = JSON.parse(stubAnswer(bridge, 'collections_state', []));
  return { bridge, list, state };
}

// Answers every waiting call of `method` the way the stub core would.
function answerAll(h, bridge, method) {
  let n = 0;
  while (h.waiting(method) > 0) {
    const c = h.take(method);
    c.reply(stubAnswer(bridge, method, c.args));
    n += 1;
  }
  return n;
}

// A main with the view screen's collections and copies loaded, and their small pictures in.
function viewMain(mode = 'collection-view-completion') {
  const s = screen(mode);
  const h = loadMain({ stubMode: '', collectionsLoaded: true, roomEntered: true });
  h.main.refreshCollections(null);
  h.take('collections_list').reply(s.list);
  h.take('collections_state').reply(s.state);
  answerAll(h, s.bridge, 'cid_pixels');
  const cfg = (name) => h.main.mergedCollections.find((c) => c.name === name).config;
  return { ...s, h, m: h.main, cfg };
}

const numbers = (cards) => cards.map((c) => c.number);
// The finisher op `copies` calls waiting (the app asks `claims` on its own too).
const copiesAsks = (h) => h.calls.filter((c) => c.method === 'finisher' && c.args[0] === 'copies').length;
const takeCopies = (h) => h.take('finisher', 'copies');

test('views: a held copy as the item view shows it', () => {
  const { state } = screen('copy-view');
  const cmp = state.copies.find((c) => c.completion);
  const v = ColUi.copyView(cmp);
  assert.equal(v.title, 'Santa Run Completion · #4');
  assert.equal(v.notePicture, true);
  assert.ok(CID_RE.test(v.picture));
  assert.deepEqual(v.values, [
    { label: 'Character', value: 'Elf' },
    { label: 'Score', value: '9,840' },
    { label: 'Time', value: '8:41.62' },
    { label: 'Lives lost', value: '1' }
  ]);
  assert.ok(CID_RE.test(v.replay));
  assert.equal(v.blockLine, 'Printed in block 48,213');
  assert.equal(ColUi.completionShortLine(cmp), 'Score 9,840 · 8:41.62');
  // A Finisher copy: no run values, no run record, and no block line for block 0.
  const fin = ColUi.copyView(state.copies.find((c) => c.name === 'Santa Run Finishers'));
  assert.deepEqual(fin.values, []);
  assert.equal(fin.notePicture, false);
  assert.equal(fin.replay, '');
  assert.equal(fin.blockLine, '');
  assert.equal(ColUi.completionShortLine({ name: 'x' }), '');
  assert.equal(ColUi.copyView(null), null);
  // A note picture is drawn at its own 384 px, or half when that doesn't fit; never in between.
  assert.equal(ColUi.notePictureSide(652), 384);
  assert.equal(ColUi.notePictureSide(384), 384);
  assert.equal(ColUi.notePictureSide(383), 192);
  assert.equal(ColUi.notePictureSide(292), 192);
  // What it is for, from its collection's game.
  assert.match(FinUi.copyKindLine({ title: 'Santa Run', completion: true }), /^A Completion NFT, printed by the referee for finishing Santa Run without Continue\./);
  assert.equal(FinUi.copyKindLine({ title: 'Santa Run' }), 'A Finisher NFT, printed by the referee for finishing Santa Run in LNS Browser.');
  assert.equal(FinUi.copyKindLine(null), '');
  assert.equal(ColUi.holdsLine([]), 'You hold no copy of this collection yet.');
  assert.equal(ColUi.holdsLine([{ copy_number: 4 }]), 'You hold copy #4');
  assert.equal(ColUi.holdsLine([{ copy_number: 1 }, { copy_number: 4 }, { copy_number: 9 }]), 'You hold copies #1, #4 and #9');
  assert.equal(ColUi.holdsLine([{ copy_number: 0 }]), 'You hold a copy');
});

test('views: the referee\'s list is checked again, and bad entries are left out and counted', () => {
  const { bridge, list } = screen('collection-view-completion');
  const def = list.collections.find((c) => c.name === 'Santa Run Completion').definition;
  const res = JSON.parse(stubAnswer(bridge, 'finisher', ['copies', JSON.stringify({ game_id: GAME })]));
  const good = ColUi.printedCopiesFrom(res, GAME, def);
  assert.equal(good.state, 'ok');
  assert.equal(good.copies.length, 5);
  assert.equal(good.dropped, 0);
  assert.equal(good.printed, 5);
  // Another game's or another collection's list is not shown.
  assert.equal(ColUi.printedCopiesFrom({ ...res, game_id: '0'.repeat(32) }, GAME, def).state, 'failed');
  assert.equal(ColUi.printedCopiesFrom(res, GAME, 'D5S7r7ujRS4CEGHnaQCoxnAwSUVqdnjdvrUzGju8oy9m').reason, ColUi.COPIES_OTHER_LIST_LINE);
  // No list for this game yet, a refusal, and no answer.
  assert.equal(ColUi.printedCopiesFrom({ ok: true, none: true, copies: [] }, GAME, def).state, 'none');
  const refused = ColUi.printedCopiesFrom({ ok: false, message: 'Not reachable.\u0007' }, GAME, def);
  assert.equal(refused.state, 'failed');
  assert.equal(refused.reason, 'Not reachable.');
  assert.equal(ColUi.printedCopiesFrom({ ok: false, error: 'timeout' }, GAME, def).reason, '');
  assert.equal(ColUi.printedCopiesFrom(null, GAME, def).state, 'failed');
  // Hostile entries: each fails one check.
  const c = res.copies[0];
  const bad = [
    null, 'x', { ...c, number: '0' }, { ...c, number: '-1' }, { ...c, number: '1.5' }, { ...c, holding: 'short' },
    { ...c, holding: 'Public/' + c.holding }, { ...c, character: '' }, { ...c, picture: 'https://x/y.png' },
    { ...c, score: '1e9' }, { ...c, time: '8:61.00' }, { ...c, time_ms: '-5' }, { ...c, lives_lost: 'x' },
    { ...c } // a second copy #1
  ];
  const mixed = ColUi.printedCopiesFrom({ ...res, copies: res.copies.concat(bad), dropped: '2' }, GAME, def);
  assert.equal(mixed.state, 'ok');
  assert.equal(mixed.copies.length, 5);
  assert.equal(mixed.dropped, 2 + bad.length);
  assert.equal(ColUi.droppedLine(mixed.dropped), (2 + bad.length) + ' entries of the referee\'s list couldn\'t be read and are left out.');
  assert.equal(ColUi.droppedLine(1), '1 entry of the referee\'s list couldn\'t be read and is left out.');
  assert.equal(ColUi.droppedLine(0), '');
  // Text loses control characters.
  const odd = ColUi.printedCopiesFrom({ ...res, copies: [{ ...c, character: 'El\u0007f' }] }, GAME, def);
  assert.equal(odd.copies[0].character, 'El f');
});

test('views: the Completion grid sorts by score, time or number, in one order every time', () => {
  const { bridge, list, state } = screen('collection-view-completion');
  const def = list.collections.find((c) => c.name === 'Santa Run Completion').definition;
  const res = JSON.parse(stubAnswer(bridge, 'finisher', ['copies', JSON.stringify({ game_id: GAME })]));
  const copies = ColUi.printedCopiesFrom(res, GAME, def).copies;
  // Score high first (two tie on 9,990: by number), time fastest first, number.
  assert.deepEqual(numbers(ColUi.printedCopyCards(copies, 'score', state.copies, 99)), [3, 5, 1, 2, 4]);
  assert.deepEqual(numbers(ColUi.printedCopyCards(copies, 'time', state.copies, 99)), [1, 5, 4, 2, 3]);
  assert.deepEqual(numbers(ColUi.printedCopyCards(copies, 'number', state.copies, 99)), [1, 2, 3, 4, 5]);
  // Whatever order they come in.
  const reversed = copies.slice().reverse();
  for (const sort of ColUi.COPY_SORTS) {
    assert.deepEqual(numbers(ColUi.printedCopyCards(reversed, sort, [], 99)), numbers(ColUi.printedCopyCards(copies, sort, [], 99)), sort);
  }
  assert.deepEqual(numbers(ColUi.printedCopyCards(copies, 'nonsense', [], 99)), [3, 5, 1, 2, 4], 'an unknown sort is by score');
  // A long list sorts the same as a short one (the merge sort's runs).
  const many = [];
  for (let i = 1; i <= 300; i++) many.push({ number: i, holding: 'h' + i, score: i % 7, timeMs: 1000 + (i % 5), lost: 0 });
  const byScore = ColUi.sortedCopies(many, 'score');
  for (let i = 1; i < byScore.length; i++) {
    const a = byScore[i - 1];
    const b = byScore[i];
    assert.ok(a.score > b.score || (a.score === b.score && a.number < b.number), i);
  }
  // Cards: "#N", the run, "Printed to …" (never "owner"), and yours by holding.
  const cards = ColUi.printedCopyCards(copies, 'number', state.copies, 99);
  assert.equal(cards[3].numberLine, '#4');
  assert.equal(cards[3].character, 'Elf');
  assert.equal(cards[3].runLine, 'Score 9,840 · 8:41.62');
  assert.match(cards[3].printedTo, /^Printed to \S+…\S+$/);
  assert.equal(cards[3].printedTo, 'Printed to ' + cards[3].account);
  assert.equal(cards[3].yours, true);
  assert.ok(cards[3].holding !== '');
  assert.deepEqual(cards.map((c) => c.yours), [false, false, false, true, false]);
  assert.deepEqual(cards.filter((c) => !c.yours).map((c) => c.holding), ['', '', '', ''], 'only yours open an item view');
  for (const card of cards) assert.ok(!/owner/i.test(JSON.stringify(card)));
  assert.ok(!/owner/i.test(ColUi.REFEREE_LIST_LINE));
  // The first `shown` only, and how many more there are.
  assert.equal(ColUi.printedCopyCards(copies, 'score', [], 2).length, 2);
  assert.equal(ColUi.showMoreLine(12, 104), 'Show 12 more (12 of 104 shown)');
  assert.equal(ColUi.showMoreLine(96, 104), 'Show 8 more (96 of 104 shown)');
  assert.equal(ColUi.showMoreLine(5, 5), '');
});

test('views: a per-copy collection shows each copy\'s own picture, printed or not yet', () => {
  const item = { config: 'C', uri: 'cid://zX', minted: 3, recordsCopies: true };
  const cards = ColUi.perCopyCards(item, 104, [{ config: 'C', copy_number: 3, holding: 'H3' }], 12);
  assert.equal(cards.length, 12);
  assert.deepEqual(cards.slice(0, 4).map((c) => [c.numberLine, c.picture, c.status, c.yours]), [
    ['#1', 'cid://zX#1', 'Printed', false],
    ['#2', 'cid://zX#2', 'Printed', false],
    ['#3', 'cid://zX#3', 'Printed', true],
    ['#4', 'cid://zX#4', 'Not printed yet', false]
  ]);
  assert.equal(cards[2].holding, 'H3');
  assert.equal(ColUi.perCopyCards(item, 5000, [], 5000).length, ColUi.MAX_PER_COPY_PICTURES);
  assert.deepEqual(ColUi.perCopyCards(null, 5, [], 5), []);
  assert.equal(ColUi.collectionViewKind({ finisher: { completion: true } }, false), 'completion');
  assert.equal(ColUi.collectionViewKind({ recordsCopies: true }, true), 'percopy');
  assert.equal(ColUi.collectionViewKind({ recordsCopies: true }, false), 'other');
  assert.equal(ColUi.collectionViewKind({ recordsCopies: false }, true), 'other');
  assert.equal(ColUi.collectionViewKind(null, true), '');
});

test('views: a Completion collection view asks the referee once, on open and on Refresh only', () => {
  const { h, m, bridge, cfg } = viewMain();
  assert.equal(copiesAsks(h), 0, 'not on load');
  m.openCollectionView(cfg('Santa Run Completion'));
  assert.equal(m.colViewShown, true);
  assert.equal(m.colListShown, false);
  assert.equal(m.colViewKind, 'completion');
  assert.equal(copiesAsks(h), 1);
  // Refresh while it is read: still one.
  m.loadColViewCopies();
  assert.equal(copiesAsks(h), 1);
  const ask = takeCopies(h);
  assert.equal(ask.args[0], 'copies');
  assert.deepEqual({ ...JSON.parse(ask.args[1]) }, { game_id: GAME });
  // Until it answers: your own copy.
  assert.deepEqual(m.colViewCards.map((c) => c.numberLine), ['#4']);
  ask.reply(stubAnswer(bridge, 'finisher', ask.args));
  assert.equal(m.colViewListOk, true);
  assert.equal(m.colViewTotal, 5);
  assert.deepEqual(numbers(m.colViewCards), [3, 5, 1, 2, 4]);
  m.setColViewSort('time');
  assert.deepEqual(numbers(m.colViewCards), [1, 5, 4, 2, 3]);
  m.setColViewSort('nonsense');
  assert.equal(m.colViewSort, 'time');
  // The grid's pictures: one call at a time (#4's is already in, from Your copies).
  let asked = 0;
  while (h.waiting('cid_pixels') > 0) {
    assert.equal(h.waiting('cid_pixels'), 1, 'one at a time');
    const c = h.take('cid_pixels');
    assert.equal(c.args[1], String(ColUi.THUMB_SIDE));
    c.reply(stubAnswer(bridge, 'cid_pixels', c.args));
    asked += 1;
  }
  assert.equal(asked, 4);
  assert.equal(m.viewThumbBusy, false);
  // Refresh asks again; opening another view (no game) asks nothing.
  m.loadColViewCopies();
  assert.equal(copiesAsks(h), 1);
  takeCopies(h).reply(stubAnswer(bridge, 'finisher', ['copies', JSON.stringify({ game_id: GAME })]));
  m.openCollectionView(cfg('Pioneer Sketches'));
  m.openCollectionView(cfg('Santa Run Finishers'));
  assert.equal(copiesAsks(h), 0);
  assert.equal(m.colViewKind, 'other');
  assert.deepEqual(m.colViewCards.map((c) => c.numberLine), ['#3']);
  // Back: the list again, and a tab press closes a view too.
  m.closeCollectionView();
  assert.equal(m.colListShown, true);
  m.openCollectionView(cfg('Pioneer Sketches'));
  m.switchTab(ColUi.TAB_PIONEER);
  assert.equal(m.colListShown, true);
  assert.equal(m.colViewConfig, '');
  // Only these two places call it.
  assert.equal((MAIN_QML.match(/loadColViewCopies\(\)/g) || []).length, 3, 'its definition, open and Refresh');
});

test('views: a late or failed list never shows on the wrong view', () => {
  const { h, m, bridge, cfg } = viewMain();
  m.openCollectionView(cfg('Santa Run Completion'));
  const ask = takeCopies(h);
  m.openCollectionView(cfg('Pioneer Sketches'));
  ask.reply(stubAnswer(bridge, 'finisher', ask.args));
  assert.equal(m.colViewListHere, null, 'kept for the Completion view only');
  assert.equal(m.colViewKind, 'other');
  // Opened again: it reads the list again, and shows the one it has meanwhile.
  m.openCollectionView(cfg('Santa Run Completion'));
  assert.equal(m.colViewListOk, true);
  takeCopies(h).reply({ ok: false, message: 'The referee\'s list of printed copies couldn\'t be reached just now.' });
  assert.equal(m.colViewListHere.state, 'failed');
  assert.match(m.colViewListHere.reason, /couldn't be reached/);
  // Failed: your own copies, counted as such.
  assert.deepEqual(m.colViewCards.map((c) => [c.numberLine, c.yours]), [['#4', true]]);
  assert.equal(m.colViewTotal, 1);
  // No list for the game: the same, with its own words.
  m.loadColViewCopies();
  takeCopies(h).reply({ ok: true, game_id: GAME, copies: [], none: true });
  assert.equal(m.colViewListHere.state, 'none');
  assert.equal(m.colViewCards.length, 1);
});

test('views: the per-copy collection view pages its pictures', () => {
  const { h, m, bridge, cfg } = viewMain('collection-view-percopy');
  m.openCollectionView(cfg('Pioneer Faces'));
  assert.equal(m.colViewKind, 'percopy');
  assert.equal(m.colViewTotal, 104);
  assert.equal(m.colViewCards.length, ColUi.COPIES_PAGE);
  assert.deepEqual(m.colViewCards.slice(0, 4).map((c) => c.status), ['Printed', 'Printed', 'Printed', 'Not printed yet']);
  assert.equal(m.colViewCards[2].yours, true);
  assert.equal(copiesAsks(h), 0);
  let asked = answerAllSerial(h, bridge);
  assert.equal(asked, ColUi.COPIES_PAGE - 1, '#3 came with Your copies');
  m.showMoreViewCards();
  assert.equal(m.colViewCards.length, 2 * ColUi.COPIES_PAGE);
  asked = answerAllSerial(h, bridge);
  assert.equal(asked, ColUi.COPIES_PAGE);
  // A closed view asks for no more.
  m.showMoreViewCards();
  m.closeCollectionView();
  const c = h.take('cid_pixels');
  c.reply(stubAnswer(bridge, 'cid_pixels', c.args));
  assert.equal(h.waiting('cid_pixels'), 0);
});

function answerAllSerial(h, bridge) {
  let n = 0;
  while (h.waiting('cid_pixels') > 0) {
    assert.equal(h.waiting('cid_pixels'), 1);
    const c = h.take('cid_pixels');
    c.reply(stubAnswer(bridge, 'cid_pixels', c.args));
    n += 1;
  }
  return n;
}

test('views: the item view opens from Your copies or a collection view, and back goes there', () => {
  const { h, m, bridge, cfg, state } = viewMain('copy-view');
  const cmp = state.copies.find((c) => c.completion);
  m.openCopyView(cmp.holding, 'copies');
  assert.equal(m.copyViewShown, true);
  assert.equal(m.colListShown, false);
  assert.equal(m.copyViewModel.title, 'Santa Run Completion · #4');
  // The big picture for the crisp drawing (a note picture comes at its own 384 px).
  const big = h.take('cid_pixels');
  assert.deepEqual([...big.args], [m.copyViewModel.picture, String(ColUi.BIG_SIDE)]);
  big.reply(stubAnswer(bridge, 'cid_pixels', big.args));
  assert.equal(m.cidBigCache[m.copyViewModel.picture].width, 384);
  assert.equal(m.copyViewCollection.finisher.completion, true);
  m.closeCopyView();
  assert.equal(m.colListShown, true);
  // From the collection view: back to it.
  m.openCollectionView(cfg('Santa Run Completion'));
  takeCopies(h).reply(stubAnswer(bridge, 'finisher', ['copies', JSON.stringify({ game_id: GAME })]));
  m.openCopyView(cmp.holding, 'collection');
  assert.equal(m.copyViewFrom, 'collection');
  assert.equal(m.colViewShown, false);
  m.closeCopyView();
  assert.equal(m.colViewShown, true);
  // A big picture that can't be loaded says so in the item view.
  const fin = state.copies.find((c) => c.name === 'Pioneer Sketches');
  m.openCopyView(fin.holding, 'copies');
  const c = h.take('cid_pixels', ColUi.heldCopyPicture(fin));
  c.reply({ ok: false, error: 'The picture isn\'t stored any more.' });
  assert.equal(m.viewBigError, 'The picture isn\'t stored any more.');
  // A copy that isn't held: nothing opens; the Finisher sheet closes a view.
  m.openCopyView('NotHeld1111111111111111111111111111', 'copies');
  assert.equal(m.copyViewHolding, fin.holding);
  m.showFinisherSheet();
  assert.equal(m.copyViewShown, false);
  assert.equal(m.colListShown, true);
});

test('views: "Your game NFT claims" hides only the claims that landed', () => {
  const claims = [
    { game_id: GAME, state: 'landed', completion: true },
    { game_id: 'a'.repeat(32), state: 'sent' },
    { game_id: 'b'.repeat(32), state: 'verified' },
    { game_id: 'c'.repeat(32), state: 'refused', can_retry: true },
    { game_id: 'd'.repeat(32), state: 'failed', can_retry: true },
    { game_id: 'e'.repeat(32), state: '' }
  ];
  assert.deepEqual(FinUi.shownClaims(claims).map((c) => c.state), ['sent', 'verified', 'refused', 'failed', '']);
  assert.deepEqual(FinUi.shownClaims([{ state: 'landed' }]), []);
  assert.deepEqual(FinUi.shownClaims(null), []);
  // The heading follows the rows that show.
  assert.equal(FinUi.claimsHeading(FinUi.shownClaims(claims)), 'Your Finisher claims');
  assert.equal(FinUi.claimsHeading(FinUi.shownClaims([{ state: 'sent', completion: true }])), 'Your game NFT claims');
  const h = loadMain({ finClaims: claims });
  assert.equal(h.main.finClaimsShown.length, 5);
  assert.equal(h.main.finClaims.length, 6, 'the saved claims stay');
  // The card: its rows, heading and visibility all from the shown claims.
  assert.ok(MAIN_QML.includes('visible: root.colListShown && root.finClaimsShown.length > 0'));
  assert.ok(MAIN_QML.includes('model: root.finClaimsShown'));
  assert.ok(!MAIN_QML.includes('model: root.finClaims\n'));
  // The view screens' landed claim leaves no card.
  const { bridge } = screen('copies-grid');
  const saved = JSON.parse(stubAnswer(bridge, 'finisher', ['claims', '{}']));
  const list = saved.claims || saved.value || [];
  assert.ok(list.length > 0);
  assert.deepEqual(FinUi.shownClaims(list), []);
});

test('views: the screens in Main.qml', () => {
  // The crisp drawing: whole steps, nearest-neighbour, only for a Completion note's picture.
  const thumb = MAIN_QML.slice(MAIN_QML.indexOf('component ColThumbCanvas'), MAIN_QML.indexOf('component PortraitCanvas'));
  assert.ok(thumb.includes('property bool crisp: false'));
  assert.ok(thumb.includes('smooth: !thumbBox.sharp'));
  // 0.8.2: animated and small pictures are pixel art too.
  assert.ok(thumb.includes('readonly property bool sharp: crisp || anim !== null || (showsImage && PicAnim.isSmallPicture(pixels.width, pixels.height)'));
  assert.ok(thumb.includes('&& drawSide >= (crop ? Math.min('), 'a small still is sharp only when drawn larger');
  assert.ok(thumb.includes('var step = scale >= 1 ? Math.floor(scale) : 1 / Math.ceil(1 / scale)'));
  const crispUses = MAIN_QML.match(/^\s+crisp: .*$/gm) || [];
  assert.equal(crispUses.length, 2);
  assert.match(crispUses[1], /crisp: !mintSheet\.random/, 'the claim sheet draws pixel art (0.10.2), and a random collection\'s picture as it is (0.12.0)');
  assert.match(MAIN_QML, /ColThumbCanvas \{\s+side: mintSheet\.side\n/, 'drawn at the size the claim sheet gives it (0.10.3)');
  assert.match(crispUses[0], /crisp: copyViewCol\.view !== null && copyViewCol\.view\.notePicture && copyViewCol\.big !== null/);
  assert.ok(MAIN_QML.includes('? ColUi.notePictureSide(width - 4) + 4'), 'the box adds its 2 px margin a side');
  // Your copies: a wrapping grid of cards that open the item view.
  const copies = MAIN_QML.slice(MAIN_QML.indexOf('id: copiesCardCol'), MAIN_QML.indexOf('// Your Finisher claims'));
  assert.ok(copies.includes('Flow {'));
  assert.ok(copies.includes('onClicked: root.openCopyView(heldCard.modelData.holding, "copies")'));
  assert.ok(copies.includes('text: ColUi.UNCHECKED_LINE'));
  // A list row opens its view from under its own picture, links and Claim.
  const row = MAIN_QML.slice(MAIN_QML.indexOf('id: colCard'), MAIN_QML.indexOf('id: bigArtCol'));
  assert.ok(row.indexOf('id: colRowArea') > 0 && row.indexOf('id: colRowArea') < row.indexOf('id: colRow\n'));
  assert.ok(row.includes('onPressed: root.startCollectionClaim(modelData)'));
  assert.ok(row.includes('text: "View collection"'));
  // The views hide the rest of the tab, but never a Finisher sheet.
  assert.ok(MAIN_QML.includes('id: finSheetCard\n                    visible: root.finIntent !== null\n'));
  assert.ok(MAIN_QML.includes('visible: root.colListShown\n                    Layout.fillWidth: true\n                    implicitHeight: listCardCol.implicitHeight + 28'));
  assert.ok(MAIN_QML.includes('visible: root.colListShown && (root.heldCopies.length > 0 || root.sentMint !== null || root.sentCopies.length > 0)'));
  // Every text in the views is plain.
  const views = MAIN_QML.slice(MAIN_QML.indexOf('// ── Item view (0.8.1)'), MAIN_QML.indexOf('// Non-entrant notice'));
  assert.equal((views.match(/textFormat: Text\.PlainText/g) || []).length, (views.match(/^\s+Text \{$/gm) || []).length);
  assert.ok(!/owner/i.test(views));
});

test('views: the stub screens', () => {
  for (const mode of ColUi.VIEW_STUB_MODES) {
    assert.ok(ColUi.isViewStubMode(mode), mode);
    const { bridge, list, state } = screen(mode);
    assert.equal(list.collections.length, 4, mode);
    assert.equal(state.copies.length, 4, mode);
    const merged = ColUi.mergeCollectionsList(list.collections, state.copies, '').items;
    assert.equal(merged.length, 4, mode);
    for (const c of state.copies) {
      assert.ok(ColUi.isValidBase58Id(c.holding), mode);
      const pic = ColUi.heldCopyPicture(c);
      const px = JSON.parse(stubAnswer(bridge, 'cid_pixels', [pic, String(ColUi.BIG_SIDE)]));
      assert.equal(px.ok, true, pic);
    }
  }
  assert.ok(!ColUi.isViewStubMode('completion-copy'));
  assert.equal(Stub.stubViewHolding('copy-view') !== '', true);
  assert.equal(Stub.stubViewHolding('collection-view-completion'), '');
  assert.equal(Stub.stubViewConfig('collection-view-percopy') !== '', true);
  // Only the copies-grid screen has a copy that couldn't be checked.
  assert.deepEqual(screen('copies-grid').state.copies.map((c) => c.unchecked), [false, false, true, false]);
  assert.deepEqual(screen('copy-view').state.copies.map((c) => c.unchecked), [false, false, false, false]);
  // The copies op: the list, can't be reached, no list for another game, a bad id.
  const ask = (mode, game) => JSON.parse(stubAnswer(Stub.createStubBridge(mode), 'finisher', ['copies', JSON.stringify({ game_id: game })]));
  const ok = ask('collection-view-completion', GAME);
  assert.equal(ok.copies.length, 5);
  for (const c of ok.copies) {
    assert.ok(CID_RE.test(c.picture));
    for (const k of ['number', 'score', 'time_ms', 'lives_lost']) assert.equal(typeof c[k], 'string', k);
    const px = JSON.parse(stubAnswer(Stub.createStubBridge('collection-view-completion'), 'cid_pixels', [c.picture, '512']));
    assert.equal(px.value.width, 384);
  }
  assert.equal(ask('collection-view-nolist', GAME).ok, false);
  assert.match(ask('collection-view-nolist', GAME).message, /couldn't be reached/);
  assert.equal(ask('collection-view-completion', 'a'.repeat(32)).none, true);
  assert.equal(ask('completion-copy', GAME).none, true);
  assert.equal(ask('collection-view-completion', 'nope').ok, false);
  const unknown = JSON.parse(stubAnswer(Stub.createStubBridge('copy-view'), 'finisher', ['nope', '{}']));
  assert.match(unknown.error, /balance, or copies\.$/);
});
