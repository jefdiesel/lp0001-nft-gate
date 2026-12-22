// SPDX-License-Identifier: MIT OR Apache-2.0
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as ColUi from '../basecamp/qml/collections_ui.mjs';
import * as Stub from '../basecamp/qml/StubModule.mjs';
import * as Ui from '../basecamp/qml/pioneers_ui.mjs';

test('Collections name validation: UTF-8 byte counts, 64-byte limit, and hostile names', () => {
  assert.equal(ColUi.validateCollectionName('').ok, false);
  assert.equal(ColUi.validateCollectionName('   ').ok, false);

  const ascii = ColUi.validateCollectionName('Orbit Postcards');
  assert.equal(ascii.ok, true);
  assert.equal(ascii.bytes, 15);
  assert.equal(ascii.maxBytes, 64);

  // Exact 64 UTF-8 bytes with multi-byte characters (16 * 4-byte emoji = 64 bytes).
  const emoji64 = '🚀'.repeat(16);
  const eOk = ColUi.validateCollectionName(emoji64);
  assert.equal(eOk.ok, true);
  assert.equal(eOk.bytes, 64);

  // 65 bytes rejected.
  const eOver = ColUi.validateCollectionName(emoji64 + 'a');
  assert.equal(eOver.ok, false);
  assert.equal(eOver.bytes, 65);
  assert.match(eOver.error, /65 bytes/);

  // Control characters & newlines rejected.
  assert.equal(ColUi.validateCollectionName('Line1\nLine2').ok, false);
  assert.equal(ColUi.validateCollectionName('Bad\tName').ok, false);
  assert.equal(ColUi.validateCollectionName('Zero\x00Byte').ok, false);

  // Hostile markup is plain text (no control chars -> valid as plain text; rendered via Text.PlainText).
  const hostile = '<a href="https://evil.test">Click</a>';
  assert.equal(ColUi.validateCollectionName(hostile).ok, true);
  assert.equal(ColUi.cleanText('Bad\n<script>\x07Name', 64), 'Bad <script> Name');
});

test('Collections copies validation: 1..11,111 and supply = copies + 1', () => {
  assert.equal(ColUi.validateCopies('').ok, false);
  assert.equal(ColUi.validateCopies('0').ok, false);
  assert.equal(ColUi.validateCopies('-5').ok, false);
  assert.equal(ColUi.validateCopies('1.5').ok, false);
  assert.equal(ColUi.validateCopies('11112').ok, false);
  assert.equal(ColUi.validateCopies('abc').ok, false);

  const one = ColUi.validateCopies('1');
  assert.equal(one.ok, true);
  assert.equal(one.copies, 1);
  assert.equal(one.supply, 2);

  const max = ColUi.validateCopies('11111');
  assert.equal(max.ok, true);
  assert.equal(max.copies, 11111);
  assert.equal(max.supply, 11112);
});

