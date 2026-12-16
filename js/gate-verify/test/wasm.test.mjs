// SPDX-License-Identifier: MIT OR Apache-2.0
// Compares the wasm build (the Rust check()) with the JS implementation over every vector.
// Fails (never skips) if gate_wasm.wasm has not been built.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import * as g from '../src/core.mjs';
import { loadGateWasm } from '../src/wasm.mjs';

const WASM = new URL('../gate_wasm.wasm', import.meta.url);
const V = JSON.parse(readFileSync(new URL('../../../vectors/gate-vectors.json', import.meta.url)));
const u = (h) => g.unhex(h);

test('wasm check() agrees with JS on every vector', async () => {
  assert.ok(
    existsSync(WASM),
    'gate_wasm.wasm is missing; run: cargo build -p gate_wasm --target wasm32-unknown-unknown --release && cp target/wasm32-unknown-unknown/release/gate_wasm.wasm js/gate-verify/gate_wasm.wasm',
  );
  const w = await loadGateWasm(readFileSync(WASM));
  for (const c of V.check_cases) {
    const now = c.now === null ? null : BigInt(c.now);
    assert.equal(g.CODES[w.check(u(c.state), u(c.expected_binding), now)], c.outcome, c.name);
    assert.equal(g.CODES[w.check(u(c.state), u(c.expected_binding), null)], c.onchain_outcome, c.name);
  }
  for (const d of V.derivations.filter((d) => d.name.startsWith('offchain-'))) {
    const ctx = w.contextOffchain(u(d.zone_id), u(d.gate), u(d.caller_identity), u(d.purpose), u(d.app_nonce));
    assert.equal(g.hex(ctx), d.context, d.name);
    assert.equal(g.hex(w.binding(u(d.nft_program), u(d.collection), ctx)), d.binding, d.name);
  }
  for (const d of V.derivations.filter((d) => d.name.startsWith('onchain-'))) {
    const ctx = w.contextOnchain(u(d.zone_id), u(d.gate), u(d.consumer), u(d.submission_id), u(d.actor), BigInt(d.nonce));
    assert.equal(g.hex(ctx), d.context, d.name);
  }
  for (const d of V.derivations.filter((d) => d.name.startsWith('slot-'))) {
    assert.equal(g.hex(w.slotPda(u(d.gate), u(d.slot))), d.pda, d.name);
  }
});

test('wasm wrapper rejects wrong-length 32-byte inputs and oversized buffers', async () => {
  assert.ok(existsSync(WASM), 'gate_wasm.wasm is missing');
  const bytes = readFileSync(WASM);
  const w = await loadGateWasm(bytes);
  const ok32 = new Uint8Array(32).fill(1);
  const bad31 = new Uint8Array(31);
  const bad33 = new Uint8Array(33);

  assert.throws(() => w.check(new Uint8Array(0), bad31), RangeError);
  assert.throws(() => w.check(new Uint8Array(4033), ok32), RangeError);
  assert.throws(() => w.binding(bad31, ok32, ok32), RangeError);
  assert.throws(() => w.binding(ok32, bad33, ok32), RangeError);
  assert.throws(() => w.binding(ok32, ok32, bad31), RangeError);
  assert.throws(() => w.slotPda(bad31, ok32), RangeError);
  assert.throws(() => w.slotPda(ok32, bad33), RangeError);
  assert.throws(() => w.contextOnchain(bad31, ok32, ok32, ok32, ok32, 0n), RangeError);
  assert.throws(() => w.contextOnchain(ok32, ok32, ok32, ok32, bad33, 0n), RangeError);
  assert.throws(() => w.contextOffchain(bad31, ok32, new Uint8Array(1), new Uint8Array(1), ok32), RangeError);
  assert.throws(() => w.contextOffchain(ok32, ok32, new Uint8Array(3969), new Uint8Array(0), ok32), RangeError);
  assert.throws(() => w.contextOffchain(ok32, ok32, new Uint8Array(2000), new Uint8Array(2000), ok32), RangeError);

  // Raw wasm exports must also fail closed on u32 overflow / out-of-range lengths without trapping.
  const { instance } = await WebAssembly.instantiate(bytes, {});
  assert.equal(instance.exports.gate_check(0xffffffff, 0, 0n), 2);
  assert.equal(instance.exports.gate_check(4064, 0, 0n), 2);
  assert.equal(instance.exports.gate_context_offchain(0xffffffff, 1), 1);
  assert.equal(instance.exports.gate_context_offchain(1, 0xffffffff), 1);
  assert.equal(instance.exports.gate_context_offchain(3969, 0), 1);
});
