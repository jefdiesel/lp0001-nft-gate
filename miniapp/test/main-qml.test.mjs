// SPDX-License-Identifier: MIT OR Apache-2.0
// Main.qml's own functions, run in node with a fake module bridge (see main-qml-harness.mjs).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as Ui from '../basecamp/qml/pioneers_ui.mjs';
import { loadMain } from './main-qml-harness.mjs';

const MAIN_QML = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
const PIXEL = { width: 1, height: 1, rgba_b64: 'AAAA/w==' };

test('review #41: a status refresh keeps a faucet address being typed', () => {
  const def = 'https://lez.itsremi.app/faucet/pioneers';
  const h = loadMain({ faucetUrl: def, faucetSettingDraft: 'https://my-own-faucet.example/pio' });
  const refresh = (url, custom) => {
    h.main.refreshCoreStatus(null);
    h.take('status').reply({ ok: true, faucet_url: url, faucet_default_url: def, faucet_custom: custom });
  };
  refresh(def, false);
  assert.equal(h.main.faucetSettingDraft, 'https://my-own-faucet.example/pio');
  // A cleared field stays clear while the user types a new one.
  h.main.faucetSettingDraft = '';
  refresh(def, false);
  assert.equal(h.main.faucetSettingDraft, '');
  // An untouched field follows the address in use.
  h.main.faucetSettingDraft = def;
  refresh('https://saved.example/f', true);
  assert.equal(h.main.faucetSettingDraft, 'https://saved.example/f');
});

test('review #40: a late picture check never touches an address typed since', () => {
  const h = loadMain();
  const m = h.main;
  m.cidTextEdited('jimoneer');
  m.verifyPastedCid();
  assert.equal(m.addCidChecking, true);
  // Enter while it checks asks nothing more.
  m.verifyPastedCid();
  assert.equal(h.waiting('verify_cid'), 1);
  const late = h.take('verify_cid', 'jimoneer');
  m.cidTextEdited('wokenbeasts');
  assert.equal(m.addCidChecking, false, 'the new text can be checked at once');
  late.reply({ ok: true, uri: 'cid://zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9', name: 'jimoneer', ...PIXEL });
  assert.equal(m.addCidInput, 'wokenbeasts');
  assert.equal(m.addCidVerified, false);
  assert.equal(m.addCidFromName, '');
  assert.equal(m.addCidPreview, null);

  // A late refusal of the old name isn't shown under the new one either.
  m.verifyPastedCid();
  const lateError = h.take('verify_cid', 'wokenbeasts');
  m.cidTextEdited('jimoneer');
  lateError.reply({ ok: false, error: 'There is no LNS name wokenbeasts.' });
  assert.equal(m.addCidError, '');

  // The check of what the field still holds counts.
  m.verifyPastedCid();
  h.take('verify_cid', 'jimoneer').reply({ ok: true, uri: 'cid://zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9', name: 'jimoneer', ...PIXEL });
  assert.equal(m.addCidVerified, true);
  assert.equal(m.addCidChecking, false);
  assert.ok(MAIN_QML.includes('onTextChanged: root.cidTextEdited(text)'));
});

test('review #40: a late local picture reply never replaces a newer choice', () => {
  const h = loadMain();
  const m = h.main;
  m.loadLocalPicturePreview('/p/old.png');
  const old = h.take('prepare_picture', '/p/old.png');
  m.loadLocalPicturePreview('/p/new.png');
  h.take('prepare_picture', '/p/new.png').reply({ ok: true, filename: 'new.png', ...PIXEL });
  old.reply({ ok: true, filename: 'old.png', ...PIXEL });
  assert.equal(m.addPictureInfo.filename, 'new.png');
  m.loadLocalPicturePreview('/p/bad.png');
  const bad = h.take('prepare_picture', '/p/bad.png');
  m.loadLocalPicturePreview('/p/new.png');
  bad.reply({ ok: false, error: 'not a picture' });
  assert.equal(m.addPictureError, '');
});

test('review #21: a proof that is ready without its slot ends as a failure in plain words', () => {
  const pending = { request: 'proof-1', status: { state: 'waiting-for-block' } };
  const h = loadMain({ enterBusy: true, activeProofReq: pending });
  const m = h.main;
  m.ensureSdk().current = { module: Ui.CORE_MODULE };
  m.pollMembershipProof();
  h.take('membership_proof_status').reply({ success: true, value: { request: 'proof-1', status: { state: 'ready' } } });
  assert.equal(m.enterBusy, false);
  assert.equal(m.enterIsProblem, true);
  assert.equal(m.enterLine, Ui.PROOF_WITHOUT_SLOT_LINE);
  assert.equal(h.waiting('propose_call'), 0);
  assert.equal(m.enterPartsList[0].state, 'failed');
  assert.equal(m.enterPartsList[0].line, Ui.PROOF_WITHOUT_SLOT_LINE);

  // With its slot, the entry is sent as before.
  const ok = loadMain({ enterBusy: true, activeProofReq: pending });
  ok.main.ensureSdk().current = { module: Ui.CORE_MODULE };
  let sent = '';
  ok.main.submitRoomEnterCall = (slot) => { sent = slot; };
  ok.main.pollMembershipProof();
  ok.take('membership_proof_status').reply({ success: true, value: { request: 'proof-1', status: { state: 'ready', proof: { slot: 'ab'.repeat(32) } } } });
  assert.equal(sent, 'ab'.repeat(32));
  assert.equal(ok.main.enterBusy, true);
});
