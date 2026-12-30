// SPDX-License-Identifier: MIT OR Apache-2.0
// Animated pictures and a copy's optional traits (0.8.2): the core's `anim` checked again, the
// frame geometry and timing, the sandbox URL registry, and scene / hat / outfit / picture number
// in the item view, on the cards and in the sort. The pictures are Santa Run Christmas's own
// (stub_anim_pixels.mjs, written by the core); every account and run here is made up.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as PicAnim from '../basecamp/qml/picture_anim.mjs';
import * as ColUi from '../basecamp/qml/collections_ui.mjs';
import * as Ui from '../basecamp/qml/pioneers_ui.mjs';
import * as Stub from '../basecamp/qml/StubModule.mjs';
import { STUB_ANIM_URIS, STUB_ANIM_PIXELS } from '../basecamp/qml/stub_anim_pixels.mjs';
import { loadMain } from './main-qml-harness.mjs';

const MAIN_QML = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
const ANIM_QML = readFileSync(new URL('../basecamp/qml/AnimFrames.qml', import.meta.url), 'utf8');
const GAME = 'dfb2ccd1339fafc10196520a6a6b31a4';
const ask = (bridge, method, args) => bridge.callModule(Ui.CORE_MODULE, method, args);

function sample(over = {}) {
  const a = {
    atlas: 'data:image/png;base64,iVBORw0KGgo=', atlas_width: 200, atlas_height: 200, cols: 5, rows: 5,
    frame_width: 40, frame_height: 40, frames: 24, delays_ms: new Array(24).fill(100),
    source_frames: 24, pixel: 1, loop: 'forever'
  };
  return { anim: { ...a, ...over } };
}

test('anim: the core\'s answer is checked again', () => {
  const a = PicAnim.animFrom(sample(), 'cid://x@thumb');
  assert.equal(a.key, 'cid://x@thumb');
  assert.deepEqual([a.cols, a.rows, a.frameWidth, a.frameHeight, a.frames, a.total], [5, 5, 40, 40, 24, 2400]);
  // No anim, or one that fails a check: null (the still shows).
  assert.equal(PicAnim.animFrom({}, 'k'), null);
  assert.equal(PicAnim.animFrom(null, 'k'), null);
  const bad = [
    { atlas: 'data:image/gif;base64,AA==' }, { atlas: 'image://sandbox-media/1' }, { atlas: 'data:image/png;base64,' },
    { atlas: 'data:image/png;base64,' + 'A'.repeat(PicAnim.ATLAS_MAX_URL_CHARS) },
    { atlas_width: 201 }, { atlas_height: 199 }, { cols: 4, atlas_width: 160 }, { frames: 26 }, { frames: 1, delays_ms: [100] },
    { frames: 49, cols: 7, rows: 7, atlas_width: 280, atlas_height: 280, delays_ms: new Array(49).fill(100) },
    { frame_width: 513, atlas_width: 2565 }, { frame_width: 0 }, { frame_width: 40.5 }, { cols: 103, atlas_width: 4120 },
    { delays_ms: new Array(23).fill(100) }, { delays_ms: 'fast' }, { delays_ms: new Array(23).fill(100).concat([-1]) },
    { delays_ms: new Array(23).fill(100).concat(['x']) }, { cols: 'five' }
  ];
  for (const over of bad) assert.equal(PicAnim.animFrom(sample(over), 'k'), null, JSON.stringify(over).slice(0, 80));
  // Delays: at least 40 ms each (a GIF's 0 or 10 ms plays at 40), at most 10 minutes.
  const d = PicAnim.animFrom(sample({ delays_ms: [0, 10, 39, 40, 41, 100].concat(new Array(17).fill(100), [99999999]) }), 'k');
  assert.deepEqual(d.delays.slice(0, 6), [40, 40, 40, 40, 41, 100]);
  assert.equal(d.delays[23], PicAnim.MAX_DELAY_MS);
});

