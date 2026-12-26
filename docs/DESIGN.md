# Design: the LP-0001 private ownership proof ("slot gate")

This document describes the LP-0001 ownership gate on **LEZ v0.4.1** (RISC Zero 3.1.0), targeting
Logos's deployed reference NFT program (`DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w`,
`logos-blockchain/lez-programs` commit `1a549ea9`). Labels: **VERIFIED (source)** = checked in LEZ
v0.4.1 / `lez-programs` source or passing native tests; **PENDING-CHAIN** = requires a live LEZ
v0.4.1 sequencer run (named test).

## The shape

Logos's deployed reference NFT program (`DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w`) is used
unmodified. Under that program, every definition, master holding, and copy holding lives at
`Actor::new(account_id, NFT_PROGRAM)` with no PDAs — one account holds at most one NFT state per
NFT program deployment. We add two small, **immutable** programs: the **gate** and a **reference
consumer**.

1. **Private `Prove` on the holder's own account.** The holder sends one `PrivacyPreservingTransaction`
   rooted on its own private gate actor `(H, GATE)`:
   `GateMessage::Prove { collection, context, not_before, ttl_class, slot_secret? }`.
   `H` must be a private account authorized for `GATE` (`RegularKey::Authorized(ask)` with
   `GATE ∈ signer_programs`), and `(H, NFT_PROGRAM)` is passed `.without_authorization()` so
   `NFT_PROGRAM` receives no signing authority.
2. **Reading the holder's own NFT actor.** In `root()`, the gate asserts `input.is_authorized()`,
   checks `not_before % QUANT_MS == 0` (`600_000` ms = 10 min) and `ttl_class ∈ {0, 1, 2}`
   (`TTL_MS = [1 h, 6 h, 24 h]`), computes
   `binding = sha256("lp0001-gate/v1/bind" ‖ NFT_PROGRAM ‖ collection ‖ context)`, stores an
   ephemeral `Pending { collection, binding, not_before, expires_at }` inside its `Holder` state
   (115 bytes), bounds the transaction's validity window with
   `try_timestamp_window(not_before..expires_at)`, and sends `Message::ReadState` (Borsh tag `5`,
   wire byte `[0x05]`) via `send_sync` to `(H, NFT_PROGRAM)`. `NFT_PROGRAM` is a compile-time
   constant (`LP0001_NFT_PROGRAM`), never a caller parameter, and the gate lends **no** grant on
   `ReadState`.
3. **Handling the synchronous `ReadState` reply.** Logos's deployed `programs/nft/src/read_state.rs:6-9`
   replies with `Response::keep_state().send_sync(reader, &StateReply::from(input))` and does not
   call `.with_lent_grant(input)`. On LEZ v0.4.1, `nft_reply` therefore always arrives with
   `input.is_authorized() == false`. Dispatch branch 3 accepts the reply **only** when `pre_state`
   is `GateState::Holder { secret, pending: Some(pending) }` **and**
   `input.from == Some(Actor::new(input.receiver.account_id, NFT_PROGRAM))`. This is sound because
   `root()` already enforced `input.is_authorized()`, `pending` is single-transaction ephemeral
   (cleared on success, or rolled back on panic), no other reference NFT handler ever sends a
   message to a non-NFT program, and the gate never lends its own grant to the mutable external
   NFT program.
4. **Strict membership check and slot publication.** `gate_interface::nft_ref::is_member` decodes
   `reply.state` with zero allocations and no panic path:
   - `NftState::Copy` (tag `2`, exact 34 bytes): member iff `definition_id == collection` and
     `owned == 1`.
   - `NftState::Master` (tag `1`, exact 49 bytes): member iff `MASTER_COUNTS` (`true`),
     `definition_id == collection`, and `print_balance >= 1` (needed for 1-of-1 NFTs where
     `printable_supply == 1` and no `Copy` can be printed).
   - Empty state, `NftState::Definition` (tag `0`), `owned == 0`, `print_balance == 0`, wrong
     collection, invalid bool bytes, truncated or trailing bytes all return `false` and panic with
     `gate: NOT_A_MEMBER`.

   On success, the gate clears `pending: None` and sends `GateInternal::Publish { slot, fact }` to
   its public slot PDA `Actor::new(for_public_pda(GATE, PdaSeed(slot)), GATE)` with
   `.with_pda_seeds([PdaSeed::new(slot)])` (required by LEZ v0.4.1 for first-touch public PDA
   admission), where `slot = sha256("lp0001-gate/v1/slot" ‖ secret)` and `secret` is 32 random bytes
   written once to the holder's shielded gate state on first `Prove`.
