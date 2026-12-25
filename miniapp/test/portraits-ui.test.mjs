// SPDX-License-Identifier: MIT OR Apache-2.0
// Portraits tab (0.8.0): the view logic in portraits_ui.mjs, the stub answers (from the core's own
// fixture), and Main.qml's generate / replace / remove / hand-off functions with a fake bridge.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as PortUi from '../basecamp/qml/portraits_ui.mjs';
import * as ColUi from '../basecamp/qml/collections_ui.mjs';
import * as Ui from '../basecamp/qml/pioneers_ui.mjs';
import * as Stub from '../basecamp/qml/StubModule.mjs';
import { STUB_PORTRAITS, STUB_PORTRAITS_SEED, STUB_SAVE_12, STUB_RARITY } from '../basecamp/qml/stub_portraits.mjs';
import { loadMain } from './main-qml-harness.mjs';

const MAIN_QML = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
const DOCS = readFileSync(new URL('../../docs/PORTRAITS.md', import.meta.url), 'utf8');

function genReply(n) {
  const list = STUB_PORTRAITS.slice(0, n);
  return { ok: true, seed: STUB_PORTRAITS_SEED, count: n, last_draw: list[n - 1].draw, portraits: list };
}

test('seeds: the core rule (1 to 32 letters, digits, spaces, - _ . after trimming)', () => {
  assert.deepEqual(PortUi.validateSeed('  K7QH-2MXA '), { ok: true, clean: 'K7QH-2MXA', error: '' });
  assert.equal(PortUi.validateSeed('pioneer 0001').ok, true);
  assert.equal(PortUi.validateSeed('x.y_z-9').ok, true);
  assert.equal(PortUi.validateSeed('a'.repeat(32)).ok, true);
  for (const bad of ['', '   ', 'a'.repeat(33), 'a\nb', 'tab\there', 'café', 'a/b', 'a"b', '<b>', 'a‮b', 'x\0']) {
    const c = PortUi.validateSeed(bad);
    assert.equal(c.ok, false, JSON.stringify(bad));
    assert.ok(c.error.length > 0);
  }
  assert.equal(PortUi.validateSeed(null).ok, false);
});

test('counts: a whole number from 1 to 100', () => {
  assert.deepEqual(PortUi.validateCount('12'), { ok: true, count: 12, error: '' });
  assert.equal(PortUi.validateCount(' 100 ').count, 100);
  assert.equal(PortUi.validateCount('1').count, 1);
  for (const bad of ['', '0', '101', '-1', '1.5', '12a', '1e2', '9999999', ' ', null]) {
    assert.equal(PortUi.validateCount(bad).ok, false, JSON.stringify(bad));
  }
  // The faucet pays only when the Pioneers account can't (the add form says who pays), 0.8.0.
  assert.equal(PortUi.COUNT_HINT, '1 to 100. The faucet can pay for storing up to 100 pictures.');
});

test('a random seed: 8 unambiguous letters and digits, and a valid seed', () => {
  let k = 0;
  const seq = [0, 0.5, 0.99, 0.2, 0.75, 0.1, 0.33, 0.999999];
  const s = PortUi.randomSeed(() => seq[k++ % seq.length]);
  assert.match(s, /^[A-Z2-9]{4}-[A-Z2-9]{4}$/);
  assert.equal(PortUi.validateSeed(s).ok, true);
  assert.ok(!/[01OIL]/.test(s));
  // Out-of-range draws are clamped, never undefined.
  assert.match(PortUi.randomSeed(() => 1), /^[A-Z2-9]{4}-[A-Z2-9]{4}$/);
  assert.match(PortUi.randomSeed(() => NaN), /^[A-Z2-9]{4}-[A-Z2-9]{4}$/);
  // Math.random by default.
  assert.match(PortUi.randomSeed(), /^[A-Z2-9]{4}-[A-Z2-9]{4}$/);
  assert.notEqual(PortUi.randomSeed(() => 0), PortUi.randomSeed(() => 0.5));
});

