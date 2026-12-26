# Wallet integration: the `membership-proof` capability

This document describes the canonical wire protocol between a third-party dApp and the **Names
Wallet** (`names` core module; [jefdiesel/logos-names](https://github.com/jefdiesel/logos-names) main,
`docs/wallet/NFT.md` and `docs/wallet/PROVIDER-SDK.md`) for private LP-0001 collection-membership proofs.

The dApp-side client lives here in [js/wallet-shim/src/membership.mjs](../js/wallet-shim/src/membership.mjs)
(`createMembershipClient`), tested in
[js/wallet-shim/test/membership.test.mjs](../js/wallet-shim/test/membership.test.mjs) against the
wallet's `app_view()` wire shapes.

All module calls use the Names Wallet Provider SDK envelope
`{ "success": bool, "value": ..., "error": string | null, "busy"?: true }` returned as JSON text
over Basecamp's `logos.callModuleAsync("names", method, args, cb)`. Every app must retry on
`busy: true`; `createMembershipClient` handles envelope parsing (up to 2 JSON-string layers) and
busy retries automatically.

## 1. A standalone capability (`membership_proof`)

- Grant name: `membership_proof`, granted on the first approved proof and shown/revoked
  individually per dApp, completely separate from `request_access`, `nft_list`, and
  `nft_transfers`. Neither grants the other.
- Requesting a membership proof requires **no account access**. An app holding only
  `membership_proof` cannot learn any account address, balance, holding, token type, commitment, or
  nullifier, cannot enumerate accounts or NFTs, and cannot propose transactions.

## 2. Module methods (for any app)

| Method | Arguments | Reply `value` |
|---|---|---|
| `request_membership_proof(request_json)` | JSON string `{ program, collection, purpose, nonce, ttl?, onchain? }` (rules below) | `{ "request": "<id>", "state": "awaiting-approval" }` |
| `membership_proof_status(request_id)` | Request ID string (only the requesting app can read it; `nft_request_status(request_id)` also returns it) | Canonical `app_view()` record (below) |
| `cancel_membership_proof(request_id)` | Request ID string; allowed while `awaiting-approval`, `checking`, or `proving` (until `sending`) | `app_view()` record with `state: "cancelled"` and `status: { "state": "cancelled" }` |

### Request schema (`request_json`)

- `program` (required): base58 32-byte account ID of a listed NFT program (on official LEZ v0.4.1
  testnet `lez-testnet` home zone, Logos's deployed reference NFT program
  `DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w` is built in automatically).
- `collection` (required): base58 32-byte `Definition` account ID.
- `purpose` (required): plain text, **1 to 120 characters** (`MAX_PURPOSE = 120`), no control
  characters (`provider_proof.rs`, `js/wallet-shim`).
- `nonce` (required): 64 lower-case hex characters (32 random bytes issued by the app for this
  session).
- `ttl` (optional in wallet, required in `js/wallet-shim`): positive integer milliseconds, default
  `3_600_000` (1 h), at most `86_400_000` (24 h); mapped to `[1 h, 6 h, 24 h]`.
- `onchain` (optional): `{ "consumer": "<base58>", "submission_id": "<64 lowercase hex>" }`, where
  `submission_id` is the consumer's pinned `SUBMISSION_ID` (part of the on-chain context and
  binding). `js/wallet-shim` requires both fields, normalises `submission_id` to lower-case hex,
  and refuses any third field (older wallet builds without on-chain support returned
  `"on-chain use isn't built in this wallet yet: ask for an off-chain proof (no `onchain`)"`).
- **No wallet-owned fields:** there is no field for an account, actor, audience, caller identity,
  or context. Names Wallet refuses any unknown field; `js/wallet-shim` throws immediately on
  `audience`, `callerIdentity`, `caller_identity`, `account`, `actor`, or `context`, and strips
  other unknown keys before sending.

### Canonical status record (`app_view()`)

`membership_proof_status(request_id)` returns the nested `app_view()` structure produced by Names
Wallet (`basecamp-module/rust-lib/src/provider_proof.rs`):