test('anim: frames loop forever on their own delays', () => {
  const a = PicAnim.animFrom(sample({ delays_ms: [300].concat(new Array(23).fill(100)) }), 'k');
  assert.equal(PicAnim.delayOf(a, 0), 300);
  assert.equal(PicAnim.delayOf(a, 1), 100);
  assert.equal(PicAnim.nextFrame(a, 22), 23);
  assert.equal(PicAnim.nextFrame(a, 23), 0);
  assert.deepEqual(PicAnim.cellOf(a, 0), { col: 0, row: 0 });
  assert.deepEqual(PicAnim.cellOf(a, 7), { col: 2, row: 1 });
  assert.deepEqual(PicAnim.cellOf(a, 23), { col: 3, row: 4 });
  assert.deepEqual(PicAnim.cellOf(a, 24), { col: 0, row: 0 });
  assert.equal(PicAnim.delayOf(null, 0), 1000);
  assert.equal(PicAnim.nextFrame(null, 3), 0);
});

test('anim: a 40 × 40 picture scales by whole steps, a crop fills its tile', () => {
  // Cards: 120 px tiles, cropped: exactly 3×, edge to edge.
  assert.deepEqual(PicAnim.frameLayout(40, 40, 120, 120, true), { scale: 3, dispW: 120, dispH: 120, x: 0, y: 0 });
  // The collection header: 160 px, whole: exactly 4×.
  assert.deepEqual(PicAnim.frameLayout(40, 40, 160, 160, false), { scale: 4, dispW: 160, dispH: 160, x: 0, y: 0 });
  // The item view: 384 px (9×, centred) or 192 when narrow (4×).
  assert.deepEqual(PicAnim.frameLayout(40, 40, 384, 384, false), { scale: 9, dispW: 360, dispH: 360, x: 12, y: 12 });
  assert.deepEqual(PicAnim.frameLayout(40, 40, 192, 192, false), { scale: 4, dispW: 160, dispH: 160, x: 16, y: 16 });
  // Wide in a square tile: cropped at the sides; whole in the item view.
  assert.deepEqual(PicAnim.frameLayout(80, 40, 120, 120, true), { scale: 3, dispW: 240, dispH: 120, x: -60, y: 0 });
  assert.deepEqual(PicAnim.frameLayout(80, 40, 120, 120, false), { scale: 1, dispW: 80, dispH: 40, x: 20, y: 40 });
  // Bigger than the box: ½, ⅓… (whole steps down).
  assert.deepEqual(PicAnim.frameLayout(400, 400, 120, 120, false), { scale: 0.25, dispW: 100, dispH: 100, x: 10, y: 10 });
  // Where the atlas sits to show frame 7 (column 2, row 1) at 3×.
  const a = PicAnim.animFrom(sample(), 'k');
  const lay = PicAnim.frameLayout(40, 40, 120, 120, true);
  assert.deepEqual(PicAnim.atlasPlacement(a, lay, 7), { x: -240, y: -120, width: 600, height: 600 });
  assert.deepEqual(PicAnim.atlasPlacement(null, lay, 0), { x: 0, y: 0, width: 0, height: 0 });
  // The atlas is clipped to the frame's own rectangle: in the item view's 384 px box a 9× frame
  // (360 px, 12 px from each side) never shows the frames beside it; a crop fills the box.
  assert.deepEqual(PicAnim.frameWindow(PicAnim.frameLayout(40, 40, 384, 384, false), 384, 384), { x: 12, y: 12, width: 360, height: 360 });
  assert.deepEqual(PicAnim.frameWindow(lay, 120, 120), { x: 0, y: 0, width: 120, height: 120 });
  assert.deepEqual(PicAnim.frameWindow(PicAnim.frameLayout(80, 40, 120, 120, true), 120, 120), { x: 0, y: 0, width: 120, height: 120 });
  assert.deepEqual(PicAnim.frameWindow(null, 120, 120), { x: 0, y: 0, width: 0, height: 0 });
  // Small stills are pixel art too (drawn sharp); bigger ones stay smooth.
  assert.equal(PicAnim.isSmallPicture(40, 40), true);
  assert.equal(PicAnim.isSmallPicture(128, 64), true);
  assert.equal(PicAnim.isSmallPicture(129, 40), false);
  assert.equal(PicAnim.isSmallPicture(0, 40), false);
  // The item view's box for small pixel art: the largest whole multiple that fits.
  const a40 = { width: 40, height: 40, anim: { frameWidth: 40, frameHeight: 40 } };
  assert.equal(PicAnim.wholeMultipleSide(a40, 480), 480, '12×');
  assert.equal(PicAnim.wholeMultipleSide(a40, 326), 320, '8× when narrow');
  assert.equal(PicAnim.wholeMultipleSide(a40, 39), 0);
  assert.equal(PicAnim.wholeMultipleSide({ width: 64, height: 32 }, 480), 448, 'a small still: by its longest side');
  assert.equal(PicAnim.wholeMultipleSide({ width: 384, height: 384 }, 480), 0, 'a big still keeps its own box');
  assert.equal(PicAnim.wholeMultipleSide({ width: 400, height: 400, anim: { frameWidth: 160, frameHeight: 160 } }, 480), 480);
  assert.equal(PicAnim.wholeMultipleSide(null, 480), 0);
});

