# lp0001-nft-gate

LP-0001 private NFT collection-membership proof on LEZ v0.4.1 (RISC Zero 3.1.0): prove "I hold an
NFT of collection C" without disclosing which NFT or which account holds it, and verify the proof
either on LEZ (in a consumer program) or in application code (without submitting a transaction),
bound to one context and expiring.

The gate targets Logos's deployed reference NFT program
(`DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w` on official LEZ v0.4.1 testnet
`https://testnet.lez.logos.co`, built from `logos-blockchain/lez-programs` commit `1a549ea9`).
During a private `Prove`, the gate reads the holder's **own** `(holder, NFT_PROGRAM)` actor via
`Message::ReadState` (tag `5`), lending no authorization grant, and accepts an owned `Copy` of the
collection or a `Master` with `print_balance >= 1` (`MASTER_COUNTS = true`). It writes no NFT state
and is not an NFT program. Proofs bind to the LEZ **zone id** (`getZoneId`,
`52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb` on official testnet), never the
`channel_id`. Network profiles live in `networks/` (`lez-testnet` default; `local` for loopback
testing).

**Current status (official LEZ v0.4.1 testnet):**

- Deployed: the immutable gate `2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je` and reference
  consumer `DBsDMikoWrG3XNycqcDCHKCzezk3AGATirxnrsejxukw` (2026-12-16), the Logos Pioneers room
  program `4TDED2KZZ3tCWF2786uX7hgtUNTfuHpvN3fuav6p1mG2` and the Logos Pioneers collection
  `BbxXG4eshE44L9CyyRfvGp9Cf8RucgEMoaNBWgDJk4mb` (ids in `networks/lez-testnet.json` and
  `miniapp/basecamp/qml/networks.mjs`).
- Real proofs: the room has had real entries since 2026-12-17. Each is a private membership
  proof made in the entrant's Logos Pioneers app, checked on chain by the room program.
- Logos Pioneers, the Basecamp app in `miniapp/basecamp/`, has signed releases listed in the
  Program Registry.
- For other apps: the members gate SDK in [sdk/gate/](sdk/gate/README.md) and the starter
  template at https://github.com/jefdiesel/members-app-template.
- Tests: native Rust tests, the `gate_wasm` build, the JS verifier and wallet-shim tests and the
  mini-app suites pass against the shared golden vectors, and all four verifiers (`gate_verify`,
  `js/gate-verify`, `gate_wasm` and the QML-safe `miniapp/basecamp/qml/verify.mjs`) agree on
  every vector.

- Proofs for other apps: since Logos Pioneers 0.9.0 (release `pioneers-0.9.0`), another
  Basecamp app can ask Logos Pioneers for a membership proof. The holder approves it on a sheet;
  the app gets a short-lived pass and checks it on chain with the members gate SDK. A real one:
  transaction `89c02d13f8efe90163e55606ceac472b632f4385271beb1d74ffc551ead84895`, block 31,775,
  asked by the template's test app.

Still missing: a single clean-clone demo script with real proving.

## Documentation

