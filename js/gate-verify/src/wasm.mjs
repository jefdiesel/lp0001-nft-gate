// SPDX-License-Identifier: MIT OR Apache-2.0
// Loader for the wasm build of gate_core (crates/gate_wasm), the same Rust check() the guests
// run. Build with:
//   cargo build -p gate_wasm --target wasm32-unknown-unknown --release
//   cp target/wasm32-unknown-unknown/release/gate_wasm.wasm js/gate-verify/gate_wasm.wasm

const OUT_FROM_END = 32;

function assertBytes(name, data) {
  if (!(data instanceof Uint8Array)) {
    throw new TypeError(`${name}: expected Uint8Array`);
  }
}

function assertBytes32(name, data) {
  assertBytes(name, data);
  if (data.length !== 32) {
    throw new RangeError(`${name}: expected 32 bytes, got ${data.length}`);
  }
}

/** Instantiate from bytes (node: fs.readFileSync; browser: fetch(...).arrayBuffer()). */
export async function loadGateWasm(bytes) {
  const { instance } = await WebAssembly.instantiate(bytes, {});
  const x = instance.exports;
  const mem = () => new Uint8Array(x.memory.buffer);
  const base = () => Number(x.gate_buf());
  const len = Number(x.gate_buf_len());
  if (!Number.isInteger(len) || len <= OUT_FROM_END) {
    throw new RangeError(`invalid wasm buffer length ${len}`);
  }
  const inputCap = len - OUT_FROM_END;
  const write = (at, data) => {
    assertBytes('data', data);
    if (!Number.isInteger(at) || at < 0 || at + data.length > inputCap) {
      throw new RangeError(`wasm write [${at}..${at + data.length}) exceeds input capacity ${inputCap}`);
    }
    mem().set(data, base() + at);
  };
  const result = () => mem().slice(base() + inputCap, base() + len);
  return {
    check(state, expected, nowMs = null) {
      assertBytes('state', state);
      assertBytes32('expected', expected);
      if (32 + state.length > inputCap) throw new RangeError('state too large');
      write(0, expected);
      write(32, state);
      const has = nowMs === null || nowMs === undefined ? 0 : 1;
      return x.gate_check(state.length, has, BigInt(has ? nowMs : 0));
    },
    binding(nft, collection, ctx) {
      assertBytes32('nft', nft);
      assertBytes32('collection', collection);
      assertBytes32('ctx', ctx);
      write(0, nft); write(32, collection); write(64, ctx);
      if (x.gate_binding() !== 0) throw new Error('gate_binding failed');
      return result();
    },
    contextOffchain(zone, gate, callerIdentity, purpose, nonce) {
      assertBytes32('zone', zone);
      assertBytes32('gate', gate);
      assertBytes('callerIdentity', callerIdentity);
      assertBytes('purpose', purpose);
      assertBytes32('nonce', nonce);
      if (96 + callerIdentity.length + purpose.length > inputCap) {
        throw new RangeError('contextOffchain inputs exceed wasm buffer capacity');
      }
      write(0, zone); write(32, gate); write(64, nonce);
      write(96, callerIdentity); write(96 + callerIdentity.length, purpose);
      if (x.gate_context_offchain(callerIdentity.length, purpose.length) !== 0) throw new Error('gate_context_offchain failed');
      return result();
    },
    contextOnchain(zone, gate, consumer, submissionId, actor, nonce) {
      assertBytes32('zone', zone);
      assertBytes32('gate', gate);
      assertBytes32('consumer', consumer);
      assertBytes32('submissionId', submissionId);
      assertBytes32('actor', actor);
      [zone, gate, consumer, submissionId, actor].forEach((v, i) => write(i * 32, v));
      if (x.gate_context_onchain(BigInt(nonce)) !== 0) throw new Error('gate_context_onchain failed');
      return result();
    },
    slotPda(gate, slot) {
      assertBytes32('gate', gate);
      assertBytes32('slot', slot);
      write(0, gate); write(32, slot);
      if (x.gate_slot_pda() !== 0) throw new Error('gate_slot_pda failed');
      return result();
    },
  };
}
