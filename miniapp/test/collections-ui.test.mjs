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

test('StubModule supports all 19 Collections render states and interactive create/claim jobs', () => {
  assert.equal(ColUi.COLLECTION_STUB_MODES.length, 19);
  for (const mode of ColUi.COLLECTION_STUB_MODES) {
    assert.equal(ColUi.isCollectionStubMode(mode), true, mode);
    const bridge = Stub.createStubBridge(mode);
    const st = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'status', []));
    assert.equal(st.ok, true);
    assert.equal(st.version, '0.7.0');

    const list = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'collections_list', []));
    // "claim-refused-prover" shows a list that could not be loaded.
    assert.equal(list.ok, mode !== 'claim-refused-prover', `collections_list in ${mode}`);
    if (!list.ok) continue;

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
    } else if (mode === 'add-pending' || mode === 'add-resume') {
      assert.ok(colSt.pending_create);
      assert.equal(colSt.pending_create.step, 'upload');
      // One collection at a time: a new one is refused until this one is resumed or discarded.
      const refused = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'start', ['collection_create', JSON.stringify({ name: 'Other', copies: 2 })]));
      assert.equal(refused.ok, false);
      assert.equal(refused.error, ColUi.PENDING_CREATE_LINE);
    } else if (mode === 'add-adopted') {
      assert.ok(colSt.pending_create);
      assert.equal(st.collection_job.op, 'collection_create');
      assert.equal(st.collection_job.state, 'running');
    } else if (mode === 'add-done') {
      assert.equal(list.collections.length, 4);
    } else if (mode === 'collections-claimed') {
      assert.equal(colSt.copies.length, 2);
    } else if (mode === 'add-form-multi') {
      assert.equal(list.per_copy.available, true);
      assert.equal(list.per_copy.create_per_picture, '1000000');
    } else if (mode === 'collections-claimed-percopy') {
      const faces = colSt.copies.find((c) => c.records_copies === true);
      assert.ok(faces);
      assert.equal(faces.copy_number, 3);
      const merged = ColUi.mergeCollectionsList(list.collections, colSt.copies, st.accounts.public);
      assert.equal(merged.items.some((x) => x.recordsCopies && x.heldCopyNumber === 3), true);
      // Copy #3's own picture differs from the cover.
      const own = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'cid_pixels', [ColUi.heldCopyUri(faces.uri, 3, true), '128']));
      assert.equal(own.ok, true);
      assert.notEqual(own.value.rgba_b64, px.value.rgba_b64);
      // The reply says the picture came from a list (copy 3 of 104); a one-picture cid ignores #N.
      assert.equal(own.value.list.copy, 3);
      assert.equal(own.value.list.count, 104);
      const single = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'cid_pixels', [px.value.cid ? 'cid://' + px.value.cid + '#3' : '', '128']));
      assert.equal(single.value.rgba_b64, px.value.rgba_b64);
      assert.equal(single.value.list, undefined);
    }
    // One picture per copy is offered only in the per-copy states (mint v2 off elsewhere).
    if (mode !== 'add-form-multi' && mode !== 'collections-claimed-percopy') {
      assert.equal(list.per_copy.available, false, mode);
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

test('0.7.0: one picture per copy: file order, count, cost split at 100 pictures, held copy picture', () => {
  // Copy N gets the Nth file by name, numbers compared as numbers.
  assert.deepEqual(
    ColUi.sortPicturePaths(['file:///p/face-10.png', '/p/face-2.png', 'file:///p/face-1.png', '', '/p/Face-3.png']),
    ['/p/face-1.png', '/p/face-2.png', '/p/Face-3.png', '/p/face-10.png'],
  );
  assert.equal(ColUi.fileNameOf('/a/b/c.png'), 'c.png');
  assert.equal(ColUi.naturalCompare('a2', 'a10'), -1);
  assert.equal(ColUi.naturalCompare('a10', 'a10'), 0);

  // The count must equal the copies; checking, errors and a short account block Add.
  const base = { name: 'Faces', copies: '3', pictureMode: 'files', pictureCount: 3, picturesReady: true };
  assert.equal(ColUi.validateAddForm(base).ok, true);
  assert.match(ColUi.validateAddForm({ ...base, pictureCount: 2 }).error, /2 pictures for 3 copies/);
  assert.match(ColUi.validateAddForm({ ...base, pictureCount: 0 }).error, /one picture per copy/i);
  assert.match(ColUi.validateAddForm({ ...base, copies: '1001', pictureCount: 1001 }).error, /11,111|1,000/);
  assert.match(ColUi.validateAddForm({ ...base, picturesChecking: true }).error, /Checking/);
  assert.equal(ColUi.validateAddForm({ ...base, picturesError: 'Picture 2 (b.png): bad' }).error, 'Picture 2 (b.png): bad');
  assert.equal(ColUi.validateAddForm({ ...base, costShort: true, costLine: 'add more' }).error, 'add more');
  // The one-picture modes are unchanged.
  assert.equal(ColUi.validateAddForm({ name: 'A', copies: '2', pictureMode: 'file', picturePath: '/x.png', pictureReady: true }).ok, true);

  // Cost: the faucet pays the base create + up to 100 pictures; the creator pays the rest.
  const offer = {
    create_per_picture: '1000000', create_max_paid_pictures: '100',
    create_overhead: '6000000', create_per_byte: '21', create_amount: '15000000',
  };
  const all = ColUi.perCopyCost(offer, [1000, 1000, 1000]);
  assert.equal(all.creatorShare, 0);
  assert.equal(all.paidPictures, 3);
  assert.match(ColUi.perCopyCostLine(all, '0').line, /Paid by the Logos Pioneers faucet \(all 3 pictures\)/);
  const sizes = Array(100).fill(1000).concat(Array(50).fill(2000));
  const split = ColUi.perCopyCost(offer, sizes);
  assert.equal(split.paidPictures, 100);
  assert.equal(split.creatorShare, 50 * (1000000 + 21 * 2000));
  // Same numbers as the core's per_copy_cost test.
  assert.equal(split.faucetNeed, 6000000 + 100 * 1000000 + 21 * (100 * 1000 + 21 + 150 * 64));
  const short = ColUi.perCopyCostLine(split, '1000');
  assert.equal(short.short, true);
  assert.match(short.line, /The faucet pays for 100 pictures\. Pictures 101 to 150 cost about 52,100,000 LEZ/);
  assert.match(short.line, /add 52,099,000 LEZ more first/);
  assert.equal(ColUi.perCopyCostLine(split, '60000000').short, false);
  assert.equal(ColUi.perCopyCostLine(split, '').short, false);
  assert.equal(ColUi.perCopyCost({}, [1]), null);
  assert.equal(ColUi.perCopyCostLine(null, '0').short, true);

  // A held copy of a per-copy collection shows uri#N; others show the collection picture.
  assert.equal(ColUi.heldCopyUri('cid://zX', 3, true), 'cid://zX#3');
  assert.equal(ColUi.heldCopyUri('cid://zX', 3, false), 'cid://zX');
  assert.equal(ColUi.heldCopyUri('cid://zX', 0, true), 'cid://zX#0');
  // A per-copy list with no number yet shows no picture (never copy #1's); a one-picture cid
  // ignores #0 (the stub follows the core).
  {
    const bridge = Stub.createStubBridge('collections-claimed-percopy');
    const listCid = 'cid://zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9RLDMspf56r2zK3nN5';
    const none = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'cid_pixels', [listCid + '#0', '128']));
    assert.equal(none.ok, false);
    const one = JSON.parse(bridge.callModule(Ui.CORE_MODULE, 'cid_pixels', ['cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw#0', '128']));
    assert.equal(one.ok, true);
  }
  // Discard asks twice and says nothing paid is refunded; Add waits while one is unfinished.
  const mq = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(mq.includes('"Press again to discard"'));
  assert.ok(mq.includes('ColUi.DISCARD_WARNING_LINE'));
  assert.match(ColUi.DISCARD_WARNING_LINE, /not refunded/);
  assert.ok(mq.includes('root.pendingCreate === null && root.addFormCheck.ok'));
  // A refused start (one already unfinished) loads it, so Resume and Discard show.
  assert.ok(mq.includes('if (res && res.pending_create === true) refreshCollections(null)'));

  // Main.qml: the chooser only shows when offered, gives feedback, and Your copies uses uri#N.
  const mainQml = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(mainQml.includes('label: "Choose one picture per copy"'));
  assert.ok(mainQml.includes('visible: root.perCopyAvailable'));
  assert.ok(mainQml.includes('fileMode: FileDialog.OpenFiles'));
  // 0.8.1: through heldCopyPicture (uri#N, or a Completion copy's note picture).
  assert.ok(mainQml.includes('ColUi.heldCopyPicture(modelData)'));
  assert.ok(mainQml.includes('payload.pictures = paths'));
});