- [docs/DESIGN.md](docs/DESIGN.md) — protocol shape, limits L1–L10, threat model, and **Security
  assumptions and trust** (including Logos's upgrade key on the mutable reference NFT program).
- [docs/INTEGRATION-GUIDE.md](docs/INTEGRATION-GUIDE.md) — worked guide for dApps: requesting a
  membership proof without account access, verifying off-chain and on-chain, and integrating with
  Names Wallet NFT APIs.
- [docs/WALLET-INTEGRATION.md](docs/WALLET-INTEGRATION.md) — canonical `membership-proof` wire
  protocol (`request_membership_proof` / `membership_proof_status` / `cancel_membership_proof`)
  matching the Names Wallet.
- [docs/REQUIREMENTS-MAP.md](docs/REQUIREMENTS-MAP.md) — honest row-by-row status against every
  LP-0001 criterion.
- [js/gate-verify/README.md](js/gate-verify/README.md) — off-chain JS/WASM verifier API, inputs,
  and RPC trust boundary.
- [miniapp/README.md](miniapp/README.md) and [miniapp/basecamp/README.md](miniapp/basecamp/README.md)
  — the reference mini-app: a static web verifier page and the Logos Pioneers Basecamp app.
- [sdk/gate/README.md](sdk/gate/README.md) — the members gate SDK for third-party Basecamp apps.
- [sdk/mint/README.md](sdk/mint/README.md) — planned options for new mints: allowlist, limit per wallet, price.
- [docs/DEMO.md](docs/DEMO.md) — the earlier local-chain runbook (a clean-clone demo with real
  proving is still to come).

## Quick start (clean clone)

Requires a stable Rust toolchain (with the `wasm32-unknown-unknown` target for `gate_wasm`),
Node.js ≥ 18 (tested on Node 22), and Python 3 (standard library only). No network access or
running chain is needed for the unit, vector, WASM, and JS suites:

```sh
# 1. Verify golden vectors are up to date
python3 -I tools/gen_vectors.py --check

# 2. Run all Rust workspace tests (gate_core, gate_program against real nft_program,
#    consumer_program, gate_verify, gate_wasm, gate_wallet_rules, storage_client)
cargo test --workspace

# 3. Build the WASM verifier (one-time target add if not already installed)
rustup target add wasm32-unknown-unknown
cargo build -p gate_wasm --target wasm32-unknown-unknown --release
cp target/wasm32-unknown-unknown/release/gate_wasm.wasm js/gate-verify/gate_wasm.wasm

# 4. Run all members gate SDK, JS verifier, WASM agreement, docs-snippets, wallet-shim, and mini-app tests
node --test sdk/gate/test/*.test.mjs js/gate-verify/test/*.test.mjs js/wallet-shim/test/*.test.mjs miniapp/test/*.test.mjs
```

To run the `storage_client` tests on their own:

```sh
cargo test -p storage_client
```

## Layout

| Path | What |
|---|---|
| `crates/gate_core` | `no_std`, zero LEZ deps: fact layout, derivations, time grid (`QUANT_MS`, `TTL_MS`), nine outcome codes, `check()` |
| `crates/gate_interface` | Borsh messages, consumer state, `Gated` event, panic-free reference NFT `ReadState`/`NftState` wire helpers (`nft_ref`) |
| `crates/gate_program` | Gate program logic (guest: `guests/gate`; test-only variant: `guests/gate-unsafe-test`); conversation tests run real `nft_program::handle_message` |
| `crates/consumer_program` | Reference on-chain consumer (guest: `guests/consumer`) |
| `crates/gate_verify` | Off-chain verifier library, Rust (off-chain, indexer `Gated` event, and no-indexer `Act` fallback) |
| `crates/gate_wasm` | `check()` and derivations compiled to `wasm32-unknown-unknown`, C ABI |
| `crates/gate_wallet_rules` | Wallet pre-checks, validity-window planning (`plan_for_submission`), fail-closed `outcome_check`, error classification |
| `crates/storage_client` | Chain-free Logos Storage HTTP client (`upload_*`, `fetch`, `verify_media` via `mediaSha256`) |
| `client/` | `gate-cli` on the stock LEZ v0.4.1 wallet crate (separate Cargo workspace): `prove`, `act`, `verify`, `gated`, `read-slot`, `zone-id`, `nft ...` |
| `js/gate-verify` | Off-chain verifier library, JS + WASM wrapper ([js/gate-verify/README.md](js/gate-verify/README.md)) |
| `js/wallet-shim` | `membership-proof` dApp SDK shim for the Names Wallet provider module |
| `miniapp/` | Reference token-gating app: static web verifier page (`miniapp/web/`) and the Logos Pioneers Basecamp app (`miniapp/basecamp/`: `ui_qml` app, `core/` wallet module, QML-safe `verify.mjs`) |
| `sdk/gate/` | Members gate SDK for third-party Basecamp apps ([sdk/gate/README.md](sdk/gate/README.md)) |
| `programs/` | Logos Pioneers mint and room programs |
| `networks/` | Network profiles (`lez-testnet.json`, `local.json`, `lez-versions.json`) |
| `tests/onchain/` | Local-chain setup, deploy, and T00–T15 test scripts |
| `tests-only/` | Hostile NFT stand-in for T04 ([tests-only/README.md](tests-only/README.md)); never deployed outside local tests |
| `tools/` | `gen_vectors.py` (golden vectors), `b58.py`, `search_tx.py`, `linkability.py`, `timestamps.py` |
| `vectors/` | Shared test vectors (`gate-vectors.json`, `act-tx-vector.json`, `gated-event-vector.json`) checked by Rust, JS, WASM, and QML verifiers |

## Verification, RPC trust, and on-chain checks

- **Off-chain verification** trusts the LEZ RPC it reads and the sequencer: LEZ v0.4.1 block headers
  carry no state root, so application code cannot cryptographically verify slot state or timestamps
  against a header. Use your own node where possible. See [docs/DESIGN.md](docs/DESIGN.md) and
  [js/gate-verify/README.md](js/gate-verify/README.md).
- **On-chain verification** requires an applied `Act` transaction (`getTransactionReceipt` returning
  `success: true`). When an indexer serving `getEvents` is available, `verifyOnchainUse` reads the
  `Gated` event (checking emitter, selector, and `submission_id`) and cross-checks it against the
  sequencer's `getTransaction` and `getTransactionReceipt`. When no indexer is available,
  `verifyOnchainTx` falls back to decoding the LEZ v0.4.1 `Act` transaction, checking its receipt,
  and scanning up to the last 1,024 consumer nonces — this proves `tx_hash` was an applied `Act` on
  that slot and that *some* recent `Act` by `actor` matches the live fact, not that `tx_hash` itself
  produced the live fact.

## NFT metadata, media fetching, and Logos Storage

An NFT's inline metadata comes from its `Definition` on the reference NFT program (`name`,
`standard`, `uri` ≤ 256 bytes, `creators` ≤ 256 bytes). This gate never fetches remote URIs; media
display and fetching live in the companion Names Wallet
([jefdiesel/logos-names](https://github.com/jefdiesel/logos-names) `docs/wallet/NFT.md`), where:

- Unreadable or missing metadata is surfaced explicitly as unreadable rather than hidden.
- Remote media fetching is **off by default** and enabled only per collection by explicit user
  consent (with a second confirmation for private-only holdings, disclosing what an HTTPS request
  reveals). The wallet stays fully usable with media fetching disabled.
- For a `logos:<cid>#sha256=<64 hex>` URI the wallet fetches the PNG (up to 1 MiB) only from the
  person's own loopback Logos Storage node and refuses it unless its SHA-256 matches.

In this repository, `crates/storage_client` provides a standalone, chain-free Rust client for the
Logos Storage REST API (`POST /api/storage/v1/data` returning a base58btc CID,
`GET /api/storage/v1/data/{cid}/network/stream` for network fetch, `GET /api/storage/v1/data/{cid}`
for local store). Because a Logos Storage CID is a manifest CID over a block tree, uploaders should
record `mediaSha256` alongside the CID; `verify_media` checks the SHA-256 digest when present
(`Verified::Hash`), falls back to CID matching with an explicit warning when absent
(`Verified::CidOnly`), and rejects missing media (`NoMedia`). Its unit tests run offline against a
local loopback mock HTTP server (`cargo test -p storage_client`).

## Licence

Dual-licensed under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE).
