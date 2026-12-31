// SPDX-License-Identifier: MIT OR Apache-2.0
// Sending an NFT (0.11.0): the words, and what Main.qml does before and after.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as SendUi from '../basecamp/qml/send_ui.mjs';
import { loadMain } from './main-qml-harness.mjs';

const TO = 'AxZMcyHoFGtgzJg4a3PMR27XcNminaMe8iPWr6NT5wa9';
const quote = { ok: true, name: 'Orbit', copy_number: 3, to: TO, balance: '24500000', enough: true, total: '458400', likely: '218400' };

test('send: the confirm shows the NFT, the whole account and the fee', () => {
  assert.deepEqual(SendUi.confirmRows(quote).map((r) => r.value), [
    'Orbit · #3', `Public/${TO}`, 'About 218,400 LEZ, 458,400 LEZ at most, from your Logos Pioneers account']);
  assert.equal(SendUi.shortLine(quote), '');
  assert.match(SendUi.shortLine({ ...quote, enough: false, balance: '1200' }), /needs 458,400 LEZ for the fee and holds 1,200 LEZ/);
});

test('send: what stays behind is said, and only what the copy has', () => {
  assert.equal(SendUi.staysLine({ copy_number: 3 }, false),
    'Its number may not show in the other wallet. The NFT itself holds only its collection.');
  assert.match(SendUi.staysLine({ copy_number: 3, prompt: 'x', completion: {} }, true), /^Its number, own picture, words and game details may/);
  assert.equal(SendUi.staysLine({ copy_number: 0 }, false), '');
});

test('send: a refusal is the core\'s words, with what the receiver does next', () => {
  assert.match(SendUi.refusal({ code: 'not_ready', message: 'M' }).next, /link above/);
  assert.equal(SendUi.refusal({ code: 'own', message: 'M' }).next, '');
  for (const none of [null, {}, 'x', { ok: false, error: 'timeout' }]) assert.equal(SendUi.refusal(none).words, SendUi.NO_ANSWER);
});

test('send: the arguments are text for the core, the account trimmed', () => {
  assert.deepEqual(JSON.parse(SendUi.args('H', ` Public/${TO}\n`)), { holding: 'H', to: `Public/${TO}` });
});

test('send: sent NFTs are listed, and strange entries are not', () => {
  assert.deepEqual(SendUi.sentLines([{ name: 'Orbit', copy_number: 3, holding: 'H', to: TO, block: 37026 }, null, {}]),
    [{ holding: 'H', to: `Public/${TO}`, line: 'Orbit · #3 went to AxZMcy…5wa9 in block 37,026.' }]);
  assert.deepEqual(SendUi.sentLines(undefined), []);
});

test('send: an older wallet module can\'t send, and the page says so', () => {
  const m = loadMain();
  m.main.takeHeldCopies({ ok: true, copies: [] });
  assert.equal(m.main.sendNeedsUpdate, true);
  m.main.takeHeldCopies({ ok: true, copies: [], sent_copies: [] });
  assert.equal(m.main.sendNeedsUpdate, false);
});

test('claim: a collection whose copy was sent asks once, and only the second press says yes', () => {
  const h = loadMain();
  const item = { config: 'CfgA', name: 'Orbit' };
  h.main.startCollectionClaim(item);
  const first = h.take('start');
  assert.deepEqual(JSON.parse(first.args[1]), { config: 'CfgA' });
  first.reply({ ok: false, sent_before: true, error: 'You sent Orbit #3 to someone. Claiming again makes a new copy and pays its fee.' });
  assert.equal(h.main.colClaimAskConfig, 'CfgA');
  assert.match(h.main.colClaimError, /^You sent Orbit #3/);
  // Another collection never takes that yes.
  h.main.startCollectionClaim({ config: 'CfgB', name: 'Other' });
  const other = h.take('start');
  assert.deepEqual(JSON.parse(other.args[1]), { config: 'CfgB' });
  other.reply({ ok: false, error: 'no' });
  h.main.startCollectionClaim(item);
  h.take('start').reply({ ok: false, sent_before: true, error: 'You sent it.' });
  h.main.startCollectionClaim(item);
  assert.deepEqual(JSON.parse(h.take('start').args[1]), { config: 'CfgA', again: 'true' });
  assert.equal(h.main.colClaimAskConfig, '');
});

test('send: a copy that has left goes from the page at once', () => {
  const h = loadMain();
  h.main.sendCard = { visible: false, close() {} };
  h.main.takeHeldCopies({ ok: true, copies: [{ holding: 'H1' }, { holding: 'H2' }], sent_copies: [] });
  h.main.afterSend('H1', false);
  assert.equal(h.main.heldCopies.length, 2);
  h.main.afterSend('H1', true);
  assert.deepEqual(h.main.heldCopies.map((c) => c.holding), ['H2']);
});

test('claim: Dismiss takes the question back', () => {
  const h = loadMain();
  h.main.startCollectionClaim({ config: 'CfgA', name: 'Orbit' });
  h.take('start').reply({ ok: false, sent_before: true, error: 'You sent it.' });
  h.main.dismissClaimError();
  h.main.startCollectionClaim({ config: 'CfgA', name: 'Orbit' });
  assert.deepEqual(JSON.parse(h.take('start').args[1]), { config: 'CfgA' });
});