test('0.8.0: Add collection, Resume and Claim wait for the proving tools: words, what still sends, stub screens', () => {
  // The line beside each button, in the Finisher sheet's style.
  assert.equal(ColUi.proverWaitLine('add', true, false),
    "Adding a collection needs Logos Pioneers' proving tools, which aren't installed yet. Install them here: Add collection turns on by itself once they're ready.");
  assert.equal(ColUi.proverWaitLine('add', true, true),
    "Adding a collection needs Logos Pioneers' proving tools, which need an update. Update them here: Add collection turns on by itself once they're ready.");
  assert.equal(ColUi.proverWaitLine('add', false, false),
    "Adding a collection needs Logos Pioneers' proving tools, which aren't installed, and their download isn't set up on this network yet.");
  assert.equal(ColUi.proverWaitLine('resume', true, false),
    "Finishing this collection needs Logos Pioneers' proving tools, which aren't installed yet. Install them here: Resume turns on by itself once they're ready.");
  assert.equal(ColUi.proverWaitLine('claim', true, false),
    "Claiming a copy needs Logos Pioneers' proving tools, which aren't installed yet. Install them here: Claim turns on by itself once they're ready.");
  assert.equal(ColUi.proverWaitLine('claim', false, true),
    "Claiming a copy needs Logos Pioneers' proving tools, which aren't installed, and their download isn't set up on this network yet.");
  assert.equal(ColUi.proverWaitLine('nonsense', true, false), ColUi.proverWaitLine('add', true, false));
  assert.equal(ColUi.proverWaitLine('constructor', true, false), ColUi.proverWaitLine('add', true, false));
  for (const kind of ['add', 'resume', 'claim']) {
    for (const [cfg, old] of [[true, false], [true, true], [false, false]]) {
      const line = ColUi.proverWaitLine(kind, cfg, old);
      assert.ok(!/helper|status|None|rpc|r0vm|RISC|undefined/i.test(line), line);
      assert.ok(line.includes("Logos Pioneers' proving tools"), line);
    }
  }
  // Adding (no unfinished collection) or resuming one that isn't on chain yet sends something;
  // one on chain only has its listing left.
  assert.equal(ColUi.createNeedsProver(null), true);
  assert.equal(ColUi.createNeedsProver({ step: 'upload', config: null }), true);
  assert.equal(ColUi.createNeedsProver({ step: 'init', config: '  ' }), true);
  assert.equal(ColUi.createNeedsProver({ step: 'list', config: 'Cfg1' }), false);
  // The list's line shows once there is a Claim button.
  const { list, state } = (() => {
    const b = Stub.createStubBridge('collections-list-3');
    return { list: JSON.parse(b.callModule(Ui.CORE_MODULE, 'collections_list', [])), state: JSON.parse(b.callModule(Ui.CORE_MODULE, 'collections_state', [])) };
  })();
  const merged = ColUi.mergeCollectionsList(list.collections, state.copies, '').items;
  assert.equal(ColUi.anyShowsClaim(merged, true), true);
  assert.equal(ColUi.anyShowsClaim(merged, false), false, 'never before the copies were read');
  assert.equal(ColUi.anyShowsClaim(merged.filter((x) => x.heldCopy !== null || x.soldOut), true), false);
  assert.equal(ColUi.anyShowsClaim(null, true), false);

  // The stub screens: no proving tools; a create or claim is refused with the core's own words.
  const core = readFileSync(new URL('../basecamp/core/rust-lib/core/src/jobs.rs', import.meta.url), 'utf8');
  const inCore = (line) => core.includes(JSON.stringify(line).replace(/\\u2192/g, '→'));
  const call = (b, method, args) => JSON.parse(b.callModule(Ui.CORE_MODULE, method, args));
  assert.deepEqual(ColUi.COLLECTION_NO_PROVER_MODES, ['add-form-prover', 'add-resume-prover', 'collections-prover',
    'collections-sent-prover', 'add-error-prover', 'claim-refused-prover']);
  for (const mode of ColUi.COLLECTION_NO_PROVER_MODES) {
    assert.ok(ColUi.isCollectionStubMode(mode), mode);
    const b = Stub.createStubBridge(mode);
    const st = call(b, 'status', []);
    assert.equal(st.prover.ready, false, mode);
    assert.equal(st.prover.install_configured, true, mode);
    assert.equal(st.room.entered, true, mode);
    assert.deepEqual(call(b, 'collections_state', []).sent_claims, mode === 'collections-sent-prover'
      ? [{ config: list.collections[1].config, job_id: 'col-claim-sent' }] : [], mode);
    // A collection with no claim sent (Midnight Relay's was, in "collections-sent-prover").
    const target = mode === 'collections-sent-prover' ? list.collections[0] : list.collections[1];
    const claim = call(b, 'start', ['collection_claim', JSON.stringify({ config: target.config })]);
    assert.deepEqual([claim.ok, claim.prover_missing, claim.helper_outdated], [false, true, false], mode);
    assert.ok(inCore(claim.error), claim.error);
    assert.match(claim.error, /Nothing was sent\./);
  }
  const form = Stub.createStubBridge('add-form-prover');
  const added = call(form, 'start', ['collection_create', JSON.stringify({ name: 'Orbit Postcards', copies: 12, picture_path: '/p/orbit.png' })]);
  assert.deepEqual([added.ok, added.prover_missing], [false, true]);
  assert.ok(inCore(added.error), added.error);
  assert.match(added.error, /Nothing was paid or sent\./);
  assert.equal(call(form, 'collections_state', []).pending_create, null, 'nothing saved');
  // An unfinished collection whose test LEZ came: what was paid is kept.
  const resume = Stub.createStubBridge('add-resume-prover');
  assert.equal(call(resume, 'collections_state', []).pending_create.step, 'upload');
  const resumed = call(resume, 'start', ['collection_create', JSON.stringify({ resume: true })]);
  assert.deepEqual([resumed.ok, resumed.prover_missing], [false, true]);
  assert.ok(inCore(resumed.error), resumed.error);
  assert.ok(!resumed.error.includes('Nothing was'), resumed.error);
  assert.match(resumed.error, /what was paid is kept/);
  // Installing in the stub makes them ready: Resume and Claim then go on.
  call(resume, 'start', ['install', '{}']);
  assert.equal(call(resume, 'status', []).prover.ready, true);
  assert.equal(call(resume, 'start', ['collection_create', JSON.stringify({ resume: true })]).ok, true);
  assert.equal(call(Stub.createStubBridge('collections-list-3'), 'status', []).prover.ready, true, 'the other screens have them');
});