test('anim: only a URL Basecamp\'s SandboxImages gave reaches the Image', () => {
  const data = 'data:image/png;base64,iVBORw0KGgo=';
  const freed = [];
  const basecamp = { sourceFor: () => 'image://sandbox-media/86c05f691606a2dc00000076', release: (u) => freed.push(u) };
  assert.equal(PicAnim.sandboxApi(null, basecamp), basecamp);
  assert.equal(PicAnim.sandboxApi(null, undefined), null);
  assert.equal(PicAnim.sandboxApi(null, { sourceFor: () => '' }), null, 'no release: not the sandbox');
  assert.equal(PicAnim.sandboxSource(basecamp, data, false), 'image://sandbox-media/86c05f691606a2dc00000076');
  // Anything else Basecamp might answer, or a refusal: "" (the still shows).
  for (const answer of ['', 'data:image/png;base64,AA==', 'file:///etc/passwd', 'https://example.com/a.png', 'qrc:/x.png', null]) {
    assert.equal(PicAnim.sandboxSource({ sourceFor: () => answer, release() {} }, data, false), '', String(answer));
  }
  assert.equal(PicAnim.sandboxSource({ sourceFor: () => { throw new Error('refused'); }, release() {} }, data, false), '');
  assert.equal(PicAnim.sandboxSource(basecamp, 'data:image/gif;base64,AA==', false), '');
  // The plain-qml stand-in: its URL is the atlas itself, only in a preview.
  const stand = { sourceFor: (u) => u, release() {} };
  assert.equal(PicAnim.sandboxSource(stand, data, true), data);
  assert.equal(PicAnim.sandboxSource(stand, data, false), '');
  // Counted per box: asked once, freed when the last box lets go.
  const reg = PicAnim.createRegistry();
  let asked = 0;
  const make = () => { asked += 1; return 'image://sandbox-media/1'; };
  assert.equal(PicAnim.retain(reg, 'a', make), 'image://sandbox-media/1');
  assert.equal(PicAnim.retain(reg, 'a', make), 'image://sandbox-media/1');
  assert.equal(asked, 1);
  assert.equal(PicAnim.release(reg, 'a', (u) => freed.push(u)), false);
  assert.equal(PicAnim.release(reg, 'a', (u) => freed.push(u)), true);
  assert.deepEqual(freed, ['image://sandbox-media/1']);
  assert.equal(PicAnim.release(reg, 'a', (u) => freed.push(u)), false, 'released twice: nothing');
  assert.equal(PicAnim.retain(reg, 'b', () => ''), '', 'no URL: nothing held');
  assert.equal(reg.size, 0);
});