test('Collections CID input, file dialog path, and Add form validation', () => {
  assert.equal(ColUi.validateCidInput('').ok, false);
  assert.equal(ColUi.validateCidInput('https://example.com/a.png').ok, false);
  assert.equal(ColUi.validateCidInput('cid://zbad space').ok, false);
  const okCid = ColUi.validateCidInput('zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw');
  assert.equal(okCid.ok, true);
  assert.equal(okCid.uri, 'cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw');
  assert.equal(okCid.name, '');

  // Fast base64 decoder: typed array, exact bytes, padding, stops at junk.
  const raw = Uint8Array.from({ length: 1000 }, (_, i) => (i * 37 + 11) & 255);
  for (const n of [0, 1, 2, 3, 999, 1000]) {
    const b64 = Buffer.from(raw.subarray(0, n)).toString('base64');
    const got = ColUi.base64ToBytes(b64);
    assert.equal(got.length, n);
    assert.deepEqual(Array.from(got), Array.from(raw.subarray(0, n)));
  }
  assert.deepEqual(Array.from(ColUi.base64ToBytes('AQID\nBA==')), [1, 2, 3, 4]);
  assert.equal(ColUi.base64ToBytes('').length, 0);
  assert.equal(ColUi.THUMB_SIDE, 160);
  assert.equal(ColUi.BIG_SIDE, 512);
  assert.equal(ColUi.MAX_STORED_BYTES, 1024 * 1024);
  assert.equal(ColUi.MAX_SOURCE_SIDE, 2048);

  // LNS names: bare lowercase, @name, lns:name. A mixed-case base58 cid is never a name.
  for (const [input, name] of [['jimoneer', 'jimoneer'], ['@jimoneer', 'jimoneer'], ['lns:jimoneer', 'jimoneer'], ['LNS:JimOneer', 'jimoneer'], ['@Pioneer0010', 'pioneer0010'], ['  alice-b ', 'alice-b']]) {
    const r = ColUi.validateCidInput(input);
    assert.equal(r.ok, true, input);
    assert.equal(r.name, name, input);
    assert.equal(r.uri, '', input);
  }
  assert.equal(ColUi.validateCidInput('zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw').name, '');
  assert.equal(ColUi.validateCidInput('cid://jimoneer').name, '');
  assert.equal(ColUi.validateCidInput('@bad--name').ok, false);
  assert.equal(ColUi.validateCidInput('lns:-x').ok, false);
  assert.equal(ColUi.validateCidInput('@' + 'a'.repeat(33)).ok, false);
  // A typed name must be checked (resolved to its cid) before Add.
  const unresolved = ColUi.validateAddForm({ name: 'Art', copies: '3', pictureMode: 'cid', pastedCid: 'jimoneer', cidVerified: true });
  assert.equal(unresolved.ok, false);

  assert.equal(ColUi.dialogPath('file:///tmp/my%20pic.png'), '/tmp/my pic.png');
  assert.equal(ColUi.dialogPath('file://localhost/tmp/a.png'), '/tmp/a.png');

  const badFileForm = ColUi.validateAddForm({
    name: 'Test',
    copies: '5',
    pictureMode: 'file',
    picturePath: '',
    pictureReady: false,
  });
  assert.equal(badFileForm.ok, false);

  const okFileForm = ColUi.validateAddForm({
    name: 'Test',
    copies: '5',
    pictureMode: 'file',
    picturePath: '/tmp/a.png',
    pictureReady: true,
  });
  assert.equal(okFileForm.ok, true);

  const unverifiedCidForm = ColUi.validateAddForm({
    name: 'Test',
    copies: '5',
    pictureMode: 'cid',
    pastedCid: okCid.uri,
    cidVerified: false,
  });
  assert.equal(unverifiedCidForm.ok, false);

  const okCidForm = ColUi.validateAddForm({
    name: 'Test',
    copies: '5',
    pictureMode: 'cid',
    pastedCid: okCid.uri,
    cidVerified: true,
  });
  assert.equal(okCidForm.ok, true);
});