test('0.8.0 review: a claim already sent is followed without the proving tools; the Try again lines name Try again', () => {
  const bare = '8pen1bv4Fbw6rQGmh87iV9hHJmbWWWLJr4qPfZ9iz6yN';
  const sent = ColUi.sentClaimsFrom({ ok: true, sent_claims: [{ config: 'Public/' + bare, job_id: ' j1 ' }, { config: '', job_id: 'x' }, { config: 'A', job_id: '' }, null, 'x'] });
  assert.deepEqual(sent, [{ config: bare, job_id: 'j1' }]);
  assert.deepEqual(ColUi.sentClaimsFrom({ ok: true }), [], 'an older core names none');
  assert.deepEqual(ColUi.sentClaimsFrom(null), []);
  assert.equal(ColUi.sentClaimJob(sent, bare), 'j1');
  assert.equal(ColUi.sentClaimJob(sent, 'Public/' + bare), 'j1');
  assert.equal(ColUi.sentClaimJob(sent, 'Other'), '');
  assert.equal(ColUi.sentClaimJob(sent, ''), '');
  assert.equal(ColUi.sentClaimJob(null, bare), '');
  assert.deepEqual(ColUi.withoutSentClaim(sent, 'Public/' + bare), []);
  assert.deepEqual(ColUi.withoutSentClaim(sent, 'Other'), sent);
  assert.deepEqual(ColUi.withoutSentClaim(null, bare), []);
  // A Claim waits only while the tools aren't ready and no claim of its collection was sent.
  assert.equal(ColUi.claimWaitsForProver({ config: bare }, true, sent), false);
  assert.equal(ColUi.claimWaitsForProver({ config: 'Other' }, true, sent), true);
  assert.equal(ColUi.claimWaitsForProver({ config: 'Other' }, false, sent), false);
  assert.equal(ColUi.claimWaitsForProver(null, true, sent), true);
  assert.equal(ColUi.claimWaitsForProver({ config: bare }, true, []), true);

  // The stub screen: Midnight Relay's claim was sent; Orbit Postcards' Claim waits.
  const b = Stub.createStubBridge('collections-sent-prover');
  const call = (method, args) => JSON.parse(b.callModule(Ui.CORE_MODULE, method, args));
  const list = call('collections_list', []);
  const state = call('collections_state', []);
  const merged = ColUi.mergeCollectionsList(list.collections, state.copies, '').items;
  const shown = merged.filter((c) => ColUi.showsClaim(c, true)).map((c) => c.name);
  assert.deepEqual(shown, ['Midnight Relay', 'Orbit Postcards']);
  const sentHere = ColUi.sentClaimsFrom(state);
  assert.deepEqual(sentHere, [{ config: bare, job_id: 'col-claim-sent' }]);
  assert.equal(ColUi.anyClaimWaits(merged, true, true, sentHere), true, 'Orbit Postcards waits');
  assert.equal(ColUi.anyClaimWaits(merged.filter((c) => c.name !== 'Orbit Postcards'), true, true, sentHere), false, 'only the one that follows');
  assert.equal(ColUi.anyClaimWaits(merged, true, false, sentHere), false, 'ready: nothing waits');
  assert.equal(ColUi.anyClaimWaits(merged, false, true, []), false, 'never before the copies were read');
  // Its start follows the sent claim, as the core does; a new claim is refused.
  const followed = call('start', ['collection_claim', JSON.stringify({ config: bare })]);
  assert.deepEqual([followed.ok, followed.job_id], [true, 'col-claim-sent']);
  assert.equal(call('job', ['col-claim-sent']).state, 'not_seen_yet');
  const orbit = merged.find((c) => c.name === 'Orbit Postcards');
  assert.equal(call('start', ['collection_claim', JSON.stringify({ config: orbit.config })]).prover_missing, true);

  // The words.
  assert.equal(ColUi.SENT_CLAIM_LINE, "Your claim was sent but isn't on chain yet. Claim checks it; nothing is sent again.");
  assert.equal(ColUi.SENT_CLAIM_CHECK_LINE, 'Checking your claim on chain…');
  assert.equal(ColUi.proverWaitLine('add', true, false, 'Try again'),
    "Adding a collection needs Logos Pioneers' proving tools, which aren't installed yet. Install them here: Try again turns on by itself once they're ready.");
  assert.equal(ColUi.proverWaitLine('claim', true, true, 'Try again'),
    "Claiming a copy needs Logos Pioneers' proving tools, which need an update. Update them here: Try again turns on by itself once they're ready.");
  assert.equal(ColUi.proverWaitLine('claim', false, false, 'Try again'), ColUi.proverWaitLine('claim', false, false));
  assert.equal(ColUi.proverWaitLine('add', true, false, ''), ColUi.proverWaitLine('add', true, false));
  assert.equal(ColUi.proverWaitLine('add', true, false, null), ColUi.proverWaitLine('add', true, false));
  for (const line of [ColUi.SENT_CLAIM_LINE, ColUi.SENT_CLAIM_CHECK_LINE]) {
    assert.ok(!/helper|status|None|rpc|r0vm|RISC|undefined|job/i.test(line), line);
  }
});

