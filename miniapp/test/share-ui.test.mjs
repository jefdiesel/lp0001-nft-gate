// SPDX-License-Identifier: MIT OR Apache-2.0
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import * as ShareUi from '../basecamp/qml/share_ui.mjs';
import * as MintUi from '../basecamp/qml/mint_ui.mjs';
import { loadMain } from './main-qml-harness.mjs';

const SKULLS = '9qoqdqgy1PZvEzo5kCmN5yAJb3nLoKoAQdnoYTHTGWkp';

test('0.12.1: what is said about a piece', () => {
  assert.equal(ShareUi.shareText('Skulls #940', 940, 1111, SKULLS), 'I got Skulls #940 of 1,111, on Logos. https://nameswallet.app/skulls/');
  assert.equal(ShareUi.shareText('Bone King', 940, 1111, 'other'), 'I got Bone King, 940 of 1,111, on Logos.');
  assert.equal(ShareUi.shareText('Skulls #1940', 940, 1111, ''), 'I got Skulls #1940, 940 of 1,111, on Logos.');
  assert.equal(ShareUi.shareText('Orbit #3', 3, 0, ''), 'I got Orbit #3, on Logos.');
  // The core takes 400 characters without control characters, whatever the maker called it.
  const hostile = ShareUi.shareText('a\n\u0000b'.repeat(400), 1000000, 1000000, SKULLS);
  assert.ok(hostile.length <= 400 && !/[\u0000-\u001f]/.test(hostile), hostile);
  assert.equal(ShareUi.homeOf('constructor'), '');
});

test('0.12.1: which copies have a picture file', () => {
  const c = { config: 'Cfg', name: 'Skulls', random: true, row: 939, copy_number: 2, holding: 'Public/H' };
  assert.deepEqual(ShareUi.shareOf(c, 'Skulls #940', 1111), { config: 'Cfg', row: '939', name: 'Skulls #940', n: 940, copies: 1111, picture: true, holding: 'H' });
  assert.equal(ShareUi.shareOf({ ...c, row: 0 }, 'Skulls #1', 1111).row, '0');
  assert.equal(ShareUi.shareOf({ ...c, row: null }, 'Skulls', 1111), null);
  assert.equal(ShareUi.shareOf(null, '', 0), null);
  const e = { config: 'Cfg', name: 'Orbit', copy_number: 3 };
  assert.deepEqual(ShareUi.shareOf(e, 'Orbit · #3', 50), { config: 'Cfg', row: '2', name: 'Orbit #3', n: 3, copies: 50, picture: true });
  for (const own of [{ prompt: 'x' }, { completion: {} }, { copy_number: 0 }]) assert.equal(ShareUi.shareOf({ ...e, ...own }, '', 50).picture, false);
});

test('0.12.1: a picture goes to Somewhere in parts Basecamp passes on', () => {
  const b64 = (n) => Buffer.alloc(n, 7).toString('base64');
  for (const n of [1, 2, 3, 45000, 45001, ShareUi.PICTURE_MAX_BYTES]) {
    const parts = ShareUi.pictureParts(b64(n));
    assert.equal(parts.join(''), b64(n));
    assert.ok(parts.every((p) => p.length > 0 && p.length <= 60000));
  }
  for (const bad of [b64(ShareUi.PICTURE_MAX_BYTES + 1), '', null, undefined, 5]) assert.equal(ShareUi.pictureParts(bad), null);
  assert.equal(ShareUi.PICTURE_MAX_BYTES, 307200);
});

test('0.12.1: ok from Somewhere never reads as posted', () => {
  assert.equal(ShareUi.somewhereWords({ ok: true }).words, 'Somewhere is open. If you had already started a post there, finish it and share again.');
  for (const r of [{ ok: false, error: 'unavailable' }, { ok: false, error: 'not_declared' }, null, 'x', '{']) assert.equal(ShareUi.somewhereWords(r).words, 'Update Somewhere to share there.');
  assert.match(ShareUi.somewhereWords({ ok: false, error: 'cancelled' }).words, /Nothing was shared/);
  assert.match(ShareUi.somewhereWords({ ok: false, error: 'failed' }).words, /couldn't take it/);
  const meta = JSON.parse(readFileSync(new URL('../basecamp/metadata.json', import.meta.url)));
  assert.ok(meta.uses.some((u) => u.intent === ShareUi.SOMEWHERE));
});

test('0.12.1: an app goes by its name, not its id', () => {
  assert.equal(MintUi.appLabel('skulls', 'Skulls'), 'Skulls');
  assert.equal(MintUi.appLabel('skulls', ''), 'Skulls');
  assert.equal(MintUi.appLabel('pixel_cats_ui', 'Pixel Cats!'), 'Pixel Cats!');
  assert.equal(MintUi.appLabel('gallery', 'Skulls'), 'Gallery');
  assert.equal(MintUi.appLabel('zombies_ui', 'x'), 'Zombies');
  assert.equal(MintUi.appLabel('', 'x'), '');
});

test('0.12.1: no answer to another app has a null in it, at any depth', () => {
  const p = { version: '1', config: 'Cfg', prompt: '' };
  const landed = { ok: true, state: 'landed', message: 'm', config: 'Cfg', holding: 'H', number: 7, row: null, piece: null, tx: 't' };
  const answers = [landed, { ...landed, row: 0, piece: 'Skulls #1' }, { ok: false, state: 'failed', n: NaN, a: [1, null, { b: undefined, c: null, d: [] }] }];
  for (const state of ['cancelled', 'refused', 'taken', 'working', 'landed']) for (const prompt of ['', 'pink']) answers.push(MintUi.answer(state === 'working', state, 'm', { ...p, prompt }));
  const m = loadMain().main;
  const sent = [];
  m.stubMode = '';
  m.logos = { respond: (id, ok, data, error) => sent.push({ id, ok, data, error }) };
  for (const a of answers) {
    m.respondTo('r', a);
    m.respondIntent('r', a);
    for (const s of sent.splice(0)) {
      assert.equal(s.ok, true);
      assert.equal(s.data.state, a.state);
      assert.equal(s.data.ok, a.ok);
      assert.doesNotMatch(JSON.stringify(s.data), /null/);
    }
  }
  assert.equal('row' in MintUi.sendable(landed), false);
  assert.equal(MintUi.sendable({ ...landed, row: 0 }).row, 0);
  // Nothing else in Main.qml answers an app.
  const main = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.equal(main.match(/\.respond\(/g).length, 1);
});
