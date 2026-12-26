// SPDX-License-Identifier: MIT OR Apache-2.0
// The off-chain binding an app's verifier rebuilds (sdk/gate/verify.mjs) for fixed testnet
// inputs. The Pioneers helper 0.4.0 (client/src/ops.rs `offchain_binding_matches_the_js_verifier_
// for_fixed_testnet_inputs`) and core 0.7.0 (sdk.rs `the_binding_matches_the_js_verifier`) pin
// the same values: the wallet binds the app's module name, the purpose and the nonce exactly as
// the app sent them, so a purpose with edge spaces or a leading '-' is not trimmed.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import * as V from '../verify.mjs';

const ZONE = '52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb';
const GATE = '2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je';
const NFT = 'DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w';
const COLLECTION = 'BbxXG4eshE44L9CyyRfvGp9Cf8RucgEMoaNBWgDJk4mb';
const NONCE = '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0';

const CASES = [
  {
    app: 'my_club_ui',
    purpose: "Open the members' lounge",
    context: '7e80cd83b35827627f96954b27ea733893ff1bbe02dc26853bb3ead81f028920',
    binding: 'b6c855b0809a3589f25b09f825952bec1361f144c46bff5b1fd276e71931154d',
  },
  {
    app: 'my_club_ui',
    purpose: '  -Open the lounge, ünïcode ✓ ',
    context: '64c8aa775f7081cd045a22c30d843ccac2b7cb4c613700eb8b3d269f6059261e',
    binding: '7e2d78ab7e6d1a3d5159884c9a92b05b31abdec98e699a29141ec97b2368a967',
  },
  {
    app: 'other_ui',
    purpose: "Open the members' lounge",
    context: '0d0128b06c5af9b4e85ccaa9c7a19b045a4c6a7987c2f57837126d11b1b7a822',
    binding: '0fe9a5f68ccd79f1a90f249a28b4306f791d78f920b0036cd4e73107617e865c',
  },
];

function derive(app, purpose) {
  const ctx = V.contextOffchain(
    V.unhex(ZONE), V.b58decode32(GATE), V.utf8(app), V.utf8(purpose), V.unhex(NONCE));
  return { context: V.hex(ctx), binding: V.hex(V.binding(V.b58decode32(NFT), V.b58decode32(COLLECTION), ctx)) };
}

test('the JS verifier rebuilds the binding the wallet writes, for fixed testnet inputs', () => {
  for (const c of CASES) {
    assert.deepEqual(derive(c.app, c.purpose), { context: c.context, binding: c.binding }, `${c.app} ${JSON.stringify(c.purpose)}`);
  }
});

test('a trimmed purpose binds something else', () => {
  assert.notEqual(derive('my_club_ui', '-Open the lounge, ünïcode ✓').binding, CASES[1].binding);
});
