# LP-0001 integration guide: private token-gating and NFTs

This guide shows a third-party dApp or LEZ program author how to:

1. Request a **private collection-membership proof** through the Names Wallet Provider SDK
   **without requesting account access** (`membership-proof` capability only).
2. Verify that proof **in application code** (`@lp0001-nft-gate/gate-verify`, off-chain, no
   transaction and no server required).
3. Gate an action **on LEZ** in your own program (`crates/consumer_program`) and re-check an
   on-chain gated action in application code (`verifyOnchain` / `verifyOnchainUse` /
   `verifyOnchainTx`).
4. Optionally enumerate NFTs and propose NFT transfers through the Names Wallet's separate NFT
   capabilities (`nft_list`, `nft_transfers`).

Every JS snippet below is executed automatically by
[js/gate-verify/test/docs-snippets.test.mjs](../js/gate-verify/test/docs-snippets.test.mjs) against
the current exports and a fake wallet/RPC so the examples stay runnable.

All Names Wallet module calls use the Provider SDK envelope `{ success, value, error, busy? }`
returned as JSON text from Basecamp's `logos.callModuleAsync("names", method, args, cb)`.
`createMembershipClient` parses the envelope (up to two JSON-string layers) and retries `busy: true`
automatically; direct `transport.call(...)` calls in §4 parse the reply and retry on `busy`.

## 0. Setup: client and pinned configuration

Pin the gate, reference NFT program, collection `Definition` account ID, and LEZ v0.4.1 `zoneId`
(`getZoneId`, distinct from `channel_id` / `getChannelId`) in **your own configuration** — never
take them from the wallet's proof object. All four `pinned` fields are `Uint8Array(32)`.

```js
import { createMembershipClient } from '../js/wallet-shim/src/membership.mjs';
import { b58decode32, unhex } from '../js/gate-verify/src/index.mjs';

const NFT_PROGRAM_B58 = 'DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w'; // Logos reference NFT (lez-programs 1a549ea9)
const TESTNET_ZONE_ID = '52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb';

const transport = {
  call: (method, ...args) => new Promise((ok) =>
    logos.callModuleAsync('names', method, args, ok)),
};

const membership = createMembershipClient(transport, {
  retries: 6,
  backoffMs: 500,
  intervalMs: 5000,
});

// Your pinned configuration (Uint8Array(32) each), NEVER read from the proof object.
const pinned = {
  gate: b58decode32(GATE_B58),
  nftProgram: b58decode32(NFT_PROGRAM_B58),
  collection: b58decode32(COLLECTION_B58),
  zoneId: unhex(TESTNET_ZONE_ID),
};
```

In `vectors/gate-vectors.json`, derivation `slot-0` produces
`pda_b58: "FzZC7FExfZSH5F6ngYR8aWVkRdxqBv8Bqb4tvdTzYwMc"`.

## 1. Request and verify a private membership proof (no account access)

Requesting a membership proof requires **no `request_access` and no `request_nft_access`**. The
request body carries `{ program, collection, purpose, nonce, ttl }` (plus optional
`onchain: { consumer, submission_id }` for on-chain use, where `submission_id` is the consumer's
pinned 64-hex `SUBMISSION_ID`) and never includes an account, audience, or context: the wallet
fills `audience = sha256(utf8(current_caller()))` from your app's Basecamp module name, picks the
holder's private NFT account behind its own approval sheet, and returns only
`{ gate, slot, not_before, expires_at, tx_hash }` (plus `act_tx_hash` for on-chain proofs).

Key rules enforced in the snippet below:
- Generate a fresh 32-byte `nonce` with `crypto.getRandomValues(new Uint8Array(32))` and encode it
  as 64 lower-case hex with `hex(nonce)` (works in browsers and Node).
- Pass the **exact same `purpose` string** (1–120 characters, no control characters) to
  `requestMembershipProof` and (UTF-8 encoded) to `verifyOffchain`.
- Wait for `onProofStatus` to reach `ready` (or `failed`) — never read `status.proof` right after
  `requestMembershipProof`.
- Track consumed nonces before calling `verifyOffchain` so a proof cannot be replayed.

```js
import { verifyOffchain, b58decode32, hex, unhex, PLAIN } from '../js/gate-verify/src/index.mjs';

const enc = new TextEncoder();
const usedNonces = new Set();

const purposeText = 'Check in this app';
const nonceBytes = crypto.getRandomValues(new Uint8Array(32));
const nonceHex = hex(nonceBytes);

const { requestId } = await membership.requestMembershipProof({
  program: NFT_PROGRAM_B58,
  collection: COLLECTION_B58,
  purpose: purposeText,
  nonce: nonceHex,
  ttl: 3_600_000, // 1 h default; menu is 1 h / 6 h / 24 h (max 86,400,000 ms)
});

// Subscribe until the wallet finishes proving (or fails/cancels).
const finalStatus = await new Promise((resolve) => {
  const stop = membership.onProofStatus(requestId, (s) => {
    show(`Status: ${s.status}`);
    if (s.status === 'ready' || s.status === 'failed') {
      stop();
      resolve(s);
    }
  });
});

if (finalStatus.status !== 'ready') {
  show(`Not proven (${finalStatus.code}): ${finalStatus.plainMessage}`);
} else if (usedNonces.has(nonceHex)) {
  show('Refused: nonce already used');
} else {
  usedNonces.add(nonceHex);
  const v = await verifyOffchain({
    rpcUrl: 'https://testnet.lez.logos.co',
    pinned,
    proof: {
      gate: b58decode32(finalStatus.proof.gate),
      slot: unhex(finalStatus.proof.slot),
    },
    use: {
      callerIdentity: enc.encode('members_door_ui'), // your Basecamp metadata.json `name`
      purpose: enc.encode(purposeText),
      nonce: nonceBytes,
    },
  });
  show(v.name === 'OK' ? 'Valid' : PLAIN[v.name]);
}
```