5. **The published fact.** The slot stores a 50-byte `GateState::Fact { binding, not_before, expires_at }`.
   Because `Prove` sets `try_timestamp_window(not_before..expires_at)`, the fact can only land
   while its window is open, and `expires_at` is at most 24 hours after a 10-minute-grid
   `not_before`. One holding account has one slot; each newer `Prove` overwrites it.
6. **Verification — on-chain and off-chain.**
   - **On LEZ (`consumer_program`):** the acting public account `A` signs `ConsumerMessage::Act { slot }`.
     The consumer checks `input.is_authorized()`, lends `[input.receiver]` to
     `(slot_pda, GATE)` via `GateMessage::ReadState`, and the gate returns that grant via
     `.with_lent_grant(input)`. On reply, the consumer rebuilds `expected_binding` from its five
     compile-time constants (`GATE`, `NFT_PROGRAM`, `COLLECTION`, `SUBMISSION_ID`, `ZONE_ID`),
     `A`, and `A`'s monotonic `ConsumerState.nonce`, runs `gate_core::check_detailed(&reply.state, &expected, None)`,
     emits `Gated { submission_id, slot, actor, nonce, expires_at }`, increments `nonce`, and
     bounds its own transaction with `try_timestamp_window(fact.not_before..fact.expires_at)`.
   - **In application code (`gate_verify`, `js/gate-verify`, `gate_wasm`, `miniapp/basecamp/qml/verify.mjs`):**
     the verifier recomputes `context` and `binding` from its own pinned configuration and session
     values, reads `(slot_pda, GATE)` via `getAccountView` and the latest block header's timestamp
     (`getLastBlockId` → `getBlock`, bytes `72..80`), and calls the same `check()`.

### Context and outcome codes

`context = sha256("lp0001-gate/v1/ctx" ‖ kind ‖ zone_id ‖ gate ‖ audience ‖ payload)`:
- **On-chain (`kind = 0x01`):** `audience = consumer_program_id`;
  `payload = sha256(submission_id ‖ actor ‖ u64_le(nonce))`.