test('mergeCollectionsList drops bad/duplicate entries, caps at 200, and annotates yours/held/sold-out', () => {
  const own = 'BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH';
  const other = '4dpBX5AUouGXvRheG2bDmuMNDMiVsLwXh1tenYbVS4BH';
  const cfg1 = '6zUL7Z7LoFk6cNXqVHY25pVrDzazwx5ugrSUFJU2CdoS';
  const cfg2 = '8pen1bv4Fbw6rQGmh87iV9hHJmbWWWLJr4qPfZ9iz6yN';
  const cfg3 = '6QbJ6jGm17VoN86f6BuNfBsGvJ8gC6P7ajwxasUJ2gZd';

  const raw = [
    null,
    { config: 'bad!', creator: own, name: 'Bad', copies: 5, minted: 0 },
    { config: cfg1, creator: own, name: '', copies: 5, minted: 0 },
    { config: cfg1, creator: own, name: 'Zero copies', copies: 0, minted: 0 },
    { config: cfg1, creator: own, name: 'Mine', uri: 'cid://zabc', copies: 10, minted: 2 },
    { config: cfg1, creator: own, name: 'Dup', uri: 'cid://zabc', copies: 10, minted: 2 },
    { config: cfg2, creator: other, name: 'Claimed One', uri: 'cid://zabc', copies: 5, minted: 1 },
    { config: cfg3, creator: other, name: 'Sold Out', uri: 'cid://zabc', copies: 3, minted: 3 },
  ];
  const held = [
    { config: cfg2, holding: 'FtmNjUkTMD35UFqKpiCgqU1HspNJFGupGgzTUwU6WSpY', copy_number: 1 },
  ];

  const merged = ColUi.mergeCollectionsList(raw, held, own);
  assert.equal(merged.items.length, 3);
  assert.equal(merged.dropped, 5);
  assert.equal(merged.items[0].isYours, true);
  assert.equal(merged.items[0].heldCopy, null);
  assert.equal(merged.items[0].soldOut, false);
  assert.equal(merged.items[1].isYours, false);
  assert.equal(merged.items[1].heldCopyNumber, 1);
  const unknownNumber = ColUi.mergeCollectionsList(raw, [{ ...held[0], copy_number: 0 }], own);
  assert.equal(unknownNumber.items[1].heldCopyNumber, 0);
  assert.notEqual(unknownNumber.items[1].heldCopy, null);
  assert.equal(merged.items[2].soldOut, true);
  assert.ok(merged.items[2].copiesLine.includes('All copies are taken.'));

  // Cap at 200 entries even if 220 valid entries are supplied.
  const many = [];
  const alphabet = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
  for (let i = 0; i < 220; i++) {
    const suffix = alphabet[Math.floor(i / 58)] + alphabet[i % 58];
    const id = '6zUL7Z7LoFk6cNXqVHY25pVrDzazwx5ugrSUFJU2Cd' + suffix;
    many.push({ config: id, creator: other, name: `Col ${i}`, uri: 'cid://zabc', copies: 2, minted: 0 });
  }
  const capped = ColUi.mergeCollectionsList(many, [], own);
  assert.equal(capped.items.length, 200);
  assert.equal(capped.dropped, 20);
});

test('Status lines, creator formatting, and resumable create summaries', () => {
  assert.equal(ColUi.claimStatusLine('faucet', 'Orbit', 0, ''), 'Asking the faucet…');
  assert.equal(ColUi.claimStatusLine('waiting', 'Orbit', 0, ''), 'Waiting for the test LEZ…');
  assert.equal(ColUi.claimStatusLine('claiming', 'Orbit', 0, ''), 'Claiming…');
  assert.equal(ColUi.claimStatusLine('done', 'Orbit', 3, ''), 'You hold copy #3 of Orbit.');
  assert.equal(ColUi.claimStatusLine('done', 'Orbit', 0, ''), 'You hold a copy of Orbit.');
  assert.equal(ColUi.claimStatusLine('failed', 'Orbit', 0, 'Enter the room first.'), 'Enter the room first.');

  assert.equal(ColUi.addStatusLine('faucet', 'Orbit', ''), 'Asking the faucet…');
  assert.equal(ColUi.addStatusLine('upload', 'Orbit', ''), 'Storing the picture…');
  assert.equal(ColUi.addStatusLine('init', 'Orbit', ''), 'Creating the collection…');
  assert.equal(ColUi.addStatusLine('list', 'Orbit', ''), 'Listing it…');
  assert.equal(ColUi.addStatusLine('done', 'Orbit', ''), 'Orbit is now listed.');

  assert.match(ColUi.resumeCreateSummary({ name: 'Orbit', step: 'upload' }), /storing the picture/i);
  assert.match(ColUi.resumeCreateSummary({ name: 'Orbit', step: 'init' }), /creating the collection/i);
  assert.match(ColUi.resumeCreateSummary({ name: 'Orbit', step: 'list' }), /listing it/i);

  const addr = '4dpBX5AUouGXvRheG2bDmuMNDMiVsLwXh1tenYbVS4BH';
  assert.equal(ColUi.formatCreator(addr, { [addr]: 'alice' }), 'alice');
  assert.equal(ColUi.formatCreator(addr, {}), '4dpBX5…S4BH');
});