test('the fixture is what the core wrote: 13 different portraits of one seed, 24x24 RGBA', () => {
  assert.equal(STUB_PORTRAITS_SEED, PortUi.STUB_SEED);
  assert.equal(STUB_PORTRAITS.length, 13);
  const keys = new Set(STUB_PORTRAITS.map((p) => p.key));
  assert.equal(keys.size, 13, 'no repeated trait mix');
  for (let i = 1; i < STUB_PORTRAITS.length; i++) assert.ok(STUB_PORTRAITS[i].draw > STUB_PORTRAITS[i - 1].draw);
  for (const p of STUB_PORTRAITS) {
    assert.equal(p.traits.length, 6);
    assert.ok(p.png_bytes > 0 && p.png_bytes < 4096, `png ${p.png_bytes}`);
  }
  assert.equal(STUB_SAVE_12.name, 'Portraits LANTERN-24');
  assert.match(STUB_SAVE_12.description, /^12 portraits from seed LANTERN-24, drawn by Logos Pioneers\. Kind: /);
  assert.equal(STUB_SAVE_12.sizes.length, 12);
});

test('docs/PORTRAITS.md publishes the rarity table the core uses', () => {
  assert.equal(STUB_RARITY.weight_total, 1000);
  assert.equal(STUB_RARITY.traits.length, 6);
  for (const t of STUB_RARITY.traits) {
    const sum = t.values.reduce((a, v) => a + v.weight, 0);
    assert.equal(sum, 1000, t.trait);
    for (const v of t.values) {
      const row = `| ${t.trait} | ${v.value} | ${v.weight} | ${v.percent} |`;
      assert.ok(DOCS.includes(row), `docs miss ${row}`);
    }
  }
  // Our own names only.
  const all = JSON.stringify(STUB_RARITY).toLowerCase();
  for (const w of ['zombie', 'alien', 'cigarette', 'vape']) assert.ok(!all.includes(w), w);
});

