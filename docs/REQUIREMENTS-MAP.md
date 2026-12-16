# LP-0001 requirements map

Honest assessment of the LP-0001 submission (this repository + companion Names Wallet branch
`lp0001-wallet`) against every criterion in the LP-0001 prize specification.

**Rating levels:**
- **MET** — satisfied in current code, tests, and documentation.
- **PARTLY** — implemented in part; specific remaining gap is stated.
- **PENDING-CHAIN** — code and offline tests are ready on LEZ v0.4.1, awaiting the local-chain
  and/or official testnet 0.4 run (to be updated once the chain runs complete).
- **NOT MET** — not started or not yet achieved (including all live adoption criteria).

All relative links below point to files in this repository; companion wallet references name paths
in the separate Names Wallet repository (`names`, branch `lp0001-wallet`).

## Functionality

| # | Requirement | Evidence | Status |
|---|---|---|---|
| 1 | Own/send/receive NFTs, public + private | Companion `names` (`lp0001-wallet`: `docs/wallet/NFT.md`, `basecamp-module/rust-lib/src/nft.rs`, `cli/src/nft.rs`) supports public + private `InitializeHolding`, `Transfer`, `PrintNft`, `Burn` on `DCRRy1…mw6w`; gate reads own NFT state in [gate_program](../crates/gate_program/src/lib.rs). Awaiting live v0.4.1 chain run. | PENDING-CHAIN |
| 2 | NFT display, grouped, metadata status | Companion `names` (`lp0001-wallet`: `basecamp/qml/Main.qml`, `basecamp/qml/nft.mjs`, `docs/wallet/NFT.md` §5) groups NFTs by collection, displays inline metadata, and marks undecodable states `"unreadable"` rather than hiding them. | MET |
| 3 | Collection view, counts | Companion `names` (`lp0001-wallet`: `basecamp/qml/Main.qml`, `basecamp/qml/nft.mjs`) displays collections held per account and counts per collection. | MET |
| 4 | SDK NFT APIs: enumerate, membership, transfer proposals | Companion `names` (`lp0001-wallet`: `basecamp-module/rust-lib/src/provider_nft.rs`, `lib.rs:1773-1792`) exposes `request_nft_access`, `granted_nfts`, `nft_membership`, `request_nft_transfers`, `propose_nft_transfer`, `nft_request_status`, `cancel_nft_request`; [membership.mjs](../js/wallet-shim/src/membership.mjs) aligns with the canonical `app_view()` wire protocol. | MET |
| 5 | Private collection-membership proof | [gate_program](../crates/gate_program/src/lib.rs) reads `(holder, NFT_PROGRAM)` (`DCRRy1…mw6w`, `ReadState` tag `5`) and accepts owned `Copy` or `Master { print_balance >= 1 }` ([nft_ref.rs](../crates/gate_interface/src/nft_ref.rs)); [conversation.rs](../crates/gate_program/tests/conversation.rs) runs real `nft_program::handle_message` (`1a549ea9`). No real proof has run on LEZ v0.4.1 yet. | PENDING-CHAIN |
| 6 | On-chain verification | [consumer_program](../crates/consumer_program/src/lib.rs) ported to LEZ v0.4.1 and tested natively against [gate-vectors.json](../vectors/gate-vectors.json). Has not run on LEZ v0.4.1 local chain or official testnet yet (an earlier prototype ran on a private v0.4.0-rc3 chain, which does not count for v0.4.1). | PENDING-CHAIN |
| 7 | Off-chain verification + library + docs | [gate_verify](../crates/gate_verify/src/lib.rs) (Rust), [js/gate-verify](../js/gate-verify/src/rpc.mjs) (JS), [gate_wasm](../crates/gate_wasm/src/lib.rs) (WASM, built & tested in [wasm.test.mjs](../js/gate-verify/test/wasm.test.mjs)), and QML-safe [verify.mjs](../miniapp/basecamp/qml/verify.mjs) agree on all vectors; docs in [js/gate-verify/README.md](../js/gate-verify/README.md) & [INTEGRATION-GUIDE.md](INTEGRATION-GUIDE.md) verified by [docs-snippets.test.mjs](../js/gate-verify/test/docs-snippets.test.mjs). | MET |
| 8 | Replay resistance across contexts | Domain-separated `binding` over `(NFT_PROGRAM, collection, context)` with `kind`, `zone_id`, `gate`, `audience`, `payload` in [gate_core](../crates/gate_core/src/lib.rs); tested in [properties.rs](../crates/gate_core/tests/properties.rs), [consumer_program/tests.rs](../crates/consumer_program/src/tests.rs), and [miniapp/test/logic.test.mjs](../miniapp/test/logic.test.mjs). Live v0.4.1 T07/T08 pending. | PENDING-CHAIN |
| 9 | Proof via SDK with approval prompt | [membership.mjs](../js/wallet-shim/src/membership.mjs) and [Main.qml](../miniapp/basecamp/qml/Main.qml) match `names` (`lp0001-wallet`: `provider_proof.rs`) `app_view()` wire protocol with `CliGateClient` → `names module nft prove` behind `membership_proof_sheet` / `approve_membership_proof`. Gaps: `names` currently refuses non-null `onchain` requests, and no gate is deployed/pinned on testnet yet (`GATE_NOT_PINNED` until pinned). | PARTLY |
| 10 | Proof request stands alone | `names` (`lp0001-wallet`: `provider_nft.rs`, `provider_proof.rs`) makes `membership_proof` independent of `request_access` / `nft_list`; [membership.mjs](../js/wallet-shim/src/membership.mjs) refuses wallet-owned fields and strips extras ([membership.test.mjs](../js/wallet-shim/test/membership.test.mjs)); [ux.test.mjs](../miniapp/test/ux.test.mjs) asserts Members' door never requests account access. | MET |
| 11 | Token-gating mini-app, both consumptions, submission id | [miniapp/web/app.mjs](../miniapp/web/app.mjs) (off-chain + on-chain web verifier) and **Logos Pioneers** ([miniapp/basecamp/qml/Main.qml](../miniapp/basecamp/qml/Main.qml) + [logos_pioneers_core](../miniapp/basecamp/core/lidl/logos_pioneers_core.lidl) + preserved [SdkProofView.qml](../miniapp/basecamp/qml/SdkProofView.qml) with [verify.mjs](../miniapp/basecamp/qml/verify.mjs)); `RoomGated` carries `SUBMISSION_ID` ([room_core](../programs/room/core/src/lib.rs)). Both Names Wallet and built-in `logos_pioneers_core` are accessed through ONE Names Wallet SDK 1.1 path; `logos_pioneers_core` supports on-chain membership proofs end-to-end while Names still refuses non-null `onchain` requests. Gaps: Mint/Room post-deploy IDs await testnet deploy. | PARTLY |
| 12 | Testnet 0.4 end-to-end | Retargeted to `DCRRy1…mw6w` and official testnet `zone_id`; not yet deployed or run on `https://testnet.lez.logos.co` (local v0.4.1 run in progress; historical v0.4.0-rc3 run does not satisfy testnet 0.4). | PENDING-CHAIN |

