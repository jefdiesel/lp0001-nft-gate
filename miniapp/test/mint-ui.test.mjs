// SPDX-License-Identifier: MIT OR Apache-2.0
// 0.10.5: the faucet's refusals in plain words, on the first step and on the claim page.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as MintUi from '../basecamp/qml/mint_ui.mjs';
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