test('0.9: a referee-printed copy waits for its print block until the core has looked, and is asked for at most 3 minutes', () => {
  const waiting = { holding: 'H', tx: '', block: 0, block_pending: true };
  assert.equal(ColUi.copyWaitsForBlock(waiting), true);
  assert.equal(ColUi.copyWaitsForBlock({ ...waiting, block: 31637 }), false, 'the block is in');
  assert.equal(ColUi.copyWaitsForBlock({ ...waiting, block: '31637' }), false);
  assert.equal(ColUi.copyWaitsForBlock({ ...waiting, block_pending: false }), false, 'looked for, not found');
  assert.equal(ColUi.copyWaitsForBlock({ holding: 'H', tx: 'ab', block: 0 }), false, 'an older core, or a copy of its own');
  assert.equal(ColUi.copyWaitsForBlock(null), false);
  assert.equal(ColUi.anyCopyWaitsForBlock([{ ...waiting, block: 5 }, waiting]), true);
  assert.equal(ColUi.anyCopyWaitsForBlock([{ ...waiting, block: 5 }]), false);
  assert.equal(ColUi.anyCopyWaitsForBlock(undefined), false);

  const t0 = 1_800_000_000_000;
  assert.equal(ColUi.BLOCK_POLL_MS, 15000);
  assert.equal(ColUi.BLOCK_POLL_FOR_MS, 180000);
  // Starts once asked while a copy waits; stops when none waits, or 3 minutes after it was asked.
  assert.equal(ColUi.blockPollDue([waiting], 0, t0), false, 'not asked');
  assert.equal(ColUi.blockPollDue([waiting], t0, t0 + 15000), true);
  assert.equal(ColUi.blockPollDue([{ ...waiting, block: 31637 }], t0, t0 + 15000), false, 'filled');
  assert.equal(ColUi.blockPollDue([waiting], t0, t0 + 179999), true);
  assert.equal(ColUi.blockPollDue([waiting], t0, t0 + 180000), false, 'time is up');
});

