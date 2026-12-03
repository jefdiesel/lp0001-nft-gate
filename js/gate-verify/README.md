# gate-verify (JS)

Checks an LP-0001 membership proof in application code. No transaction is sent and no
server of yours is in the path. It runs the same `check()` as the on-chain consumer
(`crates/gate_core`), pinned to it by `vectors/gate-vectors.json`.

## What it trusts — read this first

- **The LEZ RPC it reads, fully.** The answer (the slot's state, the chain time, and that the
  gate account runs the pinned immutable image) is whatever that RPC says. A lying RPC can show
  a fact that does not exist or hide a newer one. An LEZ block header has no state root
  (LEZ v0.4.1 `lez/common/src/block.rs`: id u64 at 0..8, prev_hash 8..40, hash 40..72,
  timestamp u64 at 72..80 — confirmed live), so nothing here can check the RPC.
  Use the user's own node. Several independent RPCs reduce the trust; they do not remove it.
- **The LEZ indexer RPC it reads for `verifyOnchainUse`**, for the Act transaction's
  `Gated` event: which transaction gated, the acting account and the nonce in the event.
  The record's `program_account_id` is the **emitting program** (LEZ sets it to
  `actor.program_account_id`), so the lookup filters by tx hash, event selector and the
  consumer program id, and the client checks each record's emitter again. A lying indexer
  can still substitute a different event; use your own node.
- **The sequencer**: it verified the proof, the commitment root and the nullifiers when it
  included the gate's transaction, and its clock is the time the window is judged by.
- RISC Zero receipts, the LEZ privacy circuit, SHA-256.

The receipt is not re-verified here. It is not load-bearing: the prover chooses the commitment
root, only the sequencer checks it is real, and no RPC answers "is this root known" or "is this
nullifier spent" (spec §3.2).

## What a verifier needs

| Input | Where it comes from |
|---|---|
| `gate` | your configuration (the pinned, immutable gate) — never the proof object |
| `nftProgram` | your configuration: the `lez_nft` v3 program the gate is pinned to (`7vU4ESwYdZC7TjBV6gmyP9TfLZHYm9qRLce5JcfRx3po` on official v0.4.1 testnet) |
| `collection` | your configuration: the 32-byte `lez_nft` v3 collection id you gate on |
| `zoneId` | your configuration: the zone id (`getZoneId`, distinct from `channelId` / `getChannelId`; official v0.4.1 testnet `52a0e231…bcb`) |
| `callerIdentity` | how the wallet's provider names your app (the wallet puts its hash in the audience) |
| `purpose`, `nonce` | your own: a purpose string and 32 random bytes you issued for this session |
| `proof.slot` | the wallet's proof object `{ gate, slot, not_before, expires_at, tx_hash }` |
| chain state | the slot's gate actor state (`getAccountView`) and the latest block's timestamp (`getLastBlockId`, `getBlock`) |

There is no ownership set to read: nothing on chain commits to the holders of a collection.
The chain state a verifier reads is the slot.

## Use

```js
import { verifyOffchain, b58decode32, PLAIN } from '@lez-nft-gate/gate-verify';

const pinned = { gate, nftProgram, collection, zoneId };        // Uint8Array(32) each
const nonce = crypto.getRandomValues(new Uint8Array(32));        // issue, then ask the wallet
const v = await verifyOffchain({
  rpcUrl: 'https://testnet.lez.logos.co',
  pinned,
  proof,                                                          // from the wallet
  use: { callerIdentity, purpose: new TextEncoder().encode('Check in'), nonce },
});
// v.name: OK | NO_FACT | MALFORMED | BINDING_MISMATCH | NOT_YET_VALID | EXPIRED | RPC_UNAVAILABLE
show(v.name === 'OK' ? 'Valid' : PLAIN[v.name], `read from ${v.rpc}, which is trusted for this answer`);
// then mark `nonce` used
```

Accept a fact only for a nonce you issued; re-read the same slot until expiry to see the fact
is still current. Do not hand out a reusable pass key.

## Re-checking an on-chain use

`verifyOnchainUse({ rpcUrl, eventsUrl, pinned, proof, consumer, submissionId, txHash, fetchFn })`
reads the Act transaction's `Gated` event over the LEZ indexer RPC and takes the acting
account and nonce **from that event**, not from its caller. `eventsUrl` defaults to
`rpcUrl`; use a node or proxy that serves both the indexer's `getEvents` and the
sequencer's `getAccountView`/`getLastBlockId`/`getBlock` methods, or pass the two URLs
separately. `txHash` is the 32-byte hash of the `Act` transaction. A transaction with no
`Gated` event for this consumer and submission id answers `NO_FACT`; an event from another
program or another pass answers `NO_FACT` or `BINDING_MISMATCH` respectively. The emitter
is checked against the pinned consumer in the RPC filter and again on every record. The
result includes `gated: { actor, nonce, blockId }` as read.

### When no indexer serves events

A standalone sequencer has no `getEvents`. Both verifiers fall back to the Act transaction:
`verifyOnchainTx({ rpcUrl, pinned, proof, submissionId, txHash, consumer, fetchFn, actTx })`
reads it with `getTransaction`, takes the acting account, consumer program and slot from the
decoded root message, and checks the block's reverted flag. The consumer's current state at
`(actor, consumer)` is read with `getAccountView`; the nonce is found by matching the slot
fact's binding against contexts for the last 1024 nonces below that state, starting at the
most recent. No match answers `BINDING_MISMATCH`: "no matching nonce in the last 1024 Acts by
this account". Where an indexer is also available, the event and the transaction must agree.

This path shows that the acting account made an Act and that a live pass exists. It cannot tell
which of several Acts by that account produced the current pass: a new proof overwrites the
same slot. It trusts the sequencer's transaction, block and state reads, and the pinned
consumer and gate programs. `gate-cli verify` uses this path automatically when `getEvents`
is unavailable; `--events-url` still selects an indexer for the event path.

## Outcome codes

`OK` 0, `NO_FACT` 1, `MALFORMED` 2, `BINDING_MISMATCH` 3, `NOT_YET_VALID` 4, `EXPIRED` 5,
`NOT_AUTHORIZED` 6 (consumer only), `RPC_UNAVAILABLE` 7 (library only), `NOT_A_MEMBER` 8
(wallet only). A non-member never reaches a verifier: the wallet sends nothing.
Wrong collection, wrong context and "a newer proof replaced it" share `BINDING_MISMATCH`:
the fact is opaque.

## Tests

`node --test test/*.test.mjs` — vectors, observed chain PDA, check cases, T10 consumer cases,
RPC flows against a fake RPC. `test/wasm.test.mjs` compares the wasm build with this code and
is skipped until `gate_wasm.wasm` is built (RUN-AFTER-3AM.txt).