test('a generate reply becomes the view list; damaged or missing replies are plain errors', () => {
  const r = PortUi.portraitsFromReply(genReply(12));
  assert.equal(r.ok, true);
  assert.equal(r.list.length, 12);
  assert.equal(r.seed, 'LANTERN-24');
  assert.equal(r.lastDraw, STUB_PORTRAITS[11].draw);
  const one = r.list[0];
  assert.equal(one.pixels.width, 24);
  assert.equal(one.pixels.bytes.length, 24 * 24 * 4);
  assert.equal(one.traits.length, 6);
  assert.equal(one.traits[0].trait, 'Kind');
  assert.match(one.traits[0].percent, /^\d+\.\d%$/);
  assert.match(one.oneIn, /^[0-9,]+$/);

  assert.equal(PortUi.portraitsFromReply(null).ok, false);
  assert.match(PortUi.portraitsFromReply({ ok: false, error: 'timeout' }).error, /didn't answer/);
  assert.equal(PortUi.portraitsFromReply({ ok: false, error: 'A seed is at most 32 characters.' }).error, 'A seed is at most 32 characters.');
  const damaged = genReply(2);
  damaged.portraits = [{ ...damaged.portraits[0], rgba_b64: 'AAAA' }, damaged.portraits[1]];
  assert.match(PortUi.portraitsFromReply(damaged).error, /damaged/);
  assert.equal(PortUi.portraitsFromReply({ ok: true, portraits: [] }).ok, false);
  assert.equal(PortUi.portraitFromReply({ ...STUB_PORTRAITS[0], side: 32 }), null);
  assert.equal(PortUi.portraitFromReply({ ...STUB_PORTRAITS[0], draw: -1 }), null);
});

test('pixel runs cover every pixel once, in whole pixels (nearest-neighbour painting)', () => {
  const item = PortUi.portraitFromReply(STUB_PORTRAITS[0]);
  const runs = PortUi.pixelRuns(item.pixels);
  const perRow = new Array(24).fill(0);
  for (const r of runs) {
    assert.ok(Number.isInteger(r.x) && Number.isInteger(r.y) && Number.isInteger(r.n));
    assert.match(r.color, /^rgba\(\d+,\d+,\d+,1\)$/);
    perRow[r.y] += r.n;
  }
  assert.deepEqual(perRow, new Array(24).fill(24));
  // Adjacent runs on a row differ in colour.
  for (let i = 1; i < runs.length; i++) {
    if (runs[i].y === runs[i - 1].y) assert.notEqual(runs[i].color, runs[i - 1].color);
  }
  assert.deepEqual(PortUi.pixelRuns(null), []);
  assert.deepEqual(PortUi.pixelRuns({ width: 2, height: 2, bytes: [1, 2, 3] }), []);
  assert.equal(PortUi.pixelScale(72), 3);
  assert.equal(PortUi.pixelScale(80), 3);
  assert.equal(PortUi.pixelScale(10), 1);
  assert.equal(PortUi.bigSide(652), 288);
  assert.equal(PortUi.bigSide(314), 288, '390 px window');
  assert.equal(PortUi.bigSide(280), 240);
  assert.equal(PortUi.bigSide(288) % 24, 0);
});

test('list edits never change the list in place; the large view follows a removal', () => {
  const list = PortUi.portraitsFromReply(genReply(5)).list;
  const cut = PortUi.removeAt(list, 1);
  assert.equal(list.length, 5);
  assert.equal(cut.length, 4);
  assert.deepEqual(PortUi.drawsOf(cut), [list[0].draw, list[2].draw, list[3].draw, list[4].draw]);
  const swapped = PortUi.replaceAt(list, 2, { draw: 99 });
  assert.equal(swapped[2].draw, 99);
  assert.equal(list[2].draw, STUB_PORTRAITS[2].draw);
  assert.equal(PortUi.bigAfterRemove(-1, 0, 4), -1);
  assert.equal(PortUi.bigAfterRemove(3, 1, 4), 2);
  assert.equal(PortUi.bigAfterRemove(1, 1, 4), 1, 'the next one moves up into view');
  assert.equal(PortUi.bigAfterRemove(4, 4, 4), 3, 'the last one: the one before it');
  assert.equal(PortUi.bigAfterRemove(0, 3, 4), 0);
  assert.equal(PortUi.bigAfterRemove(0, 0, 0), -1);
});

test('words: plain lines, one picture per copy, and the faucet limit', () => {
  assert.equal(PortUi.generatingLine(12), 'Generating 12 portraits…');
  assert.equal(PortUi.generatingLine(1), 'Generating 1 portrait…');
  assert.equal(PortUi.generatedLine(12, 'K7QH-2MXA'), '12 portraits from seed K7QH-2MXA. Tap one to see it large.');
  assert.equal(PortUi.removedLine(5, 11), 'Removed #5. 11 portraits left.');
  assert.equal(PortUi.replacedLine(3), 'Replaced #3 with a new portrait.');
  assert.equal(PortUi.oneInLine('48,213'), 'About 1 in 48,213 portraits has this exact mix.');
  assert.equal(PortUi.oneInLine(''), '');
  assert.equal(PortUi.groupDigits('1234567'), '1,234,567');
  assert.equal(PortUi.groupDigits('991'), '991');
  assert.equal(PortUi.groupDigits('12a'), '');
  assert.equal(PortUi.groupDigits('99999999999999999999'), '99,999,999,999,999,999,999');
  assert.match(PortUi.HANDOFF_LINE, /one copy's own picture/);
  assert.match(PortUi.HANDOFF_LINE, /The faucet can pay for storing them\. You check the form, which says who pays, and approve/);
  for (const line of [PortUi.COUNT_HINT, PortUi.HANDOFF_LINE]) assert.ok(!/faucet pays/.test(line), line);
  assert.match(PortUi.handoffDoneLine(12), /^Opened Add a collection with 12 pictures/);
});

test('hand-off: refused plainly before anything is saved, in this order', () => {
  const ok = { count: 12, entered: true, adding: false, pending: false, listKnown: true, perCopy: true };
  assert.equal(PortUi.handoffBlocked(ok), '');
  assert.equal(PortUi.handoffBlocked({ ...ok, count: 0 }), 'Generate portraits first.');
  assert.equal(PortUi.handoffBlocked({ ...ok, entered: false }), PortUi.NOT_ENTERED_LINE);
  assert.equal(PortUi.handoffBlocked({ ...ok, adding: true }), PortUi.BUSY_ADD_LINE);
  assert.equal(PortUi.handoffBlocked({ ...ok, pending: true }), PortUi.PENDING_LINE);
  assert.equal(PortUi.handoffBlocked({ ...ok, perCopy: false }), PortUi.NO_PER_COPY_LINE);
  assert.equal(PortUi.handoffBlocked({ ...ok, listKnown: false, perCopy: false }), '', 'not known yet: the list is read first');
  const folder = '/data/portraits/abc';
  assert.equal(PortUi.handoffNoteApplies([{ path: folder + '/portrait-001.png' }, { path: folder + '/portrait-002.png' }], folder), true);
  assert.equal(PortUi.handoffNoteApplies([{ path: folder + '/portrait-001.png' }, { path: '/Users/x/face.png' }], folder), false);
  assert.equal(PortUi.handoffNoteApplies([{ path: folder + 'x/portrait-001.png' }], folder), false);
  assert.equal(PortUi.handoffNoteApplies([], folder), false);
  assert.equal(PortUi.handoffNoteApplies([{ path: folder + '/portrait-001.png' }], ''), false);
});

test('stub: Portraits answers come from the fixture, and a saved portrait previews as itself', () => {
  const bridge = Stub.createStubBridge('portraits-handoff');
  const call = (m, args) => JSON.parse(bridge.callModule(Ui.CORE_MODULE, m, args));
  const g = call('portraits_generate', ['LANTERN-24', '12']);
  assert.equal(g.ok, true);
  assert.equal(g.portraits.length, 12);
  assert.equal(call('portraits_generate', ['bad\nseed', '12']).ok, false);
  assert.equal(call('portraits_generate', ['LANTERN-24', '101']).ok, false);
  const draws = g.portraits.map((p) => p.draw);
  const r = call('portraits_replace', ['LANTERN-24', JSON.stringify({ after: g.last_draw, keep: draws })]);
  assert.equal(r.ok, true);
  assert.equal(r.portrait.draw, STUB_PORTRAITS[12].draw);
  const s = call('portraits_save', ['LANTERN-24', JSON.stringify(draws)]);
  assert.equal(s.ok, true);
  assert.equal(s.paths.length, 12);
  assert.match(s.paths[0], /\/portraits\/[0-9a-f]{16}\/portrait-001\.png$/);
  assert.match(s.paths[11], /portrait-012\.png$/);
  assert.equal(s.description, STUB_SAVE_12.description);
  const prev = call('prepare_picture', [s.paths[3]]);
  assert.equal(prev.ok, true);
  assert.equal(prev.width, 120);
  assert.equal(prev.stored_size, STUB_PORTRAITS[3].png_bytes);
  // The mode is a room entrant with one picture per copy offered.
  const list = call('collections_list', []);
  assert.equal(list.per_copy.available, true);
});

test('Main.qml: Generate is busy at once, sends strings, and ends in a plain result', () => {
  const h = loadMain({ portraitSeed: 'LANTERN-24', portraitCount: '12' });
  const m = h.main;
  m.generatePortraits('generate', null);
  assert.equal(m.portraitBusy, 'generate');
  assert.equal(m.portraitLine, 'Generating 12 portraits…');
  m.generatePortraits('generate', null);
  m.shufflePortraits();
  assert.equal(h.waiting('portraits_generate'), 1, 'one at a time');
  assert.equal(m.portraitSeed, 'LANTERN-24', 'Shuffle waits too');
  const c = h.take('portraits_generate');
  assert.deepEqual([...c.args], ['LANTERN-24', '12']);
  c.reply(genReply(12));
  assert.equal(m.portraitBusy, '');
  assert.equal(m.portraits.length, 12);
  assert.equal(m.portraitSeedShown, 'LANTERN-24');
  assert.equal(m.portraitLine, '12 portraits from seed LANTERN-24. Tap one to see it large.');
  assert.equal(m.portraitError, '');

  // A bad seed or count is refused before the core is asked.
  m.portraitSeed = 'no/slash';
  m.generatePortraits('generate', null);
  assert.equal(h.waiting('portraits_generate'), 0);
  assert.match(m.portraitError, /letters, digits/);
  assert.equal(m.portraits.length, 12, 'the set shown stays');
  m.portraitSeed = 'LANTERN-24';
  m.portraitCount = '500';
  m.generatePortraits('generate', null);
  assert.equal(h.waiting('portraits_generate'), 0);
  assert.match(m.portraitError, /1 to 100/);

  // A core refusal and no answer are plain lines too.
  m.portraitCount = '12';
  m.generatePortraits('generate', null);
  h.take('portraits_generate').reply({ ok: false, error: 'timeout' });
  assert.equal(m.portraitBusy, '');
  assert.match(m.portraitError, /didn't answer/);
});

test('Main.qml: Shuffle draws a new seed and generates with it', () => {
  const h = loadMain({ portraitSeed: 'LANTERN-24', portraitCount: '3' });
  const m = h.main;
  m.shufflePortraits();
  assert.equal(m.portraitBusy, 'shuffle');
  assert.notEqual(m.portraitSeed, 'LANTERN-24');
  assert.match(m.portraitSeed, /^[A-Z2-9]{4}-[A-Z2-9]{4}$/);
  assert.equal(h.take('portraits_generate').args[0], m.portraitSeed);
});

test('Main.qml: open large, replace (the core gets every draw shown), remove', () => {
  const h = loadMain({ portraitSeed: 'LANTERN-24', portraitCount: '12' });
  const m = h.main;
  m.generatePortraits('generate', null);
  h.take('portraits_generate').reply(genReply(12));
  m.openPortrait(4);
  assert.equal(m.portraitBig, 4);
  assert.equal(m.portraitBigItem.draw, STUB_PORTRAITS[4].draw);
  m.openPortrait(4);
  assert.equal(m.portraitBig, -1, 'a second tap closes it');
  m.openPortrait(4);

  m.replacePortrait(4);
  assert.equal(m.portraitBusy, 'replace');
  assert.equal(m.portraitLine, 'Drawing a new portrait for #5…');
  m.removePortrait(0);
  assert.equal(m.portraits.length, 12, 'no remove while a replace runs');
  const c = h.take('portraits_replace');
  assert.equal(c.args[0], 'LANTERN-24');
  const args = JSON.parse(c.args[1]);
  assert.equal(args.after, STUB_PORTRAITS[11].draw);
  assert.deepEqual([...args.keep], STUB_PORTRAITS.slice(0, 12).map((p) => p.draw));
  c.reply({ ok: true, portrait: STUB_PORTRAITS[12], last_draw: STUB_PORTRAITS[12].draw });
  assert.equal(m.portraitBusy, '');
  assert.equal(m.portraits[4].draw, STUB_PORTRAITS[12].draw);
  assert.equal(m.portraitLastDraw, STUB_PORTRAITS[12].draw);
  assert.equal(m.portraitLine, 'Replaced #5 with a new portrait.');

  m.removePortrait(4);
  assert.equal(m.portraits.length, 11);
  assert.equal(m.portraitBig, 4);
  assert.equal(m.portraitBigItem.draw, STUB_PORTRAITS[5].draw);
  assert.equal(m.portraitLine, 'Removed #5. 11 portraits left.');

  // A failed replace leaves the portrait and says so.
  m.replacePortrait(0);
  h.take('portraits_replace').reply({ ok: false, error: 'Could not find a different portrait for this seed.' });
  assert.equal(m.portraits[0].draw, STUB_PORTRAITS[0].draw);
  assert.equal(m.portraitError, 'Could not find a different portrait for this seed.');
});

test('Main.qml: the hand-off is refused for a non-entrant and with an unfinished collection', () => {
  const h = loadMain({ portraitSeed: 'LANTERN-24', portraitCount: '4', roomEntered: false });
  const m = h.main;
  m.makeCollectionFromPortraits();
  assert.equal(m.portraitHandoffError, 'Generate portraits first.');
  m.generatePortraits('generate', null);
  h.take('portraits_generate').reply(genReply(4));
  m.makeCollectionFromPortraits();
  assert.equal(m.portraitHandoffError, PortUi.NOT_ENTERED_LINE);
  assert.equal(h.waiting('collections_list'), 0);
  assert.equal(h.waiting('portraits_save'), 0);
  m.roomEntered = true;
  m.pendingCreate = { name: 'Orbit Postcards', step: 'upload' };
  m.makeCollectionFromPortraits();
  assert.equal(m.portraitHandoffError, PortUi.PENDING_LINE);
});

function perCopyList(available) {
  return {
    ok: true, collections: [], per_copy: { available, mint_v2: true, helper_ready: true, faucet_prices: available, create_per_picture: '1000000', create_max_paid_pictures: '100' },
  };
}

test('Main.qml: the hand-off reads the list, saves, then fills the existing add form', () => {
  const h = loadMain({ portraitSeed: 'LANTERN-24', portraitCount: '12', roomEntered: true, activeTab: ColUi.TAB_PORTRAITS });
  const m = h.main;
  m.generatePortraits('generate', null);
  h.take('portraits_generate').reply(genReply(12));
  m.makeCollectionFromPortraits();
  assert.equal(m.portraitBusy, 'handoff', 'busy at once');
  assert.equal(m.portraitHandoffLine, 'Checking the collection form…');
  m.makeCollectionFromPortraits();
  m.generatePortraits('generate', null);
  assert.equal(h.waiting('portraits_generate'), 0);
  h.take('collections_list').reply(perCopyList(true));
  h.take('collections_state').reply({ ok: true, copies: [], pending_create: null });
  assert.equal(m.portraitHandoffLine, 'Saving the pictures…');
  const save = h.take('portraits_save');
  assert.equal(save.args[0], 'LANTERN-24');
  assert.deepEqual(JSON.parse(save.args[1]), STUB_PORTRAITS.slice(0, 12).map((p) => p.draw));
  const folder = '/data/portraits/5e0d6a91c3b27f48';
  const paths = [];
  for (let i = 1; i <= 12; i++) paths.push(`${folder}/portrait-${String(i).padStart(3, '0')}.png`);
  save.reply({ ok: true, folder, paths, sizes: STUB_SAVE_12.sizes, name: STUB_SAVE_12.name, description: STUB_SAVE_12.description, counts: STUB_SAVE_12.counts });
  assert.equal(m.portraitBusy, '');
  assert.equal(m.activeTab, ColUi.TAB_COLLECTIONS);
  assert.equal(m.addFormOpen, true);
  assert.equal(m.addName, 'Portraits LANTERN-24');
  assert.equal(m.addCopies, '12');
  assert.equal(m.addPictureMode, 'files');
  assert.equal(m.portraitFormNote, STUB_SAVE_12.description);
  assert.match(m.portraitHandoffLine, /^Opened Add a collection with 12 pictures/);
  // The form's own picture check runs on each file, one at a time, in copy order.
  assert.equal(m.addPicturesChecking, true);
  for (let i = 0; i < 12; i++) {
    const pp = h.take('prepare_picture');
    assert.equal(pp.args[0], paths[i]);
    pp.reply({ ok: true, path: paths[i], size: STUB_SAVE_12.sizes[i], stored_size: STUB_SAVE_12.sizes[i], width: 1, height: 1, rgba_b64: 'AAAA/w==' });
  }
  assert.equal(m.addPicturesChecking, false);
  assert.equal(m.addPictures.length, 12);
  assert.equal(m.portraitNoteShown, true);
  // Nothing was sent: no start, no faucet.
  assert.equal(h.waiting('start'), 0);
  assert.equal(h.waiting('faucet'), 0);
  // Other pictures chosen later: the note goes.
  m.addPictures = [{ path: '/Users/x/face-1.png', name: 'face-1.png', stored: 100 }];
  assert.equal(m.portraitNoteShown, false);
});

test('Main.qml: the hand-off stops plainly when one picture per copy is not offered', () => {
  const h = loadMain({ portraitSeed: 'LANTERN-24', portraitCount: '3', roomEntered: true });
  const m = h.main;
  m.generatePortraits('generate', null);
  h.take('portraits_generate').reply(genReply(3));
  m.makeCollectionFromPortraits();
  h.take('collections_list').reply(perCopyList(false));
  h.take('collections_state').reply({ ok: true, copies: [], pending_create: null });
  assert.equal(m.portraitBusy, '');
  assert.equal(m.portraitHandoffError, PortUi.NO_PER_COPY_LINE);
  assert.equal(h.waiting('portraits_save'), 0);
  assert.equal(m.addFormOpen, false);
  // An unfinished collection found by that read is refused too.
  m.makeCollectionFromPortraits();
  h.take('collections_list').reply(perCopyList(true));
  h.take('collections_state').reply({ ok: true, copies: [], pending_create: { name: 'Old', step: 'upload' } });
  assert.equal(m.portraitHandoffError, PortUi.PENDING_LINE);
  // A failed save is a plain line, and the form is untouched.
  m.pendingCreate = null;
  m.makeCollectionFromPortraits();
  h.take('collections_list').reply(perCopyList(true));
  h.take('collections_state').reply({ ok: true, copies: [], pending_create: null });
  h.take('portraits_save').reply({ ok: false, error: 'Could not make the portraits folder: disk full' });
  assert.equal(m.portraitHandoffError, 'Could not make the portraits folder: disk full');
  assert.equal(m.addFormOpen, false);
});

test('Main.qml: the Portraits tab is a third tab, left-aligned, and draws pixels with fillRect only', () => {
  assert.match(MAIN_QML, /import "portraits_ui\.mjs" as PortUi/);
  assert.match(MAIN_QML, /id: tabPortraitsBtn[\s\S]*text: "Portraits"/);
  assert.match(MAIN_QML, /Flow \{\n\s+id: topTabBar/, 'the tab bar wraps on narrow windows');
  const tab = MAIN_QML.slice(MAIN_QML.indexOf('id: portraitsTabCol'), MAIN_QML.indexOf('// ── Your Pioneer tab body'));
  assert.ok(tab.length > 1000);
  assert.ok(!/anchors\.centerIn|horizontalCenter|Qt\.AlignHCenter|AlignCenter/.test(tab), 'nothing centred');
  for (const label of ['"Shuffle"', '"Generate"', '"Replace"', '"Remove"', '"Make a collection from these"']) assert.ok(tab.includes(`label: ${label}`), label);
  assert.match(tab, /busyLabel: "Generating…"/);
  assert.match(tab, /busyLabel: "Replacing…"/);
  const comp = MAIN_QML.slice(MAIN_QML.indexOf('component PortraitCanvas'), MAIN_QML.indexOf('Component.onCompleted: startUp()'));
  assert.match(comp, /fillRect/);
  assert.ok(!/drawImage|createImageData/.test(comp), 'no scaled image: no smoothing');
  assert.match(comp, /smooth: false/);
  // The add form shows where the pictures came from.
  assert.match(MAIN_QML, /visible: root\.portraitNoteShown[\s\S]*text: "From Portraits"/);
});

test('stub modes: the four Portraits screens', () => {
  assert.deepEqual(PortUi.PORTRAIT_STUB_MODES, ['portraits-empty', 'portraits-grid', 'portraits-big', 'portraits-handoff']);
  for (const m of PortUi.PORTRAIT_STUB_MODES) assert.equal(PortUi.isPortraitsStubMode(m), true);
  assert.equal(PortUi.isPortraitsStubMode('add-form'), false);
  assert.equal(ColUi.isCollectionStubMode('portraits-grid'), false);
  // Each mode offers one picture per copy, and Main.qml starts each one.
  for (const m of PortUi.PORTRAIT_STUB_MODES) {
    const bridge = Stub.createStubBridge(m);
    const list = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'collections_list', []));
    assert.equal(list.per_copy.available, true, m);
  }
  const start = MAIN_QML.slice(MAIN_QML.indexOf('PortUi.isPortraitsStubMode(stubMode)'));
  assert.match(start.slice(0, 1200), /portraitSeed = PortUi\.STUB_SEED[\s\S]*generatePortraits\("generate"/);
});