test('StubModule supports all 9 Collections render states and interactive create/claim jobs', () => {
  assert.equal(ColUi.COLLECTION_STUB_MODES.length, 9);
  for (const mode of ColUi.COLLECTION_STUB_MODES) {
    assert.equal(ColUi.isCollectionStubMode(mode), true, mode);
    const bridge = Stub.createStubBridge(mode);
    const st = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'status', []));
    assert.equal(st.ok, true);
    assert.equal(st.version, '0.4.3');

    const list = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'collections_list', []));
    assert.equal(list.ok, true, `collections_list in ${mode}`);

    const colSt = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'collections_state', []));
    assert.equal(colSt.ok, true, `collections_state in ${mode}`);

    const px = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'cid_pixels', ['cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw', '128']));
    assert.equal(px.ok, true, `cid_pixels in ${mode}`);
    assert.ok(px.value.width <= 128 && px.value.height <= 128);

    if (mode === 'collections-not-entered') {
      assert.equal(st.room.entered, false);
      assert.equal(list.collections.length, 3);
    } else if (mode === 'collections-empty') {
      assert.equal(st.room.entered, true);
      assert.equal(list.collections.length, 0);
    } else if (mode === 'collections-list-3') {
      assert.equal(st.room.entered, true);
      assert.equal(list.collections.length, 3);
      const merged = ColUi.mergeCollectionsList(list.collections, colSt.copies, st.accounts.public);
      assert.equal(merged.items.some((x) => x.isYours), true);
      assert.equal(merged.items.some((x) => x.heldCopy !== null), true);
      assert.equal(merged.items.some((x) => x.soldOut), true);
    } else if (mode === 'add-pending') {
      assert.ok(colSt.pending_create);
      assert.equal(colSt.pending_create.step, 'upload');
    } else if (mode === 'add-done') {
      assert.equal(list.collections.length, 4);
    } else if (mode === 'collections-claimed') {
      assert.equal(colSt.copies.length, 2);
    }
  }

  // Interactive claim on collections-list-3 succeeds and adds a copy.
  const b = Stub.createStubBridge('collections-list-3');
  const listBefore = JSON.parse(b.callModule(Ui.CORE_MODULE, 'collections_list', []));
  const startClaim = JSON.parse(
    b.callModule(Ui.CORE_MODULE, 'start', ['collection_claim', JSON.stringify({ config: listBefore.collections[1].config })]),
  );
  assert.equal(startClaim.ok, true);
  const jobClaim = JSON.parse(b.callModule(Ui.CORE_MODULE, 'job', [startClaim.job_id]));
  assert.equal(jobClaim.state, 'done');
  assert.match(jobClaim.words, /You hold copy #2 of Midnight Relay/);

  // Interactive claim on faucet-refused returns 409 refusal.
  const bRef = Stub.createStubBridge('faucet-refused');
  const startRef = JSON.parse(
    bRef.callModule(Ui.CORE_MODULE, 'start', ['collection_claim', JSON.stringify({ config: listBefore.collections[1].config })]),
  );
  const jobRef = JSON.parse(bRef.callModule(Ui.CORE_MODULE, 'job', [startRef.job_id]));
  assert.equal(jobRef.state, 'failed');
  assert.equal(jobRef.result.status, 409);

  // Main.qml contains top tab bar and Collections tab elements with no data: URLs,
  // uses "Enter the room" for the not-entered CTA, and does not repeat SOLD_OUT_LINE on the right side.
  const mainQml = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(mainQml.includes('"Your Pioneer"'));
  assert.ok(mainQml.includes('"Collections"'));
  assert.ok(mainQml.includes('ColUi.NOT_ENTERED_LINE'));
  assert.ok(mainQml.includes('label: "Enter the room"'));
  assert.ok(!mainQml.includes('label: "Go to Enter the room"'));
  assert.ok(mainQml.includes('ColUi.COST_FAUCET_LINE'));
  assert.ok(!mainQml.includes('text: ColUi.SOLD_OUT_LINE'));
  assert.ok(!mainQml.includes('data:image'));
});
