# gate-verify (JS)

Checks an LP-0001 membership proof in application code. No transaction is sent and no server of
yours is in the path. It runs the same `check()` as the on-chain consumer (`crates/gate_core`),
pinned to it by `vectors/gate-vectors.json`, `vectors/act-tx-vector.json`, and
`vectors/gated-event-vector.json`.

## What it trusts — read this first

- **The LEZ sequencer RPC it reads, fully.** The answer (the slot's state, the chain time, the
  `Act` transaction/receipt, and that the gate account runs the pinned immutable image) is whatever
  that RPC says. A lying or stale RPC can show a fact that does not exist, hide a newer one, or
  freeze block time inside a window. A LEZ v0.4.1 `BlockHeader` has **no state root**
  (`lez/common/src/block.rs:41-45`: `block_id` u64 at `0..8`, `prev_block_hash` `8..40`, `hash`
  `40..72`, `timestamp` u64 at `72..80`), so nothing here can cryptographically verify the RPC's
  answer. Use your own node where possible. Several independent RPCs reduce trust; they do not
  remove it.
- **The LEZ indexer RPC (`eventsUrl`) for `verifyOnchainUse`**, for the `Act` transaction's
  `Gated` event (acting account and nonce). The record's `program_account_id` is the **emitting
  program** (LEZ sets it to `actor.program_account_id`), so the lookup filters by tx hash, event
  selector, and pinned consumer program id, and re-checks every record's emitter, tx hash,
  selector, and `submission_id` — plus cross-checks `getTransactionReceipt` (`success: true`) and
  `getTransaction` on the sequencer `rpcUrl`. A lying indexer paired with a lying sequencer can
  still forge events; use your own node.
- **The sequencer**: it verified the ZK proof, commitment root, nullifiers, and validity window
  when it included `Prove`, and its clock stamps block timestamps.
- **Logos's upgrade key on the reference NFT program**: `DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w`
  is deployed mutable (see [docs/DESIGN.md](../../docs/DESIGN.md)).
- RISC Zero 3.1.0 receipts, the LEZ v0.4.1 privacy circuit, and SHA-256.

The ZK receipt is not re-verified here: the prover chooses the commitment root, only the sequencer
checks that the root is valid and the nullifiers are unspent, and no RPC exposes a Merkle-proof
check for those.

## What a verifier needs

| Input | Type in JS API | Where it comes from |
|---|---|---|
| `pinned.gate` | `Uint8Array(32)` | Your configuration (the pinned, immutable gate) — never trusted from the proof object |
| `pinned.nftProgram` | `Uint8Array(32)` | Your configuration: Logos's deployed reference NFT program (`DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w` on official LEZ v0.4.1 testnet, `lez-programs` commit `1a549ea9`) |
| `pinned.collection` | `Uint8Array(32)` | Your configuration: the reference NFT `Definition` account id you gate on |
| `pinned.zoneId` | `Uint8Array(32)` | Your configuration: the LEZ v0.4.1 zone id (`getZoneId`, `52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb` on official testnet — distinct from `channel_id` / `getChannelId`) |
| `use.callerIdentity` | `Uint8Array` | UTF-8 bytes of how the wallet's provider names your app (the wallet hashes it as the off-chain `audience`) |
| `use.purpose`, `use.nonce` | `Uint8Array`, `Uint8Array(32)` | Your own: UTF-8 purpose bytes (matching what you sent to the wallet) and 32 random bytes you issued for this session |
| `proof` | `{ gate: Uint8Array(32), slot: Uint8Array(32) }` | Converted from the wallet's `{ gate, slot, not_before, expires_at, tx_hash }` via `b58decode32(walletProof.gate)` and `unhex(walletProof.slot)` |
| Chain state | read over RPC | The slot's gate actor state (`getAccountView`) and the latest block's timestamp (`getLastBlockId`, `getBlock` bytes `72..80`) |

There is no on-chain ownership set to read: nothing on chain lists or commits to a collection's
holders. The chain state a verifier reads is the slot PDA's `Fact`.

## Off-chain verification

```js
import { verifyOffchain, b58decode32, unhex, PLAIN } from '@lp0001-nft-gate/gate-verify';

const enc = new TextEncoder();
const pinned = {
  gate: b58decode32(GATE_B58),
  nftProgram: b58decode32('DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w'),
  collection: b58decode32(COLLECTION_B58),
  zoneId: unhex('52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb'),
};
const nonce = crypto.getRandomValues(new Uint8Array(32)); // issue before asking the wallet
const v = await verifyOffchain({
  rpcUrl: 'https://testnet.lez.logos.co',
  pinned,
  proof: { gate: b58decode32(walletProof.gate), slot: unhex(walletProof.slot) },
  use: {
    callerIdentity: enc.encode('members_door_ui'),
    purpose: enc.encode('Check in this app'),
    nonce,
  },
});
// v.name: OK | NO_FACT | MALFORMED | BINDING_MISMATCH | NOT_YET_VALID | EXPIRED | RPC_UNAVAILABLE
show(v.name === 'OK' ? 'Valid' : PLAIN[v.name], `read from ${v.rpc}, which is trusted for this answer`);
// Mark `nonce` used so the same proof cannot be replayed.
```