```json
{
  "request": "<request id>",
  "kind": "membership_proof",
  "state": "pending | approved | done | failed | rejected | expired | cancelled",
  "collection": "<base58>",
  "status": {
    "state": "awaiting-approval | checking | proving | sending | waiting-for-block | ready | failed | rejected | expired | cancelled",
    "elapsed_seconds": 90,
    "proof": {
      "gate": "<base58>",
      "slot": "<64 lowercase hex>",
      "not_before": 1763500200000,
      "expires_at": 1763503800000,
      "tx_hash": "<64 lowercase hex>"
    },
    "code": "NOT_A_MEMBER | FEE_RESERVE | ACCOUNT_BUSY | OUT_OF_WINDOW | PROVER_OUT_OF_MEMORY | RPC_UNREACHABLE | GATE_NOT_PINNED | UNEXPECTED_OUTCOME",
    "plain_message": "plain words, never the wallet's own text"
  },
  "created": 1763500200000,
  "expires": 1763500800000
}
```

Fields inside `status` depend on `status.state`:

| Top-level `state` | `status` object | `js/wallet-shim` `toStatus()` output |
|---|---|---|
| `pending` | `{ "state": "awaiting-approval" }` | `{ status: "awaiting-approval" }` |
| `approved` | `{ "state": "checking" }` | `{ status: "checking" }` |
| `approved` | `{ "state": "proving", "elapsed_seconds": <n> }` | `{ status: "proving", elapsedSeconds: <n> }` |
| `approved` | `{ "state": "sending" }` | `{ status: "sending" }` |
| `approved` | `{ "state": "waiting-for-block" }` | `{ status: "waiting-for-block" }` |
| `done` | `{ "state": "ready", "proof": { gate, slot, not_before, expires_at, tx_hash } }` | `{ status: "ready", proof }` (fails closed with `UNEXPECTED_OUTCOME` if any required proof field is missing or invalid; strips unexpected fields and reports them in `dropped`) |
| `failed` | `{ "state": "failed", "code": "<CODE>", "plain_message": "..." }` | `{ status: "failed", code, plainMessage }` (unknown codes collapse to `UNEXPECTED_OUTCOME`) |
| `rejected` | `{ "state": "rejected" }` | `{ status: "failed", code: "REJECTED", plainMessage }` |
| `expired` | `{ "state": "expired" }` | `{ status: "failed", code: "EXPIRED", plainMessage }` |
| `cancelled` | `{ "state": "cancelled" }` | `{ status: "failed", code: "CANCELLED", plainMessage }` |

`proof` is present only when `status.state === "ready"` (an optional `act_tx_hash` is also allowed
by `sanitizeProof` for on-chain requests). **Nothing returned to the app reveals an
account ID, handle, balance, holding, alias, commitment, or nullifier.**

## 3. Names-app-only methods

These methods are callable only by the Names Wallet UI itself (not third-party apps):

- `pending_nft_requests()` — lists waiting NFT and `membership_proof` requests.
- `membership_proof_sheet(request_id)` — returns the structured approval sheet (`title`, `purpose`,
  `public`, `not_shown`, `good_to_know`, `expires_at`, private `holdings`, private `payers` with
  balances and `enough` flag, `fee_reserve_floor`, `public_only`, `live_passes`, `warnings`, and
  Program Registry `checks` for both `nft_program` and `gate`).
- `approve_membership_proof(request_id, holder, fee_payer)` — approves with a chosen private
  `holder` and optional private `fee_payer` (empty string defaults to `holder`; public payers are
  refused). Approval waits until Program Registry checks complete for both the NFT program and the
  pinned gate.
- `reject_nft_request(request_id)` — rejects a pending request.
- `membership_passes()` — lists non-pending proof requests and live passes for the Names app's
  Passes view.
- `nft_grants()`, `revoke_nft_capability(app, "membership_proof")`, `revoke_app(app)` — inspect and
  revoke per-app grants individually or completely.

## 4. Audience and `zone_id` binding

- **Audience:** for off-chain proofs, the wallet sets `audience = sha256(utf8(current_caller()))`,
  where `current_caller()` is the requesting Basecamp module's `metadata.json` `name`, never an
  argument supplied by the app. The app must pass that same module name (UTF-8 encoded) as
  `use.callerIdentity` when verifying off chain.
- **Zone ID (LEZ v0.4.1):** off-chain and on-chain contexts bind to the LEZ **zone ID**
  (`getZoneId`, exposed on `get_config().zone.zone_id`; on official testnet
  `52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb`), **never** `channel_id`
  (`getChannelId`, `0404…0404`).

## 5. Approval sheet disclosures

Before any proving begins, Names Wallet presents a dedicated proof-request sheet (visibly distinct
from account-access and transfer sheets) stating:

- **Becomes public on chain:** that someone made a membership proof now (not which collection or
  app); a pass id that stays the same for that NFT's holding account across re-proofs; and when the
  pass starts and ends.
- **Not shown:** which NFT, which account holds it, balances, or other NFTs.
- **Good to know:** proving takes several minutes and significant memory; it replaces any earlier
  live pass for that holding account; the account cannot send while proving; a fee reserve is held
  and mostly returned.
- **Private holding and private fee payer selection**, plus Program Registry verification status
  and warnings for both the reference NFT program and the pinned immutable gate.

## 6. Prover execution path (`CliGateClient` → `names module nft prove`)

When the user approves a request in Names Wallet:

1. **Pre-checks in the module:** available RAM (`enough_memory` → `PROVER_OUT_OF_MEMORY`), account
   busy check (`ACCOUNT_BUSY`), and gate pin lookup (`~/.config/logos-names/nft-programs.json["gates"][network][program]`,
   falling back to the network profile's `membership_gates` map; accepts 64-hex LE-word `image_id`
   or `[u32; 8]`). If no gate is pinned, the request fails closed with `GATE_NOT_PINNED` and
   nothing is sent.
2. **Window planning:** `plan_for_submission` floors `not_before` to the 10-minute `QUANT_MS` grid
   with a 30-second clock-skew guard and chain-time sanity floor.
3. **Subprocess proving:** `CliGateClient` invokes `names --nft-program=<id> module nft prove` with
   the proof job on stdin and a temporary `cancel_file` path. The CLI:
   - verifies `getZoneId` against the job's `zone_id`;
   - reads the on-chain gate `ProgramHeader` and verifies `image_id` and `immutable == true`;
   - syncs private wallet state and checks local ownership on `(holder, nft_program)`;
   - constructs `GateMessage::Prove` with `(holder, nft_program).without_authorization()` and
     runs `DryRunReport::Private`;
   - arms `gate_wallet_rules::outcome_check` (accounting for swept pending native credits
     `holder_credit`/`payer_credit`) and the `cancel_file` check inside the pre-broadcast
     `WalletSequencerClient` guard (`UNEXPECTED_OUTCOME` stops broadcast);
   - streams JSON stage updates (`checking` → `proving` → `sending` → `waiting-for-block`) and
     outputs `{ "slot": "<64 hex>", "tx_hash": "<64 hex>" }`.
4. **Cancellation and restart recovery:** cancelling during `checking` or `proving` writes the
   cancel marker file and sends `SIGTERM` before `sending`. Restarting the wallet marks any
   orphaned persisted in-flight proof `failed` (`ACCOUNT_BUSY`) so holders are never locked out.

For a standalone CLI reference outside Basecamp, see `client/` (`gate-cli prove`, `gate-cli act`,
`gate-cli verify`).

## 7. The dApp side (`js/wallet-shim`)

```js
import { createMembershipClient } from '@lp0001-nft-gate/wallet-shim';
import { verifyOffchain, b58decode32, hex, unhex } from '@lp0001-nft-gate/gate-verify';

const enc = (s) => new TextEncoder().encode(s);
const transport = {
  call: (m, ...a) => new Promise((ok) => logos.callModuleAsync('names', m, a, ok)),
};
const mp = createMembershipClient(transport, { isVisible: () => appIsInFront });

const nonceBytes = crypto.getRandomValues(new Uint8Array(32));
const nonce = hex(nonceBytes);
const { requestId } = await mp.requestMembershipProof({
  program: NFT_PROGRAM_B58,
  collection: COLLECTION_B58,
  purpose: 'Check in',
  nonce,
  ttl: 3_600_000,
});

const stop = mp.onProofStatus(requestId, async (s) => {
  show(s);
  if (s.status === 'ready') {
    const verdict = await verifyOffchain({
      rpcUrl,
      pinned,
      proof: { gate: b58decode32(s.proof.gate), slot: unhex(s.proof.slot) },
      use: { callerIdentity: enc(MY_MODULE_NAME), purpose: enc('Check in'), nonce: nonceBytes },
    });
    show(verdict);
  }
});
```

`createMembershipClient` retries `busy` replies with exponential backoff, tolerates transient
status-poll errors up to `maxPollErrors` (default 5) before failing, stops polling cleanly even if
`stop()` is called during an in-flight poll, and skips polling while `isVisible()` is false.