- **Off-chain (`kind = 0x02`):** `audience = sha256(utf8(caller_identity))` (set by the wallet from
  the calling module's credential, never by an app argument);
  `payload = sha256(purpose ‖ app_nonce)`.

`zone_id` is the LEZ v0.4.1 zone identifier (`getZoneId`,
`52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb` on official testnet), never
`channel_id` (`getChannelId`).

Nine outcome codes (`gate_core::Outcome`, identical across Rust, JS, WASM, QML, and consumer):
`OK` (0), `NO_FACT` (1), `MALFORMED` (2), `BINDING_MISMATCH` (3), `NOT_YET_VALID` (4),
`EXPIRED` (5), `NOT_AUTHORIZED` (6), `RPC_UNAVAILABLE` (7), `NOT_A_MEMBER` (8).

### Constants fixed forever at immutable deploy

- **Gate (`guests/gate`):** `LP0001_NFT_PROGRAM` (`DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w`),
  `QUANT_MS = 600_000`, `TTL_MS = [3_600_000, 21_600_000, 86_400_000]`, `MASTER_COUNTS = true`,
  `STATE_VERSION = 1`, domain strings (`lp0001-gate/v1/{slot,ctx,bind}`), `LEE_PDA_PREFIX`, and
  reference NFT wire tags (`ReadState = 5`, `Master = 1` / 49 B, `Copy = 2` / 34 B). Cargo feature
  `unsafe-test-gate` must be **off** so `TestProve` panics.
- **Consumer (`guests/consumer`):** `LP0001_GATE`, `LP0001_NFT_PROGRAM`, `LP0001_COLLECTION`,
  `LP0001_SUBMISSION_ID`, `LP0001_ZONE_ID`, and `GATED_SELECTOR_NAME = "lp0001-consumer::Gated"`.
  Because `COLLECTION` is baked into the immutable consumer, gating a different collection requires
  deploying a consumer built with that collection's `Definition` account ID.

## Where it lives

| Part | Path | Status |
|---|---|---|
| Shared core, `check()` | `crates/gate_core` (`no_std`, no LEZ deps) | tested natively (`cargo test --workspace`) |
| Wire types & `nft_ref` | `crates/gate_interface` | tested via `gate_program` & `consumer_program` |
| Gate program | `crates/gate_program`, guest `guests/gate` | tested natively against real `nft_program::handle_message` (`1a549ea9`); deployed immutable on the official testnet as `2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je` (2026-12-16) |
| Reference consumer | `crates/consumer_program`, guest `guests/consumer` | tested natively; deployed immutable on the official testnet as `DBsDMikoWrG3XNycqcDCHKCzezk3AGATirxnrsejxukw` (2026-12-16) |
| Off-chain verifiers | `crates/gate_verify`, `js/gate-verify`, `crates/gate_wasm`, `miniapp/basecamp/qml/verify.mjs` | all four tested and in agreement on every vector in `vectors/*.json` |
| Wallet rules | `crates/gate_wallet_rules` | tested natively (pre-checks, `plan_for_submission`, `outcome_check`) |
| Logos Storage client | `crates/storage_client` | tested offline against local mock HTTP server |
| CLI client | `client/` (`gate-cli`, `pioneers-cli`) | `gate-cli` retargeted to the reference NFT; `pioneers-cli` is the helper shipped inside Logos Pioneers |
| dApp SDK shim | `js/wallet-shim` | tested against canonical Names Wallet `app_view()` wire schema |
| Mini-app (web + Basecamp) | `miniapp/web/`, `miniapp/basecamp/` (`flake.nix`, `qml/verify.mjs`) | JS/verifier/UX tests pass; the Basecamp app is Logos Pioneers, whose signed releases are listed in the Program Registry |
| Logos Pioneers room and mint | `programs/room`, `programs/mint` | room `4TDED2KZZ3tCWF2786uX7hgtUNTfuHpvN3fuav6p1mG2` and collection `BbxXG4eshE44L9CyyRfvGp9Cf8RucgEMoaNBWgDJk4mb` on the official testnet; real room entries (private proofs checked on chain) since 2026-12-17 |
| Members gate SDK | `sdk/gate/` | tested (`node --test sdk/gate/test/*.test.mjs`); starter template at https://github.com/jefdiesel/members-app-template |
| Chain tests T00–T15 | `tests/onchain/` | scripts for a local chain; a single clean-clone run with real proving is still to come (real proofs have run on the official testnet through the room) |

## Security assumptions and trust

This section states every security assumption, trust boundary, and privacy limit explicitly. There
is **no custom trusted setup** beyond the underlying RISC Zero / LEZ proving stack.

### 1. Cryptographic and protocol assumptions

- **LEZ v0.4.1 privacy circuit and RISC Zero 3.1.0 soundness:** a prover cannot forge a valid
  `PrivacyPreservingTransaction` without knowing the private account's keys (`ask`, `nsk`) and a
  valid commitment Merkle path, nor bypass guest program assertions.
- **SHA-256** preimage and collision resistance for `slot`, `slot_pda`, `context`, `binding`, and
  `Gated` event selectors.
- **Randomness:** the wallet generates `slot_secret` from an OS CSPRNG; remote off-chain verifiers
  generate each session's 32-byte challenge `nonce` from an OS CSPRNG and enforce single-use replay
  protection server-side. (The standalone QML `ui_qml` mini-app has no native Qt CSPRNG and runs on
  the holder's own machine; see [miniapp/basecamp/README.md](../miniapp/basecamp/README.md) for its
  explicit local-verifier limit.)

### 2. Sequencer and RPC trust

- **Sequencer:** trusted to verify ZK proofs, commitment roots, nullifier uniqueness
  (`lee/state_machine/src/validated_state_diff/mod.rs:397`), and transaction validity windows
  (`lee/state_machine/src/validated_state_diff/mod.rs:388-391`), and to stamp honest block
  timestamps (`lez/sequencer/core/src/lib.rs:1342`). Block timestamps come from the sequencer's
  wall clock with no monotonicity guard against an NTP step backward.
- **Off-chain RPC (`getAccountView`, `getLastBlockId`, `getBlock`, `getTransaction`, `getTransactionReceipt`):**
  LEZ v0.4.1 `BlockHeader` (`lez/common/src/block.rs:41-45`: `block_id` 0..8, `prev_block_hash`
  8..40, `hash` 40..72, `timestamp` 72..80) carries **no state root**. An off-chain verifier
  therefore trusts the RPC it queries **completely**: a lying or stale RPC can forge a `Fact`,
  hide a superseding proof, freeze `timestamp` inside `[not_before, expires_at)` to make an expired
  or not-yet-valid proof return `OK`, or forge receipts. Use your own node where possible.
- **Indexer RPC (`getEvents`):** `verifyOnchainUse` checks each `Gated` record's emitting program,
  tx hash, selector, and `submission_id`, and cross-checks against the sequencer's
  `getTransactionReceipt` (`success: true`) and `getTransaction`. A lying indexer paired with a
  lying sequencer can still forge events; a standalone sequencer without an indexer falls back to
  `verifyOnchainTx` (1,024-nonce scan), whose weaker guarantee is disclosed on every verdict.

### 3. Mutable reference NFT program (`DCRRy1…mw6w`) and Logos's upgrade key

Logos deployed the reference NFT program `DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w` with a
**mutable** program header and holds its upgrade key. This introduces two concrete trust and
protocol facts:

1. **Upgrade trust:** because the immutable gate pins `NFT_PROGRAM` by `AccountId` (not `ImageID`),
   an upgrade to `DCRRy1…mw6w` by Logos's key could change what "holding" means, change `ReadState`
   wire tags or reply structure (breaking the immutable gate), or forge `StateReply` contents.
   (If a malicious upgrade tried to mutate `(H, NFT_PROGRAM)` during `Prove`, the wallet's
   pre-broadcast `gate_wallet_rules::outcome_check` would catch the unexpected state change before
   broadcast, though it cannot detect a forged read-only reply.)
2. **Disclosed image claim on every `Prove`:** LEZ v0.4.1 forbids `ProgramImageWitness::Undisclosed`
   on mutable program headers (`lee/state_machine/core/src/circuit_io.rs:84-86`, returning
   `InvalidProgramImageWitness::MutableHeader`). Every `Prove` therefore emits
   `ProgramImageClaim::Disclosed { account_id: DCRRy1…mw6w, image_id }`, checked at settlement
   against live chain state (`lee/state_machine/src/validated_state_diff/mod.rs:830-844`). Clients
   must fetch `DCRRy1…mw6w`'s live ELF/ImageID from chain rather than hardcoding a static one.
   Disclosing `DCRRy1…mw6w` reveals only that the reference NFT program was queried (already
   implied by `Publish` to `GATE`), not the collection, token, or holder.

### 4. Immutable gate and consumer

Both `gate_program` and `consumer_program` are deployed with `immutable: true`. LEZ v0.4.1 enforces
immutability in `lee/program_loader/src/lib.rs:291-292` (`assert!(!old_header.immutable, ...)`).
The wallet pins the gate's `AccountId` and `image_id` and refuses to prove if the on-chain header
differs or is mutable (`GATE_NOT_PINNED`). Trade-off: neither program can be patched in place;
changing rules or constants requires deploying a new program ID.

### 5. Freshness, pseudonymity, and anonymity set

- **Freshness (per holding account, not per token):** `NftCopy` has no token serial ID. Re-proving
  from the same holding account `H` immediately overwrites `H`'s slot PDA, invalidating its
  previous pass (`BINDING_MISMATCH`). However, if `H` **transfers** or **burns** its NFT while a
  pass is live, `H` can no longer prove again (`NOT_A_MEMBER`), **but its existing pass stays valid
  until `expires_at`** (default 1 h; menu 1 h / 6 h / 24 h). A new recipient `H2` gets a distinct
  slot PDA that does not overwrite `H`'s slot.
- **Pseudonymous pass id per holding:** `slot` is derived once from `H`'s write-once `secret` and
  reused across all passes from `H`. Two apps or verifiers comparing pass ids can tell the same
  holding account proved to both, without learning which NFT or which account it is.
- **Anonymity set:** the set of **private** holders of collection `C` who use the gate. If a
  collection has only one private holder, or if a holder acquired its NFT via a public→private
  delivery (which names the receiving account ID on chain) or funded its private account from an
  identifiable public source, external chain analysis can narrow or eliminate the anonymity set.
- **Client-enforced privacy (R1-06):** `ReceiveInput` carries no public/private indicator, so
  `gate_program` cannot itself reject a `Prove` submitted on a public account. Every wallet and CLI
  must enforce: private holder account, private fee payer, `DryRunReport::Private`, and
  `(H, NFT_PROGRAM).without_authorization()`.

### 6. What each party learns

| Party | Learns | Does NOT learn |
|---|---|---|
| **Off-chain verifier** | `proof.gate`, `proof.slot` (pseudonymous pass id per holding), `not_before`, `expires_at`, `tx_hash`, and that *some* private holding of collection `C` proved for `(callerIdentity, purpose, nonce)` within `[not_before, expires_at)`. | Which token/NFT, holding account ID `H`, fee payer account, holder's balances or other NFTs, `Copy` vs `Master`. |
| **On-chain consumer / verifier** | Same as above, plus the public acting account `A` that signed `Act`, `A`'s consumer nonce, `submission_id`, and the `Act` block/tx. | Which token/NFT, holding account ID `H`, link between `H` and `A` (except via `slot` if `H` reuses the same pass id elsewhere), holder's balances or other NFTs. |
| **Chain observer** | On `Prove`: `GATE`, `slot_pda`, `slot`, opaque 32-byte `binding`, grid-aligned `[not_before, expires_at)`, first-write vs overwrite at `slot_pda`, fee reserve amount, one-time blinded aliases (`H.blinded(r1)`, `payer.blinded(r2)`), `ProgramImageClaim::Disclosed` for `DCRRy1…mw6w` and `GATE`, 7 padded private actions (`PADDED_PRIVATE_ACTIONS = 7`, `CIPHERTEXT_PAD_SIZE = 512` B; `lez/wallet/src/account_manager.rs:38, 436`). On `Act`: public actor `A`, consumer ID, `slot`, `Gated` event (`submission_id`, `slot`, `actor`, `nonce`, `expires_at`). | On `Prove`: collection `C`, context/app/purpose, holding account `H`, fee payer identity, whether `payer == H`, `Copy` vs `Master` (as long as `H`'s total private state stays ≤ 512 B). On `Act`: holding account `H` or which token. |
| **Requesting dApp (via `membership-proof`)** | Only `{ gate, slot, not_before, expires_at, tx_hash }` (and `act_tx_hash` when on-chain SDK support lands), plus plain status stages and error codes. `js/wallet-shim` strips any unexpected field. | Holding account ID or handle, any account address, balances, NFT holdings list, token type, commitments, or nullifiers. Cannot enumerate accounts or propose transactions. |
| **RPC operator** | Everything a chain observer sees, plus the caller's IP address and timing of `getAccountView` / `getBlock` / submission requests (which can correlate an off-chain verifier's lookup with a recent `Prove`). | Private account plaintexts or keys (notes are encrypted with ML-KEM-768 + AEAD). |

## Limits, in plain words (L1–L10)

- **L1. Per account, not per token.** A reference NFT `Copy` has no token serial ID, so "that same
  token" can only mean "that holding account".
- **L2. Selling or burning does not cancel a live pass.** After an NFT is transferred or burned, the
  former holder cannot generate a new proof (`NOT_A_MEMBER`), but its old pass stays valid until
  `expires_at`. A new holder gets its own slot PDA. Only the short TTL (1 h default) bounds this.
- **L3. One holder can serve many acting accounts.** A holder can make sequential passes for
  different acting accounts `A1, A2, …`. Distinct acting accounts do not prove distinct holders;
  distinct `slot` pass ids can be counted, though transferring the NFT to a fresh private account
  creates a fresh `slot`.
- **L4. The pass id is a pseudonym.** All passes from one holding account share one `slot`, so two
  apps comparing notes can tell it is the same holding (not who).
- **L5. A handle, not proof bytes.** A LEZ program cannot verify a RISC Zero receipt handed to it;
  the consumer reads a public `Fact` that the sequencer already verified when `Prove` landed.
- **L6. App code trusts an RPC.** LEZ v0.4.1 block headers carry no state root, so off-chain code
  must trust the RPC for slot state and block time. Use your own node.
- **L7. No on-chain ownership set.** Nothing on chain lists or commits to a collection's holders;
  the chain state a verifier reads is the slot PDA's `Fact`.
- **L8. One live pass per holding; serialized `Act` per actor.** Proving for app B overwrites an
  unused pass for app A. On chain, `ConsumerState.nonce` is a single counter per `(A, consumer)`,
  so two concurrent `Prove`→`Act` flows for the same acting account `A` race: once the first `Act`
  increments `nonce`, the second fails closed with `BINDING_MISMATCH`. Serialize on-chain uses per
  acting account.
- **L9. Small crowds.** You hide only among private holders of the collection who use the gate.
  Receiving an NFT from a public sender names the receiving private account ID on chain.
- **L10. Lending.** A holder can willingly prove for someone else's challenge nonce or acting account.
  Every anonymous credential system has this property.

## Threats and what stops each

| Threat | What stops it | Left over | Test |
|---|---|---|---|
| 1. Passing without owning | Gate reads `(own account, NFT_PROGRAM)` and strictly asserts `Copy { owned: true }` or (`MASTER_COUNTS` && `Master { print_balance >= 1 }`), rejecting empty, `owned: false`, `Master { print_balance: 0 }`, `Definition`, and malformed bytes without panicking. | None known (assuming uncompromised `NFT_PROGRAM`). | Native `gate_program` unit & `conversation` tests (against real `nft_program`); T02 (PENDING-CHAIN) |
| 2. Reading someone else's holding | Private read needs holder's `nsk` + current state; `Prove` hardcodes own account and asserts `input.is_authorized()` at `root()` (requires `ask`, not just `nsk`). Omitting `is_authorized()` in `nft_reply` does not weaken this because `pending` is set only by authorized `root()` and never survives a tx. | Live v0.4.1 sequencer check PENDING-CHAIN. | Native `an_unauthorized_root_is_refused`; **T03** (PENDING-CHAIN) |
| 3. Look-alike NFT program answering "owned" | `NFT_PROGRAM` (`DCRRy1…mw6w`) is compiled into the immutable gate; `TestProve` panics in production; branch 3 accepts replies only from `(own account, NFT_PROGRAM)`; consumer & off-chain verifiers also pin `NFT_PROGRAM` and `GATE`. | None known. | Native `a_look_alike_nft_program_reply_is_not_taken_as_the_reply`; property tests |
| 4. Hostile program acting with holder's authority | LEZ v0.4.1 grants are explicit per-actor; wallet passes `(H, NFT_PROGRAM).without_authorization()`; gate lends **no** grant on `ReadState`; wallet runs pre-broadcast `gate_wallet_rules::outcome_check`. | `DCRRy1…mw6w` is **mutable** (Logos holds upgrade key): a malicious upgrade could forge `StateReply` or mutate `(H, NFT_PROGRAM)` (state mutation caught pre-broadcast by `outcome_check`). | `gate_wallet_rules` tests; **T04** (PENDING-CHAIN) |
| 5. No token id for copies | Nothing (inherent to `nft-ref` `NftCopy`). | L1. | — |
| 6. Pass kept after transfer or burn | Short TTLs (1 h default, max 24 h); on-chain use is single-use (`ConsumerState.nonce`); one live slot per holding account. Neither transfer nor burn can emit a new proof (`NOT_A_MEMBER`). | L2 (existing live pass remains valid until `expires_at`). | Native `conversation` transfer & burn tests; T09 (PENDING-CHAIN) |
| 7. Fresh-account reuse | TTL; each hop requires `InitializeHolding` + `Transfer` + claim + `Prove`; `Gated` carries `slot`. | L2, L3. | T09 (PENDING-CHAIN) |
| 8. One holder, many acting accounts | Each use requires a new ZK proof; distinct slots are countable. | L3. | — |
| 9. Read collides with holder's own send | Both spend the same `Nullifier::for_account_update` (`lee/state_machine/core/src/circuit_io.rs:455`, checked at `validated_state_diff/mod.rs:397`); wallet locks account during proving. | A wasted proof if raced externally. | T13 (PENDING-CHAIN) |
| 10. Replay across contexts | `binding` commits to `(NFT_PROGRAM, collection, context)` where `context` commits to `(kind, zone_id, gate, audience, payload)`. | None known. | `gate_core` property tests; T07, T08 (PENDING-CHAIN) |
| 11. Someone else using a public fact | On-chain context names `A` and `A`'s nonce, and `Act` requires `A`'s signature; off-chain context binds app's single-use challenge nonce. | Lending (L10). | Native consumer & verifier tests; T08 (PENDING-CHAIN) |
| 12. Far-future expiry | Grid-aligned `not_before` + `TTL_MS` menu (max 24 h) + `try_timestamp_window(not_before..expires_at)` checked by sequencer (`validated_state_diff/mod.rs:388-391`). | Live v0.4.1 sequencer check PENDING-CHAIN. | Native `conversation` window test; **T06** (PENDING-CHAIN) |
| 13. Back-dating | Early `not_before` only shortens remaining validity; window must still include inclusion time. | None. | T06 (PENDING-CHAIN) |
| 14. Hostile consumer in an on-chain request | Names Wallet currently refuses non-null `onchain` requests (`provider_proof.rs`); for CLI / future SDK on-chain use, `Act` touches only public acting account `A` (never private `H`) and Program Registry + pre-checks apply. | A verified, malicious consumer still controls whatever public action `A` signs. | — |
| 15. Lying or stale RPC, off-chain | Nothing in app code (no state root in headers); use your own node. | L6. | — |
| 16. dApp asking for another dApp's context | Wallet computes `audience = sha256(current_caller())` from Basecamp's module credential; `js/wallet-shim` and `names` refuse `audience`/`callerIdentity` fields. | Basecamp caller-name uniqueness is unverified here. | `wallet-shim` & `names` unit tests |
| 17. Cross-zone or post-reset reuse | `zone_id` (`getZoneId`, distinct from `channel_id`) is hashed into every `context`. | None known. | `gate_core` `zone` & property tests |
| 18. Garbage written to a slot | Only gate code writes gate state; `Publish` requires `input.from_own_program()`, derived `slot_account`, and `.with_pda_seeds([PdaSeed::new(slot)])`. | None known. | Native `publish_elsewhere_is_refused` |
| 19. Program update that breaks rules | Gate and consumer deployed **immutable**, enforced in LEZ v0.4.1 (`lee/program_loader/src/lib.rs:291-292`). | No in-place bug fixes; **`DCRRy1…mw6w` is mutable** (Logos upgrade key could alter or break it). | **T12** (PENDING-CHAIN) |
| 20. Size and fee side channels | LEZ v0.4.1 pads to `PADDED_PRIVATE_ACTIONS = 7` and `CIPHERTEXT_PAD_SIZE = 512` B (`lez/wallet/src/account_manager.rs:38, 436`) with random blinded `fee_alias` and sorted nullifiers/commitments. | First write vs overwrite at `slot_pda`; fee reserve amount; `ProgramImageClaim::Disclosed` for `DCRRy1…mw6w` & `GATE`; `proven_fee.fallback` within one tx; note size if `H` holds > 512 B of unrelated actor states. | T01, T07, T11 (PENDING-CHAIN) |

## What building it on LEZ v0.4.1 showed

1. **Deployed `nft-ref` `ReadState` returns no lent grant.** `programs/nft/src/read_state.rs:6-9`
   uses `send_sync(...)` rather than `.with_lent_grant(input)`. On LEZ v0.4.1's explicit capability
   model (`lee/state_machine/core/src/execution_state.rs:1318-1337, 1484`), `nft_reply` therefore
   sees `input.is_authorized() == false`. Because LEZ v0.4.1 permits a program to update its own
   actor state without `is_authorized()` (`execution_state.rs:1458-1463`), `gate_program` enforces
   `input.is_authorized()` at `root()`, lends no grant to `NFT_PROGRAM`, and dispatches branch 3
   only on `pending: Some(...)` from `(own account, NFT_PROGRAM)`. By contrast, `gate_program`'s
   own `ReadState` **does** use `.with_lent_grant(input)` so `consumer_program` keeps its grant on
   reply.
2. **Mutable `DCRRy1…mw6w` requires `ProgramImageClaim::Disclosed`.** `ProgramImageWitness::to_claim`
   (`lee/state_machine/core/src/circuit_io.rs:84-86`) rejects `Undisclosed` on mutable headers with
   `InvalidProgramImageWitness::MutableHeader`, so clients resolve `DCRRy1…mw6w` as `Disclosed` and
   fetch its live ELF/ImageID from chain.
3. **A program can read the clock, but transaction windows are stronger.** LEZ v0.4.1 includes a
   clock system program (`lez/programs/clock/src/main.rs:23-45`) ticked as the last transaction of
   every block (`lez/sequencer/core/src/lib.rs:1362, 1731`). Both the gate and the consumer still
   use `try_timestamp_window(not_before..expires_at)` because it constrains the *including* block's
   timestamp (`validated_state_diff/mod.rs:388-391`) rather than the previous block's.
4. **The fail-closed outcome check runs inside a `WalletSequencerClient` wrapper.**
   `WalletCore::send_proven` (`lez/wallet/src/lib.rs:1722`) proves and submits in one call, while
   `WalletCore<C>` is generic over `WalletSequencerClient` (`lez/wallet/src/lib.rs:338, 514`). Both
   `gate-cli` and Names Wallet's `names module nft prove` wrap the client so `send_transaction`
   runs `gate_wallet_rules::outcome_check` on the proven transaction — reconstructing post-states
   via `UserKeyChain::follow_transaction` (`lez/wallet/src/storage/key_chain.rs:497`) — before
   forwarding anything to the sequencer.
5. **Sequencer RPC vs indexer RPC split.** On LEZ v0.4.1, `getBlock`, `getTransactionReceipt`,
   `getZoneId`, and `getChannelId` live on the sequencer RPC (`lez/sequencer/service/rpc/src/lib.rs:70, 93, 155-159`),
   whereas `getEvents` lives only on the indexer RPC (`lez/indexer/service/rpc/src/lib.rs:122`,
   replaying events from `lez/common/src/transaction.rs:214-220`). Both Rust (`gate_verify`) and JS
   (`js/gate-verify`) therefore separate `rpcUrl` (sequencer) from `eventsUrl` (indexer):
   `verifyOnchainUse` reads `Gated` from `eventsUrl` and cross-checks `getTransactionReceipt` +
   `getTransaction` on `rpcUrl`, while `verifyOnchainTx` provides the no-indexer 1,024-Act fallback
   on `rpcUrl` alone (requiring `getTransactionReceipt(...).success === true`).
6. **Immutability: CLI help text vs loader enforcement.** The wallet CLI's doc comment still says
   `(not protocol-enforced)` (`lez/wallet/src/cli/programs/program_loader.rs:51, 67`), while the
   v0.4.1 program loader enforces `assert!(!old_header.immutable, "UpdateHeader target is immutable and cannot be updated")`
   (`lee/program_loader/src/lib.rs:291-292`).
7. **Block timestamps can step backward.** The sequencer stamps blocks with
   `chrono::Utc::now().timestamp_millis()` (`lez/sequencer/core/src/lib.rs:1342`) with no
   monotonicity check; the clock program checks only consecutive `block_id` (`lez/programs/clock/src/main.rs:23-32`).
   An NTP step backward could briefly reopen a just-closed window.
8. **Pending native credits swept during `Prove`.** The stock wallet sweeps up to
   `MAX_SWEPT_CLAIMS = 4` pending native credits before the root (`lez/wallet/src/lib.rs:102, 1782-1786, 2473`),
   so the holder's or payer's native balance can increase during a valid `Prove`. `outcome_check`
   explicitly bounds any balance increase by the pre-read sweepable credits (`holder_credit`,
   `payer_credit`).
9. **Deploy-time constants and test-only code.** All encodings and derivations are pinned by
   `vectors/gate-vectors.json`, `vectors/act-tx-vector.json`, and `vectors/gated-event-vector.json`.
   Guest builds refuse to compile unless `LP0001_*` constants are supplied (`option_env!`).
   `guests/gate-unsafe-test` (`unsafe-test-gate`) and `tests-only/hostile` are separate test-only
   builds and cannot write the real gate's slots.
10. **Caller identity.** Names Wallet identifies calling Basecamp apps via `current_caller()`
    (the module's `metadata.json` `name`) and hashes it as `audience = sha256(utf8(caller))`.
    Whether Basecamp prevents another module from registering the same name is outside this repo's
    verification scope.