Expected vector behavior (`vectors/gate-vectors.json`): for `offchain-1`, the expected binding is
`40d30a463123180a5450e676bb16d15bd2f8907866af9eb9b8bb3af426f59545` and a live gate fact with that
binding verifies `OK`. For the reference mini-app (`miniapp/test/logic.test.mjs`), a valid proof
for `fact-ttl0` (`not_before = 1763500200000`, `expires_at = 1763503800000`) renders
`Holder of Door Pass, until 2025-11-18T22:10:00Z.` alongside `Does not reveal: Which NFT, which account.`

For QML Basecamp apps running under Qt's V4 engine (no `BigInt`, `TextEncoder`, or WebCrypto), see
the worked example in [miniapp/basecamp/README.md](../miniapp/basecamp/README.md) and
[miniapp/basecamp/qml/verify.mjs](../miniapp/basecamp/qml/verify.mjs).

## 2. Re-checking an on-chain gated action in app code

Use `verifyOnchain` to verify an on-chain `Act` transaction in application code. Pass `eventsUrl`
when an LEZ indexer serving `getEvents` is available (preferred: reads `Gated`, checks emitter and
`submissionId`, and cross-checks `getTransactionReceipt` + `getTransaction` on `rpcUrl`); omit
`eventsUrl` to fall back to `verifyOnchainTx` on a standalone sequencer (requires
`getTransactionReceipt(...).success === true` and scans up to 1,024 consumer nonces, attaching
`v.note = NO_INDEXER_NOTE`).

```js
import { verifyOnchain, b58decode32, unhex, PLAIN } from '../js/gate-verify/src/index.mjs';

const v = await verifyOnchain({
  rpcUrl: 'https://testnet.lez.logos.co',
  eventsUrl: INDEXER_URL, // omit when querying a standalone sequencer without getEvents
  pinned,
  proof: {
    gate: b58decode32(walletProof.gate),
    slot: unhex(walletProof.slot),
  },
  consumer: b58decode32(CONSUMER_B58),
  submissionId: unhex(SUBMISSION_ID_HEX),
  txHash: unhex(ACT_TX_HASH_HEX),
});

show(v.name === 'OK' ? `Valid (${v.gated?.actor ?? 'no-indexer'})` : PLAIN[v.name]);
```

**Requesting an on-chain proof from the wallet:** pass
`onchain: { consumer: CONSUMER_B58, submission_id: SUBMISSION_ID_HEX }` to
`membership.requestMembershipProof(...)`, where `submission_id` is the consumer's pinned 64-hex
`SUBMISSION_ID` (normalised to lower-case by `js/wallet-shim`; no third field is accepted).
Standalone CLI flows can also use `gate-cli prove` and `gate-cli act` (or paste a proof / `Act` tx
hash into `miniapp/web/`).

## 3. Gating an action in your own LEZ program

Copy the two-handler pattern from [crates/consumer_program/src/lib.rs](../crates/consumer_program/src/lib.rs):

1. **Pin five deploy-time constants** (`option_env!` with `#[cfg(target_os = "zkvm")] const _: () = assert!(...)`
   and deploy immutable):
   - `LP0001_GATE`: the immutable gate program ID.
   - `LP0001_NFT_PROGRAM`: `DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w` (hex).
   - `LP0001_COLLECTION`: the reference NFT `Definition` account ID you gate on.
   - `LP0001_SUBMISSION_ID`: your 32-byte submission / application identifier.
   - `LP0001_ZONE_ID`: `getZoneId` (never `getChannelId`).
2. **In `act` (root handler):**
   - Assert `input.is_authorized()` (otherwise panic `Outcome::NotAuthorized`).
   - Assert `state.pending.is_none()`, set `pending = Some(slot)`.
   - Send `GateMessage::ReadState` to `Actor::new(for_public_pda(&GATE, &PdaSeed::new(slot)), GATE)`,
     explicitly inserting `input.receiver` into `SyncMessage::grants` so the gate returns your
     grant via `.with_lent_grant(input)`.