test('anim: Santa Run Christmas\'s pictures as the core answers them', () => {
  assert.equal(STUB_ANIM_URIS.length, 5);
  for (const uri of STUB_ANIM_URIS) {
    const v = STUB_ANIM_PIXELS[uri];
    assert.equal(v.uri, uri);
    assert.equal(v.mime, 'image/gif');
    const a = PicAnim.animFrom(v, uri + '@thumb');
    assert.ok(a, uri);
    // True size: 40 × 40, the still its first frame; 24 frames of 100 ms (identical neighbours
    // joined, their time kept).
    assert.deepEqual([a.frameWidth, a.frameHeight, v.width, v.height], [40, 40, 40, 40]);
    assert.ok(a.frames >= 2 && a.frames <= 24, String(a.frames));
    assert.equal(a.total, 2400);
    assert.equal(v.anim.source_frames, 24);
    assert.equal(v.anim.loop, 'forever');
    assert.ok(a.dataUrl.length < 40000, String(a.dataUrl.length));
    assert.equal(Buffer.from(v.rgba_b64, 'base64').length, 40 * 40 * 4);
  }
  // The app's own checks agree: the main keeps the anim beside the still.
  const h = loadMain({ stubMode: '' });
  h.main.recordCidArt(STUB_ANIM_URIS[0], STUB_ANIM_PIXELS[STUB_ANIM_URIS[0]]);
  const rec = h.main.cidArtCache[STUB_ANIM_URIS[0]];
  assert.equal(rec.anim.key, STUB_ANIM_URIS[0] + '@thumb');
  assert.equal(rec.width, 40);
  // A still: no anim.
  const still = { ...STUB_ANIM_PIXELS[STUB_ANIM_URIS[1]] };
  delete still.anim;
  h.main.recordCidArt('cid://still', still);
  assert.equal(h.main.cidArtCache['cid://still'].anim, null);
});

test('anim: the boxes hold an atlas only through SandboxImages, and free it', () => {
  const freed = [];
  const sandbox = { n: 0, sourceFor() { this.n += 1; return 'image://sandbox-media/' + this.n; }, release: (u) => freed.push(u) };
  const h = loadMain({ stubMode: '', SandboxImages: sandbox });
  const m = h.main;
  m.recordCidArt(STUB_ANIM_URIS[0], STUB_ANIM_PIXELS[STUB_ANIM_URIS[0]]);
  const anim = m.cidArtCache[STUB_ANIM_URIS[0]].anim;
  assert.equal(m.retainPicAtlas(anim), 'image://sandbox-media/1');
  assert.equal(m.retainPicAtlas(anim), 'image://sandbox-media/1', 'a second box: the same URL');
  m.releasePicAtlas(anim);
  assert.deepEqual(freed, []);
  m.releasePicAtlas(anim);
  assert.deepEqual(freed, ['image://sandbox-media/1']);
  // No SandboxImages (an older Basecamp): no URL, the still shows.
  const old = loadMain({ stubMode: '' }).main;
  assert.equal(old.retainPicAtlas(anim), '');
  // A preview (stubMode): the stand-in gives the atlas itself.
  const preview = loadMain({ stubMode: 'copies-grid-anim' }).main;
  assert.equal(preview.retainPicAtlas(anim), anim.dataUrl);
  // The window: shown unless Basecamp hides it (another app open) or it is minimised.
  assert.equal(m.picWindowShown, true);
  assert.equal(loadMain({ Window: { visibility: 0 } }).main.picWindowShown, false);
  assert.equal(loadMain({ Window: { visibility: 3 } }).main.picWindowShown, false);
  assert.equal(loadMain({ Window: { visibility: 2 } }).main.picWindowShown, true);
});