## Usability

| # | Requirement | Evidence | Status |
|---|---|---|---|
| 13 | Module/SDK usable by other modules and dApps, additive | Companion `names` (`lp0001-wallet`: `docs/wallet/PROVIDER-SDK.md`, `provider_nft.rs`, `provider_proof.rs`) adds NFT & `membership_proof` APIs alongside LP-0021 fungible APIs; [js/wallet-shim](../js/wallet-shim/src/membership.mjs) tested against it (note: `onchain` proof requests not yet enabled in `names`). | MET |
| 14 | Basecamp GUI + CLI cover NFT holdings/transfers/proof | Companion `names` (`lp0001-wallet`: Collectibles GUI, `names nft …`, `names module nft prove`), **Logos Pioneers** Basecamp GUI + built-in wallet core ([miniapp/basecamp/qml/Main.qml](../miniapp/basecamp/qml/Main.qml), [logos_pioneers_core](../miniapp/basecamp/core/)), and shared client library/CLIs ([client/src/lib.rs](../client/src/lib.rs): `gate-cli` + `pioneers-cli`); live Basecamp visual walkthrough and testnet deploy pending. | PENDING-CHAIN |
| 15 | Module catalog forked and published | No published module catalog / `logos-repo.json` URL yet. | NOT MET |
| 16 | NFT-transfer approval prompts name dApp/account/collection/asset | Companion `names` (`lp0001-wallet`: `docs/wallet/PROVIDER-SDK.md` §NFTs, `basecamp-module/rust-lib/src/nft.rs`) names dApp, account, collection, asset, and public disclosures; no collection-wide approvals. | MET |
| 17 | Proof prompt distinct, states disclosures, separate approval | Companion `names` (`lp0001-wallet`: `provider_proof.rs` `membership_proof_sheet` / `approve_membership_proof`) and **Logos Pioneers** ([Main.qml](../miniapp/basecamp/qml/Main.qml), [sdk.rs](../miniapp/basecamp/core/rust-lib/core/src/sdk.rs)) each show a separate membership-proof approval sheet stating what becomes public (room account, message, fresh slot) and what is not shown (which NFT or private account), never bundled with claim or account access. | MET |
| 18 | Per-dApp capabilities legible and revocable | Companion `names` (`lp0001-wallet`: `lib.rs:1751-1755`, `provider_nft.rs:28-33`) exposes `nft_grants`, `revoke_nft_capability`, `revoke_nft_access`, and `revoke_app` for `nft_list`, `nft_transfers`, and `membership_proof`. | MET |
| 19 | Program source verification in approval prompt | Companion `names` (`lp0001-wallet`: `provider_proof.rs` `membership_proof_sheet`, `still_checking`) waits on Program Registry checks for both the NFT program and the pinned gate and surfaces warnings on unverified/mutable headers. | MET |
| 20 | UX quality, non-expert | **Logos Pioneers** ([miniapp/basecamp/qml/Main.qml](../miniapp/basecamp/qml/Main.qml) + [pioneers_ui.mjs](../miniapp/basecamp/qml/pioneers_ui.mjs) + [StubModule.mjs](../miniapp/basecamp/qml/StubModule.mjs)) uses the shared `./kit` left-aligned look, built-in wallet created on first open, auto-populated faucet claim, immediate button disable with plain step wording, proving time/RAM notes, live UTF-8 byte counter, and room entry list, backed by [pioneers-ui.test.mjs](../miniapp/test/pioneers-ui.test.mjs), [ux.test.mjs](../miniapp/test/ux.test.mjs), and [verify.test.mjs](../miniapp/test/verify.test.mjs). Live Qt/Basecamp rendering and user walkthrough still pending. | PARTLY |
| 21 | Integration guide, SDK + proof + gating | [INTEGRATION-GUIDE.md](INTEGRATION-GUIDE.md), [js/gate-verify/README.md](../js/gate-verify/README.md), and [WALLET-INTEGRATION.md](WALLET-INTEGRATION.md) cover standalone proofs, off-chain & on-chain verification, LEZ consumer authoring, and NFT SDK APIs; every JS snippet runs cleanly in [docs-snippets.test.mjs](../js/gate-verify/test/docs-snippets.test.mjs). | MET |

