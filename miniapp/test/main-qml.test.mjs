// SPDX-License-Identifier: MIT OR Apache-2.0
// Main.qml's own functions, run in node with a fake module bridge (see main-qml-harness.mjs).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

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