test('anim: the picture boxes in Main.qml', () => {
  const thumb = MAIN_QML.slice(MAIN_QML.indexOf('component ColThumbCanvas'), MAIN_QML.indexOf('component PortraitCanvas'));
  // Frames move only while the box is on screen and the window shows; held while near.
  assert.ok(thumb.includes('running: thumbBox.screenLevel === 2 && root.picWindowShown'));
  assert.ok(thumb.includes('var want = anim !== null && screenLevel > 0 ? anim : null'));
  assert.ok(thumb.includes('Component.onDestruction: if (heldAnim !== null) root.releasePicAtlas(heldAnim)'));
  // The still shows until the frames are in.
  assert.ok(thumb.includes('visible: thumbBox.showsImage && !thumbFrames.ready'));
  // Edge to edge with round corners: no inner margin, the card's colour over the corners.
  assert.ok(thumb.includes('anchors.margins: thumbBox.toEdges ? 0 : 2'));
  assert.ok(thumb.includes('border.color: thumbBox.cornerColor'));
  // The square cards crop; the header is whole to its edges; the item view is whole, inside.
  const uses = MAIN_QML.match(/ColThumbCanvas \{[\s\S]*?\n\s+\}/g);
  const crops = uses.filter((u) => /\bcrop: true/.test(u));
  assert.equal(crops.length, 3, 'Your copies, the collection view\'s cards, the collections list');
  for (const u of crops) {
    assert.match(u, /side: 120/);
    assert.match(u, /cornerColor: (viewCard|heldCard|colCard)\.color/);
  }
  // The collection view's header, and the claim sheet for an NFT made from a prompt (0.10.2).
  assert.equal(uses.filter((u) => /\bedge: true/.test(u)).length, 2);
  const item = uses.find((u) => u.includes('side: copyViewCol.pictureSide'));
  assert.ok(!/\bcrop:|\bedge:/.test(item), 'the item view shows the whole picture');
  // Scrolling rechecks the boxes at most every 150 ms, not on every pixel.
  assert.ok(MAIN_QML.includes('onContentYChanged: root.picViewMoved()'));
  assert.ok(/id: picViewTimer\n\s+interval: 150/.test(MAIN_QML));
  // Never smoothed, never mipmapped; the atlas at its own size.
  assert.ok(ANIM_QML.includes('smooth: false') && ANIM_QML.includes('mipmap: false'));
  assert.ok(ANIM_QML.includes('sourceSize: animBox.anim !== null ? Qt.size(animBox.anim.atlasWidth, animBox.anim.atlasHeight)'));
  assert.ok(ANIM_QML.includes('running: animBox.playing'));
  assert.ok(ANIM_QML.includes('x: animBox.placement.x - animBox.frameRect.x'));
  assert.ok(ANIM_QML.includes('interval: PicAnim.delayOf(animBox.anim, animBox.frame)'));
});