3. **In `gate_reply`:**
   - Assert `input.from == Some(slot_actor(&slot))` and `input.is_authorized()`.
   - Recompute `expected_binding(consumer, actor, state.nonce)` using `gate_core::context_onchain`
     and `gate_core::binding`.
   - Call `gate_core::check_detailed(&reply.state, &expected, None)` (no clock argument; the
     sequencer enforces time via the validity window).
   - On `(Outcome::Ok, Some(fact))`: run your gated action, emit `Gated { submission_id, slot, actor, nonce, expires_at }`,
     increment `state.nonce` (clearing `pending: None`), and attach
     `.try_timestamp_window(fact.not_before..fact.expires_at)`.
   - On any other outcome, panic with `code.name()` so the transaction reverts atomically.

**Serialize concurrent `Act`s per acting account:** `ConsumerState.nonce` is a single counter per
`(actor, consumer)`. Two concurrent `Prove`→`Act` flows for the same acting account race: once the
first `Act` increments `nonce`, the second fails closed with `BINDING_MISMATCH`.

## 4. Optional: showing and sending NFTs through Names Wallet

If your app also displays or transfers NFTs (separate capabilities from `membership-proof` —
neither grants the other):

### 4.1 Enumerate NFTs and check plain membership (`request_nft_access`)

Public accounts are returned as `Public/<id>`; private accounts are returned only as per-app
handles (`Private/~<40 hex>`), never raw account IDs.

```js
async function callNames(method, ...args) {
  for (let attempt = 0; attempt < 6; attempt++) {
    const r = JSON.parse(await transport.call(method, ...args));
    if (r.busy) {
      await new Promise((ok) => setTimeout(ok, 100 * (attempt + 1)));
      continue;
    }
    if (!r.success) throw new Error(r.error ?? `${method} failed`);
    return r.value;
  }
  throw new Error(`${method}: wallet stayed busy`);
}

const ask = await callNames('request_nft_access', 'Show your collectibles');
let granted;
if (ask.state === 'approved') {
  granted = await callNames('granted_nfts');
} else {
  const id = ask.request;
  while (!granted) {
    const r = await callNames('nft_request_status', id);
    if (r.state === 'done' || r.state === 'approved') {
      granted = await callNames('granted_nfts');
    } else if (['failed', 'rejected', 'expired', 'cancelled'].includes(r.state)) {
      throw new Error(`NFT access ${r.state}`);
    } else {
      await new Promise((ok) => setTimeout(ok, 10));
    }
  }
}

const rows = granted.nfts.map((n) =>
  `${n.collection?.name ?? n.definition}: ${n.token} (${n.print_balance ?? 1}) on ${n.account}`);
const check = await callNames('nft_membership', NFT_PROGRAM_B58, COLLECTION_B58);
show(rows, `member=${check.member} count=${check.count}`);
```

### 4.2 Propose an NFT transfer (`request_nft_transfers` + `propose_nft_transfer`)

Transfer consent is a separate capability (`nft_transfers`). Poll `nft_request_status` until
`state === 'done'` before reading `tx`.

```js
const grant = await callNames('request_nft_transfers', 'Send a Door Pass to alice');
if (grant.state !== 'approved' && grant.request) {
  while (true) {
    const s = await callNames('nft_request_status', grant.request);
    if (s.state === 'done' || s.state === 'approved') break;
    if (['failed', 'rejected', 'expired', 'cancelled'].includes(s.state)) {
      throw new Error(`NFT transfer grant ${s.state}`);
    }
    await new Promise((ok) => setTimeout(ok, 10));
  }
}

const proposal = await callNames(
  'propose_nft_transfer',
  NFT_PROGRAM_B58,
  granted.nfts[0].account,
  'alice',
  'Send 1 Door Pass to alice',
);

let finalTx = null;
while (!finalTx) {
  const status = await callNames('nft_request_status', proposal.request);
  if (status.state === 'done') finalTx = status.tx;
  else if (['failed', 'rejected', 'expired', 'cancelled'].includes(status.state)) {
    throw new Error(`Transfer ${status.state}: ${status.error ?? ''}`);
  } else {
    await new Promise((ok) => setTimeout(ok, 10));
  }
}
show(`Sent. Transaction ${finalTx}`);
```

### 4.3 Receiving an NFT

There is no provider call to receive an NFT: the recipient initializes a holding for the collection
in Names Wallet (`InitializeHolding { definition }`) and claims incoming credits there. Once
claimed, `granted_nfts()` lists it.

## 5. What to distrust

- **The LEZ RPC is trusted fully for off-chain checks:** LEZ v0.4.1 block headers have no state
  root (`lez/common/src/block.rs:41-45`), so app code cannot verify slot state or timestamps
  against a header. Use your own node where possible.
- **Logos's reference NFT program (`DCRRy1…mw6w`) is mutable:** Logos holds its upgrade key. See
  [docs/DESIGN.md](DESIGN.md#security-assumptions-and-trust).
- **Never trust `pinned` fields from the proof object:** `gate`, `nftProgram`, `collection`, and
  `zoneId` must come from your own configuration.
- **Never pass `audience` or `callerIdentity` to the wallet:** the wallet computes `audience` from
  your app's module identity; `js/wallet-shim` refuses requests containing wallet-owned fields.
- **Always enforce single-use nonces:** mark each issued off-chain `nonce` consumed before or upon
  accepting a proof so the same proof cannot be replayed.