## Reliability

| # | Requirement | Evidence | Status |
|---|---|---|---|
| 22 | Clear proof-failure errors | [gate_wallet_rules](../crates/gate_wallet_rules/src/lib.rs) (`classify`, 8 plain `WalletError` codes), `names` `provider_proof.rs` (`plain_message`), [membership.mjs](../js/wallet-shim/src/membership.mjs) (`ERRORS`), and [miniapp/basecamp/qml/logic.mjs](../miniapp/basecamp/qml/logic.mjs). | MET |
| 23 | Deterministic invalid-proof outcomes; two verifiers agree | Single `gate_core::check` specification implemented and cross-tested across [gate_verify](../crates/gate_verify/src/lib.rs), [js/gate-verify](../js/gate-verify/src/rpc.mjs), [gate_wasm](../crates/gate_wasm/src/lib.rs), [verify.mjs](../miniapp/basecamp/qml/verify.mjs), and [consumer_program](../crates/consumer_program/src/lib.rs) on all positive and negative cases in [gate-vectors.json](../vectors/gate-vectors.json), [act-tx-vector.json](../vectors/act-tx-vector.json), and [gated-event-vector.json](../vectors/gated-event-vector.json) (live T10 cross-check pending chain run). | MET |
| 24 | No proof / no private enumeration without explicit approval | Per-app capability checks in `names` (`lp0001-wallet`: `provider_nft.rs`, `provider_proof.rs`); [membership.mjs](../js/wallet-shim/src/membership.mjs) rejects caller-injected account/audience fields; [ux.test.mjs](../miniapp/test/ux.test.mjs) asserts no account-access calls. | MET |
| 25 | Privacy property + stated assumptions | Complete **Security assumptions and trust** section, threat table, and per-party leakage table in [DESIGN.md](DESIGN.md#security-assumptions-and-trust) and [js/gate-verify/README.md](../js/gate-verify/README.md). Live v0.4.1 real-receipt privacy checks (`T01`, `T11`) have not run yet. | PENDING-CHAIN |
| 26 | Private transfers unlinkable | Relies on LEZ v0.4.1 shielded execution (7 padded actions, 512 B padded notes, blinded aliases) and `names` private-to-private transfer (`docs/wallet/NFT.md` §7); real-proving transfer observation on LEZ v0.4.1 pending. | PENDING-CHAIN |
| 27 | Proof freshness and invalidation | Time-bounded windows (`QUANT_MS = 10 min`, `TTL_MS = [1h, 6h, 24h]`, `try_timestamp_window`) and single-slot overwrite on same-account re-prove pass native [conversation.rs](../crates/gate_program/tests/conversation.rs) tests (including `Transfer` and `Burn`). **Known limit:** because `DCRRy1…mw6w` copies have no token ID, invalidation is per holding account — transferring or burning leaves an existing live pass valid until `expires_at` ([DESIGN.md](DESIGN.md) L1–L2). Live v0.4.1 T06/T07/T09 runs pending. | PARTLY |
| 28 | State survives restarts; no mandatory external services; Logos Storage | Gate state lives on chain; `names` persists wallet/request state locally and marks orphaned in-flight proofs `ACCOUNT_BUSY` on restart (`provider_proof.rs`); [storage_client](../crates/storage_client/src/lib.rs) exists here and `names` supports loopback Logos Storage media. Encrypted remote wallet backup via Logos Storage lives outside this repo (LP-0021). | PARTLY |
| 29 | Centralised media fetching optional/disableable | Companion `names` (`lp0001-wallet`: `docs/wallet/NFT.md` §5): remote URI fetch is off by default, opt-in per collection with a second confirmation for private-only holdings, no redirects/private IPs, 1 MiB PNG cap; wallet remains fully usable with fetching off. | MET |
| 30 | Large metadata/media on Logos Storage | [storage_client](../crates/storage_client/src/lib.rs) implements Logos Storage REST upload/fetch + `mediaSha256` verification (6 offline mock-server tests); companion `names` (`lp0001-wallet`: `nft_media_upload`, `names nft upload-media`, 1 MiB limit, `logos:<cid>#sha256=<hex>`). Live run against a real Logos Storage node pending. | PARTLY |

## Performance

| # | Requirement | Evidence | Status |
|---|---|---|---|
| 31 | Proof generation on consumer hardware; benchmarks | [BENCHMARK-RESULTS.md](lp0001/BENCHMARK-RESULTS.md) contains only historical v0.4.0-rc3 / RISC Zero 3.0.4 measurements (762.5 s, 9.64 GB on Apple M4 16 GB). LEZ v0.4.1 / RISC Zero 3.1.0 proving benchmark pending local-chain run. | PENDING-CHAIN |
| 32 | On-chain verification CU cost documented | [BENCHMARK-RESULTS.md](lp0001/BENCHMARK-RESULTS.md) contains only historical v0.4.0-rc3 Act fee (298,712 fee units). LEZ v0.4.1 CU/fee measurement pending local-chain and testnet 0.4 run. | PENDING-CHAIN |

## Supportability

| # | Requirement | Evidence | Status |
|---|---|---|---|
| 33 | Deployed and tested on testnet 0.4 | Not yet deployed on `https://testnet.lez.logos.co`; retargeted to `DCRRy1…mw6w` and official `zone_id` awaiting deploy. | PENDING-CHAIN |
| 34 | mkLogosModule build | [miniapp/basecamp/flake.nix](../miniapp/basecamp/flake.nix) uses `logos-module-builder.lib.mkLogosQmlModule`; companion `names` (`lp0001-wallet`) also ships `basecamp/flake.nix` and `basecamp-module/flake.nix`. Live `nix build` and Basecamp install check pending. | PARTLY |
| 35 | Linux/macOS/Windows/Android | [ci.yml](../.github/workflows/ci.yml) runs Rust, WASM, and JS suites on Linux and macOS; Windows and Android are not covered. | PARTLY |
| 36 | e2e tests against real sequencer in CI | [ci.yml](../.github/workflows/ci.yml) runs unit, WASM, and JS tests on Linux & macOS; [e2e.yml](../.github/workflows/e2e.yml) exists for standalone-sequencer e2e and is being updated for reference NFT `DCRRy1…mw6w` (not yet green on default branch). | PENDING-CHAIN |
| 37 | Reproducible demo script with real proving | [DEMO.md](DEMO.md) is scheduled for phase 2 around the clean-clone LEZ v0.4.1 local-chain CLI script with real proving enabled. | PENDING-CHAIN |
| 38 | README setup/NFT/proof/media/fetching | [README.md](../README.md) documents clean-clone quick start, honest status, layout, RPC trust, NFT metadata/media fetching, and Logos Storage. | MET |
| 39 | SDK docs mini-app worked example + capabilities | [INTEGRATION-GUIDE.md](INTEGRATION-GUIDE.md), [WALLET-INTEGRATION.md](WALLET-INTEGRATION.md), [js/gate-verify/README.md](../js/gate-verify/README.md), and [miniapp/basecamp/README.md](../miniapp/basecamp/README.md), backed by [docs-snippets.test.mjs](../js/gate-verify/test/docs-snippets.test.mjs). | MET |

## Adoption

| # | Requirement | Evidence | Status |
|---|---|---|---|
| 40 | Baseline 50 testimonials / 50 accounts | Not yet accrued (waived only if submitted by LP-0021 winner continuing the same wallet codebase). | NOT MET |
| 41 | 5 independent collections deployed | None deployed by independent parties on official testnet 0.4 yet. | NOT MET |
| 42 | 3 third-party Basecamp apps using SDK | None published yet. | NOT MET |
| 43 | 100 gated actions / 100 accounts | No gated actions on `https://testnet.lez.logos.co` yet. | NOT MET |
| 44 | Actions over ≥2 months, ≥20/month | Sustained activity window has not started yet. | NOT MET |
| 45 | 20 Discord + 20 X testimonials | None yet. | NOT MET |
| 46 | macOS coverage in evidence | CI runs on macOS ([ci.yml](../.github/workflows/ci.yml)), but no live macOS adoption evidence (users, apps, testimonials) exists yet. | NOT MET |

## Summary

- **MET (17):** 2, 3, 4, 7, 10, 13, 16, 17, 18, 19, 21, 22, 23, 24, 29, 38, 39.
- **PARTLY (8):** 9, 11, 20, 27, 28, 30, 34, 35.
- **PENDING-CHAIN (13):** 1, 5, 6, 8, 12, 14, 25, 26, 31, 32, 33, 36, 37.
- **NOT MET (8):** 15, 40, 41, 42, 43, 44, 45, 46.
- **Total:** 17 + 8 + 13 + 8 = 46 rows.