test('traits: scene, hat, outfit and the picture number, only when given', () => {
  const t = ColUi.noteTraits({ scene: "Santa's Workshop", hat: 'Blue', outfit: 'Blue', no: '2' });
  assert.deepEqual(t.map((x) => [x.label, x.value]), [['Scene', "Santa's Workshop"], ['Hat', 'Blue'], ['Outfit', 'Blue'], ['Picture', 'No. 2']]);
  assert.equal(ColUi.traitCardLine(t), "Santa's Workshop · Hat Blue · Outfit Blue");
  // The core's "" for a trait a copy doesn't give, or no field at all: nothing.
  assert.deepEqual(ColUi.noteTraits({ scene: '', hat: '', outfit: '', no: '' }), []);
  assert.deepEqual(ColUi.noteTraits({}), []);
  assert.deepEqual(ColUi.noteTraits(null), []);
  assert.equal(ColUi.traitCardLine([]), '');
  // Hostile text: control and direction characters go, cut at 48 characters (never half a
  // character), markup stays plain text.
  assert.equal(ColUi.noteTraits({ scene: 'Ice‮ Cave\u0007\n' })[0].value, 'Ice Cave');
  assert.equal(ColUi.noteTraits({ hat: '<b>Gold</b>' })[0].value, '<b>Gold</b>');
  const long = ColUi.noteTraits({ scene: 'x'.repeat(500) })[0].value;
  assert.equal(long.length, 48);
  const emoji = ColUi.noteTraits({ scene: 'a' + '😀'.repeat(60) })[0].value;
  assert.equal([...emoji].length, 48);
  assert.ok(!/[\ud800-\udbff]$/.test(emoji), 'no half character at the end');
  for (const bad of [7, ['Ice'], { a: 1 }, true, '   ', '‮‏']) {
    assert.deepEqual(ColUi.noteTraits({ scene: bad }), [], JSON.stringify(bad));
  }
  // The picture number: a whole number from 1 to 100,000.
  for (const [v, want] of [['1', 'No. 1'], ['1111', 'No. 1111'], [42, 'No. 42'], ['100000', 'No. 100000']]) {
    assert.equal(ColUi.noteTraits({ no: v })[0].value, want);
  }
  for (const bad of ['0', '-1', '100001', '1.5', '42abc', ' 42', '0042', 1.5, true, null, '1e3']) {
    assert.deepEqual(ColUi.noteTraits({ no: bad }), [], String(bad));
  }
  // Only the table's traits; the table is the one list to add to.
  assert.deepEqual(ColUi.NOTE_TRAITS.map((x) => x.key), ['scene', 'hat', 'outfit', 'no']);
  assert.deepEqual(ColUi.noteTraits({ hair: 'Long', Scene: 'Up' }), []);
});