Accept a fact only for a nonce you issued and have not already consumed; re-read the same slot
until expiry to check that the fact has not been superseded. Do not hand out a reusable pass key.

## Re-checking an on-chain use

Use `verifyOnchain` (which calls `verifyOnchainUse` whenever `eventsUrl` is provided, and falls
back to `verifyOnchainTx` when no indexer is available):

```js
import { verifyOnchain, b58decode32, unhex, PLAIN } from '@lp0001-nft-gate/gate-verify';

const v = await verifyOnchain({
  rpcUrl: 'https://testnet.lez.logos.co',
  eventsUrl: INDEXER_URL, // omit for the 1024-Act no-indexer fallback (verifyOnchainTx)
  pinned,
  proof: { gate: b58decode32(walletProof.gate), slot: unhex(walletProof.slot) },
  consumer: b58decode32(CONSUMER_B58),
  submissionId: unhex(SUBMISSION_ID_HEX),
  txHash: unhex(ACT_TX_HASH_HEX),
});
show(v.name === 'OK' ? 'Valid' : PLAIN[v.name], v.note ?? `actor ${v.gated?.actor}`);
```

- **With an indexer (`verifyOnchainUse`):** reads the `Act` transaction's `Gated` event via
  `getEvents` on `eventsUrl`, validates the emitting `program_account_id`, `tx_hash`, selector,
  `submission_id`, and `slot`, then checks `getTransactionReceipt` (`success === true`) and
  cross-checks `getTransaction` on the **sequencer** `rpcUrl` (never `eventsUrl`), and finally
  verifies the slot fact and block time on `rpcUrl`. The verdict includes
  `gated: { actor, nonce, blockId }`. A reverted `Act` or mismatched event is refused.
- **Without an indexer (`verifyOnchainTx`):** a standalone sequencer has no `getEvents`. This
  fallback fetches the LEZ v0.4.1 `Act` via `getTransaction` on `rpcUrl`, decodes `{ actor, consumer, slot }`
  with `decodeActTransaction`, **requires** `getTransactionReceipt(...).success === true` on
  `rpcUrl`, reads `(actor, consumer)` state (`decodeConsumerState`, exact 9-byte `None` or 41-byte
  `Some`), reads the slot once (`getAccountView`: empty → `NO_FACT`, non-empty undecodable →
  `MALFORMED`), and scans downward up to 1,024 nonces below `state.nonce` for a matching binding.
  - **Stated limit:** because `ConsumerMessage::Act { slot }` omits the consumer nonce, this
    fallback proves that `txHash` was an applied `Act` on `slot` by `actor` and that *some* recent
    `Act` (within the last 1,024) by `actor` matches the live fact — **not** that `txHash` itself
    produced the live fact. If `actor` performs more than 1,024 `Act`s while a pass is live, valid
    proofs return `BINDING_MISMATCH`. Every verdict from `verifyOnchainTx` carries
    `note: NO_INDEXER_NOTE` stating this limit plainly. Prefer `verifyOnchainUse` whenever an
    indexer is available.

## Outcome codes

`OK` (0), `NO_FACT` (1), `MALFORMED` (2), `BINDING_MISMATCH` (3), `NOT_YET_VALID` (4),
`EXPIRED` (5), `NOT_AUTHORIZED` (6, consumer only), `RPC_UNAVAILABLE` (7, library only),
`NOT_A_MEMBER` (8, wallet only). A non-member never reaches a verifier: the wallet refuses before
submitting. Wrong collection, wrong context, wrong `proof.gate`, and "a newer proof replaced it"
all return `BINDING_MISMATCH` because the slot's 32-byte `binding` is opaque.

## Tests

Build `gate_wasm.wasm` first (`wasm.test.mjs` fails rather than skips if the `.wasm` is absent),
then run all tests (including `docs-snippets.test.mjs`, which runs every JS snippet in this README
and [docs/INTEGRATION-GUIDE.md](../../docs/INTEGRATION-GUIDE.md)):

```sh
cargo build -p gate_wasm --target wasm32-unknown-unknown --release
cp target/wasm32-unknown-unknown/release/gate_wasm.wasm js/gate-verify/gate_wasm.wasm
node --test js/gate-verify/test/*.test.mjs
```
