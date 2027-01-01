// SPDX-License-Identifier: MIT OR Apache-2.0
// 0.10.5: the faucet's refusals in plain words, on the first step and on the claim page.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as MintUi from '../basecamp/qml/mint_ui.mjs';
import * as Ui from '../basecamp/qml/pioneers_ui.mjs';
import { loadMain } from './main-qml-harness.mjs';

const DOWN = { ok: false, unreachable: true, error: 'Could not reach the faucet (https://lez.itsremi.app/faucet/pioneers: Dns Failed: resolve dns name). Check your connection and try again.' };
const LATE = { ok: false, unreachable: true, error: 'Could not reach the faucet (https://lez.itsremi.app/faucet/pioneers: Network Error: timed out reading response). Check your connection and try again.' };

test('the faucet: no connection, no answer in time, and its own refusals', () => {
  assert.equal(MintUi.faucetWords(DOWN), 'Could not reach the faucet. Check your connection and try again.');
  for (const late of [LATE, { error: 'timeout' }, null, {}]) {
    assert.match(MintUi.faucetWords(late), /^The faucet didn't answer\. If it paid, /);
  }
  assert.equal(MintUi.faucetWords({ ok: false, refused: true, error: 'This account already claimed.' }), 'This account already claimed.');
});

test('Names Wallet without a wallet is said to the person, not to the app', () => {
  assert.equal(MintUi.namesWords('the Names wallet has no wallet on LEZ 0.4.1 yet; the person creates it in the Names app first, then the app asks again'),
    'Names Wallet has no wallet yet. Open Names Wallet and create one, then press this again.');
  assert.equal(MintUi.namesWords(''), "Names Wallet didn't answer. Nothing was sent.");
  assert.equal(MintUi.namesWords('You said no.'), 'You said no.');
});

test('step 1 shows those words, never an address or a network error', () => {
  const h = loadMain({ stubMode: '', faucetUrl: 'https://f.example', activePublicAccount: 'Acc' });
  h.main.requestTestLez();
  h.take('faucet').reply(DOWN);
  assert.equal(h.main.faucetLine, 'Could not reach the faucet. Check your connection and try again.');
});

test('0.10.6: no address or raw network error reaches the person', () => {
  const raw = 'Could not reach the sequencer: https://rpc.example/x: Network Error: Unexpected EOF';
  assert.equal(Ui.plainError(raw), "Can't reach the network just now. Check your connection and try again.");
  assert.equal(Ui.plainError('Could not check the chain for this collection (Could not reach the sequencer: https://a: Network Error: x (y)). Press Resume to try again.'),
    'Could not check the chain for this collection. Press Resume to try again.');
  assert.equal(Ui.plainError('Invalid JSON from sequencer: expected value at line 1'), "The network gave an answer that can't be read. Try again in a minute.");
  for (const kept of ['Sold out (3 / 3).', 'timeout', 'room: full', '']) assert.equal(Ui.plainError(kept), kept);
  assert.equal(Ui.walletSyncLine({ error: 'Could not reach the network to check your account. (connection closed before message completed)' }),
    "Can't reach the testnet just now. Trying again shortly.");
  assert.equal(Ui.walletSyncLine({ error: 'odd' }), "Couldn't sync with the testnet (odd). Trying again shortly.");
  // The room, the list of collections and a faucet that didn't answer, through the app.
  const h = loadMain({ stubMode: '', faucetUrl: 'https://f.example', activePublicAccount: 'Acc' });
  const m = h.main;
  assert.equal(m.parseJson(JSON.stringify({ ok: false, error: raw })).error_detail, raw);
  m.refreshCollections(null);
  h.take('collections_list').reply(DOWN);
  assert.equal(m.collectionsError, "Can't reach the list of collections just now. Check your connection, then press Refresh.");
  m.requestTestLez();
  h.take('faucet').reply(LATE);
  assert.match(m.faucetLine, /^The faucet didn't answer/);
});

test('0.10.6: when the network is back, what failed is read again by itself, once', () => {
  const h = loadMain({ stubMode: '', artState: 'error', roomError: 'x', collectionsError: 'x', roomProgram: 'R' });
  const m = h.main;
  const read = [];
  for (const f of ['loadCollectionArt', 'refreshRoomList', 'refreshCollections']) m[f] = () => read.push(f);
  const status = (sync) => { m.refreshCoreStatus(null); h.take('status').reply({ ok: true, sync: { known: true, ...sync } }); };
  status({ error: 'Could not reach the network to check your account.' });
  status({ running: true });
  assert.deepEqual(read, []);
  status({ fresh: true });
  assert.deepEqual(read, ['loadCollectionArt', 'refreshRoomList', 'refreshCollections']);
  status({ fresh: true });
  assert.equal(read.length, 3);
});

test('0.10.6: an NFT that was sent shows in Collections until its copy does', () => {
  const h = loadMain({ stubMode: '', activeTab: 'collections' });
  const m = h.main;
  m.ensureHeldThumbs = () => {};
  m.sentMint = { prompt: 'blue one', sentMs: h.clock.now };
  m.lookForSentMint();
  h.take('collections_state').reply({ ok: true, copies: [{ prompt: 'other one' }] });
  assert.equal(m.sentMint.prompt, 'blue one');
  m.lookForSentMint();
  h.take('collections_state').reply({ ok: true, copies: [{ prompt: 'other one' }, { prompt: 'blue one' }] });
  assert.equal(m.sentMint, null);
  m.sentMint = { prompt: 'lost one', sentMs: h.clock.now - 11 * 60000 };
  m.lookForSentMint();
  assert.equal(m.sentMint, null);
  assert.equal(h.waiting('collections_state'), 0);
});

test('a claim sent, or maybe sent, before a restart is shown: the newest one', () => {
  const h = loadMain({ stubMode: '', activeTab: 'collections' });
  const m = h.main;
  m.takeHeldCopies({ ok: true, copies: [], sent_prompts: [{ prompt: 'older', sent_ms: 5, maybe: false }, { prompt: 'cut off', sent_ms: 9, maybe: true }] });
  assert.deepEqual({ ...m.sentMint }, { prompt: 'cut off', sentMs: 9, maybe: true });
  m.takeHeldCopies({ ok: true, copies: [{ prompt: 'cut off' }], sent_prompts: [{ prompt: 'older', sent_ms: 5, maybe: false }] });
  assert.equal(m.sentMint.prompt, 'older');
  m.takeHeldCopies({ ok: true, copies: [{ prompt: 'older' }] });
  assert.equal(m.sentMint, null);
  for (const list of [undefined, null, {}, [null], [{}], [{ prompt: 7, sent_ms: 5 }], [{ prompt: 'x' }]]) assert.equal(MintUi.newestSent(list), null);
});

test('0.12.0: a random collection is asked for without a prompt', () => {
  const p = MintUi.plain({ version: '1', config: ' Cfg ' });
  assert.equal(MintUi.coreArgs(p, false), '{"version":"1","config":"Cfg"}');
  assert.deepEqual(MintUi.answer(false, 'cancelled', 'x', p), { ok: false, state: 'cancelled', message: 'x', config: 'Cfg', holding: '', number: 0, row: null, piece: null, tx: '' });
  // With a prompt, all as before.
  const old = { version: '1', config: 'Cfg', prompt: 'pink' };
  assert.equal(MintUi.coreArgs(old, true), '{"version":"1","config":"Cfg","prompt":"pink","again":true}');
  assert.deepEqual(MintUi.answer(false, 'cancelled', 'x', old), { ok: false, state: 'cancelled', message: 'x', config: 'Cfg', prompt: 'pink', words: '', holding: '', number: 0, tx: '' });
  const q = { random: true, collection: { uri: 'cid://abc' } };
  assert.equal(MintUi.randomPicture(q, null), 'cid://abc');
  assert.equal(MintUi.randomPicture(q, { state: 'landed', row: 0 }), 'cid://abc#row=0');
  assert.equal(MintUi.randomPicture(q, { state: 'landed', row: null }), 'cid://abc');
  assert.equal(MintUi.randomPicture({ collection: { uri: 'cid://abc' } }, null), '');
});

test('0.12.0: a random claim on its way is taken off the page by the core alone', () => {
  const h = loadMain({ stubMode: '', activeTab: 'collections' });
  const m = h.main;
  const sent = [{ prompt: 'Skulls', random: true, sent_ms: 5, maybe: false }];
  m.takeHeldCopies({ ok: true, copies: [], sent_prompts: sent });
  m.takeHeldCopies({ ok: true, copies: [], sent_prompts: sent });
  assert.equal(m.sentMint.prompt, 'Skulls');
  m.takeHeldCopies({ ok: true, copies: [{ random: true, row: null }], sent_prompts: [] });
  assert.equal(m.sentMint, null);
});