test('traits: the item view, the cards and the sort', () => {
  const bridge = Stub.createStubBridge('copy-view-anim');
  const state = JSON.parse(ask(bridge, 'collections_state', []));
  const cmp = state.copies.find((c) => c.completion);
  const v = ColUi.copyView(cmp);
  assert.deepEqual(v.values, [
    { label: 'Character', value: 'Polo' },
    { label: 'Scene', value: "Santa's Workshop" },
    { label: 'Hat', value: 'Blue' },
    { label: 'Outfit', value: 'Blue' },
    { label: 'Picture', value: 'No. 2' },
    { label: 'Score', value: '9,840' },
    { label: 'Time', value: '8:41.62' },
    { label: 'Lives lost', value: '1' }
  ]);
  assert.equal(v.picture, STUB_ANIM_URIS[1]);
  // The referee's list: copy #5 is an older copy with no traits.
  const res = JSON.parse(ask(bridge, 'finisher', ['copies', JSON.stringify({ game_id: GAME })]));
  const list = ColUi.printedCopiesFrom(res, GAME, res.collection);
  assert.equal(list.state, 'ok');
  assert.equal(list.copies.length, 5);
  const cards = ColUi.printedCopyCards(list.copies, 'number', state.copies, 99);
  assert.deepEqual(cards.map((c) => c.traitLine), [
    'Christmas Village · Hat Red · Outfit Pink', 'Moonless Night · Hat Red · Outfit Purple',
    'Pine Forest · Hat Pink · Outfit Midnight', "Santa's Workshop · Hat Blue · Outfit Blue", ''
  ]);
  // Your own copies' cards and the per-copy cards have the line too ("" for none).
  const own = ColUi.ownCopyCards(state.copies, cmp.config);
  assert.equal(own[0].traitLine, "Santa's Workshop · Hat Blue · Outfit Blue");
  assert.equal(ColUi.perCopyCards({ uri: 'cid://zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9RLDMspf56r2zK3nN5', config: 'x', minted: 1 }, 2, [], 2)[0].traitLine, '');
  // The Your copies grid: the same line under the title, above the score, "…" after two lines.
  assert.equal(ColUi.completionTraitLine(cmp), "Santa's Workshop · Hat Blue · Outfit Blue");
  assert.equal(ColUi.completionTraitLine({ name: 'x' }), '');
  assert.equal(ColUi.completionTraitLine(null), '');
  const older = JSON.parse(JSON.stringify(cmp));
  for (const k of ['scene', 'hat', 'outfit', 'no']) delete older.completion[k];
  assert.ok(ColUi.completionShortLine(older) !== '', 'an older copy keeps its score line');
  assert.equal(ColUi.completionTraitLine(older), '', 'and shows no trait line');
  const held = MAIN_QML.slice(MAIN_QML.indexOf('id: heldCard'), MAIN_QML.indexOf('id: heldCardArea'));
  assert.ok(held.includes('readonly property string traitLine: ColUi.completionTraitLine(modelData)'));
  const iTitle = held.indexOf('text: ColUi.copyTitle(modelData)');
  const iTrait = held.indexOf('text: heldCard.traitLine');
  const iRun = held.indexOf('text: heldCard.gameLine');
  assert.ok(iTitle > 0 && iTitle < iTrait && iTrait < iRun, 'title, then traits, then score');
  const traitText = held.slice(held.lastIndexOf('Text {', iTrait), held.indexOf('}', iTrait));
  for (const want of ['textFormat: Text.PlainText', 'visible: heldCard.traitLine !== ""', 'maximumLineCount: 2', 'elide: Text.ElideRight']) {
    assert.ok(traitText.includes(want), want);
  }
  // Sort by scene, A to Z, copies with none last; offered only when a copy gives a scene.
  assert.deepEqual(ColUi.sortedCopies(list.copies, 'scene').map((c) => c.number), [1, 2, 3, 4, 5]);
  assert.deepEqual(ColUi.copySortsFor(list.copies), ['score', 'time', 'number', 'scene']);
  const plain = ColUi.printedCopiesFrom(JSON.parse(ask(Stub.createStubBridge('collection-view-completion'), 'finisher',
    ['copies', JSON.stringify({ game_id: GAME })])), GAME, res.collection);
  assert.deepEqual(ColUi.copySortsFor(plain.copies), ['score', 'time', 'number']);
  assert.deepEqual(ColUi.copySortsFor(null), ['score', 'time', 'number']);
  const reversed = list.copies.slice().reverse();
  assert.deepEqual(ColUi.sortedCopies(reversed, 'scene').map((c) => c.number), [1, 2, 3, 4, 5]);
  // The card line is plain text in Main.qml.
  const card = MAIN_QML.slice(MAIN_QML.indexOf('component ViewCopyCard'), MAIN_QML.indexOf('component ColThumbCanvas'));
  assert.ok(card.includes('text: viewCard.card ? String(viewCard.card.traitLine || "") : ""'));
  assert.equal((card.match(/textFormat: Text\.PlainText/g) || []).length, (card.match(/^\s+Text \{$/gm) || []).length);
  assert.ok(MAIN_QML.includes('model: ColUi.copySortsFor(root.colViewListHere ? root.colViewListHere.copies : [])'));
});

test('traits: the animated stub screens open as a press would', () => {
  for (const mode of ['copies-grid-anim', 'copy-view-anim', 'collection-view-anim']) {
    assert.ok(ColUi.isViewStubMode(mode), mode);
  }
  assert.equal(Stub.stubViewHolding('copy-view-anim') !== '', true);
  assert.equal(Stub.stubViewConfig('collection-view-anim') !== '', true);
  // The Completion collection's own picture animates in those screens (the list tile, the header).
  const list = JSON.parse(ask(Stub.createStubBridge('collection-view-anim'), 'collections_list', []));
  assert.equal(list.collections.find((c) => c.name === 'Santa Run Completion').uri, STUB_ANIM_URIS[0]);
  const plain = JSON.parse(ask(Stub.createStubBridge('collection-view-completion'), 'collections_list', []));
  assert.notEqual(plain.collections.find((c) => c.name === 'Santa Run Completion').uri, STUB_ANIM_URIS[0]);
  const px = JSON.parse(ask(Stub.createStubBridge('copy-view-anim'), 'cid_pixels', [STUB_ANIM_URIS[1], '512']));
  assert.equal(px.ok, true);
  assert.ok(px.value.anim);
});