test('a picture of the wrong size is refused in plain words (0.10.8)', () => {
  const says = (e) => ColUi.replyError({ ok: false, error: e }, 'x');
  assert.equal(says('PNG dimensions (3000x20) are outside allowed bounds (1..=2048).'), 'That picture is 3,000 × 20 px. Choose one of at most 2,048 px a side.');
  assert.equal(says('Image dimensions (0x5) are outside allowed bounds (1..=2048).'), 'That picture is 0 × 5 px. Choose one of at most 2,048 px a side.');
  assert.equal(says('That picture file is empty.'), 'That picture file is empty.');
});

test('0.12.0: a copy of a random collection shows its own piece and traits once it is drawn', () => {
  const copy = { name: 'Skulls', copy_number: 7, uri: 'cid://abc', records_copies: true, random: true, row: 127, piece: 'Skulls #128', block: 9 };
  assert.equal(ColUi.heldCopyPicture(copy), 'cid://abc#row=127');
  const pixels = { piece: { row: 127, of: 1111, name: 'Skulls #128', own_name: false, traits: [{ name: 'Bone', value: 'Gold', share: '12 of 1,111' }] } };
  // One name everywhere, the collection's own app's too; the claim's number never beside a #.
  const v = ColUi.copyView(copy, pixels);
  assert.equal(v.title, 'Skulls #128');
  assert.equal(ColUi.copyTitle({ ...copy, piece: 'Old Grin' }), 'Old Grin');
  assert.equal(ColUi.copyTitle({ ...copy, piece: null }), 'Skulls #128');
  assert.equal(ColUi.completionShortLine(copy), 'Minted 7th');
  assert.equal(ColUi.holdsLine([copy]), 'You hold Skulls #128');
  assert.equal(ColUi.ownCopyCards([{ ...copy, config: '8pen1bv4Fbw6rQGmh87iV9hHJmbWWWLJr4qPfZ9iz6yN', holding: '8pen1bv4Fbw6rQGmh87iV9hHJmbWWWLJr4qPfZ9iz6yN' }], '8pen1bv4Fbw6rQGmh87iV9hHJmbWWWLJr4qPfZ9iz6yN')[0].numberLine, 'Skulls #128');
  assert.deepEqual(v.values, [{ label: 'Minted', value: '7th of 1,111' }, { label: 'Bone', value: 'Gold (12 of 1,111)' }]);
  assert.equal(v.drawing, false);
  assert.equal(ColUi.copyWaitsForBlock(copy), false);
  assert.deepEqual([1, 2, 3, 4, 11, 12, 13, 21, 101, 111, 1002].map(ColUi.mintedOrder), ['1st', '2nd', '3rd', '4th', '11th', '12th', '13th', '21st', '101st', '111th', '1,002nd']);
  // Not drawn yet: the cover, in plain words without a number, and it is looked for again.
  for (const row of [null, undefined]) {
    const waiting = { ...copy, row, piece: null };
    assert.equal(ColUi.heldCopyPicture(waiting), '', 'never the cover');
    assert.equal(ColUi.copyTitle(waiting), 'Skulls');
    assert.equal(ColUi.completionShortLine(waiting), 'Making sure your mint stays…');
    assert.equal(ColUi.copyView(waiting, null).drawing, true);
    assert.deepEqual(ColUi.copyView(waiting, pixels).values, [], 'never a piece that isn\'t known');
    assert.equal(ColUi.copyWaitsForBlock(waiting), true);
  }
  // 0.12.2: read, not drawn: said as such, and asked again soon.
  const reading = { ...copy, row: null, piece: null, draw: 'reading' };
  assert.equal(ColUi.copyView(reading, null).waitLine, 'Reading the chain…');
  assert.equal(ColUi.completionShortLine(reading), 'Reading the chain…');
  assert.equal(ColUi.blockPollEvery([copy, reading]), 2000);
  assert.equal(ColUi.blockPollEvery([{ ...copy, rereading: true }]), 2000);
  assert.equal(ColUi.blockPollEvery([copy, { ...reading, draw: 'drawing' }]), ColUi.BLOCK_POLL_MS);
  assert.equal(ColUi.blockPollEvery(undefined), ColUi.BLOCK_POLL_MS);
  assert.equal(ColUi.copyView({ ...reading, draw: 'drawing' }, null).waitLine, ColUi.DRAWING_LINE);
  assert.match(ColUi.copyView({ ...reading, draw: 'unreachable' }, null).waitLine, /Your NFT is safe/);
  assert.equal(ColUi.copyView(copy, null).waitLine, '');
  assert.equal(ColUi.blockPollDue([{ ...reading, draw: 'drawing' }], 1, 19 * 60000), true, 'three blocks can take long');
  assert.equal(ColUi.blockPollDue([{ ...copy, settled: false }], 1, 4 * 60000), false);
  // A block that can still be replaced is looked at again.
  assert.equal(ColUi.copyWaitsForBlock({ ...copy, settled: false }), true);
  assert.equal(ColUi.copyWaitsForBlock({ ...copy, settled: true }), false);
  assert.equal(ColUi.heldCopyPicture({ ...copy, row: 0 }), 'cid://abc#row=0');
});
