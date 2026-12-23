# Logos Pioneers (Basecamp mini-app)

Logos Pioneers lets you prove you hold an NFT of a collection without showing which NFT or
which account holds it. Names Wallet makes the proof and returns a pass id; this app never
sees a key, an account, or a balance, and checks returned off-chain proofs itself against
the network RPC. It is the LP-0001 reference app (testnet only).

| | |
|---|---|
| Basecamp name | `members_door_ui`, shown as "Logos Pioneers" |
| Author | `lns:nameswallet` (the LNS name that vouches for the packages in the Program Registry) |
| Type | `ui_qml` (`qml/Main.qml`, icon `src/icons/icon.svg`) |
| Dependency | `names >= 0.25.0` (called via `NamesWallet.qml`, reads `zone.zone_id`) |
| Capability | `membership-proof` only — no account access |
| Status | Packaged (`flake.nix`, `metadata.json`, version `0.2.0`), build/install untested here |

## Building and installing in Basecamp

`flake.nix` builds the `ui_qml` package with `logos-module-builder.lib.mkLogosQmlModule`
using `metadata.json`, declaring the `names` (`>=0.25.0`) dependency and `names.url = "path:../names"`
flake input (override with `--override-input names path:/abs/path/to/basecamp-module` when
building outside a sibling checkout).

**The helper inside the package (0.7.0).** The `pioneers` helper is built from the same commit
and shipped in `qml/bundled/pioneers`, its SHA-256 written into `qml/pioneers_ui.mjs`
(`BUNDLED_HELPER`) by `sh tools/bundle-helper.sh put <pioneers-cli>` before `nix build`; after the
build, `sh tools/bundle-helper.sh check <app .lgx>` checks every variant. The app sends the path and
checksum to the core, which checks the bytes and puts them at `<data_dir>/bin/pioneers` (once per
opening, quietly; it keeps the same file or a newer one). There is no separate pioneers-tools
download any more. RISC Zero's prover (`r0vm` 3.1.0) is shared by every Logos app: the core looks in
`~/.config/logos-prover/risc0-3.1.0/r0vm`, then Names Wallet's `~/.config/logos-names/bin/r0vm`,
then beside the helper, and "Install proving tools" fills the shared folder (it links to an existing
link such as the Mini's r0vm guard, copies an existing file, or downloads RISC Zero's archive).

Network defaults live in one per-network file (`qml/networks.mjs`, testnet only): no
program id is hard-coded in `qml/Main.qml`, `qml/logic.mjs`, or `qml/verify.mjs`.
The LEZ v0.4.1 testnet entry (`testnet04`) pins the RPC (`https://testnet.lez.logos.co`),
`zoneId`, `channel`, and reference NFT program (`DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w`),
with post-deploy constants (`gate`, `gateImageId`, `consumer`, `submissionId`, `collection`, `collectionName`)
grouped in `DEPLOYED_TESTNET04` at the top of `qml/networks.mjs`.
Network discovery matches `zone.zone_id` first, then `zone.channel` + sequencer URL
(`zone.rpc`, falling back to top-level `config.sequencer`), and never falls back to a default
for an unknown zone. Collection and consumer program ids can be entered in the app for a session.

## Off-chain verification and RPC trust

When Names Wallet finishes an off-chain proof, `qml/verify.mjs` checks it directly in Qt's
QML V4 JavaScript engine (pure-JS SHA-256, base58, base64, and `gate_core` derivations, no
`BigInt`, no `TextEncoder`, no WebCrypto, no optional chaining or `??`):

1. Checks that `proof.gate` matches the network's pinned `gate` in `qml/networks.mjs` (if no
   gate is pinned yet, refuses with `BINDING_MISMATCH`).
2. Computes the expected off-chain context and binding from the app's own `zoneId`, `gate`,
   caller identity (`members_door_ui`), `purpose`, and session `nonce` — never from the proof
   object.
3. Queries the network's JSON-RPC over `XMLHttpRequest` (`getAccountView` for the slot PDA,
   then `getLastBlockId` and `getBlock` for the latest block header timestamp at bytes `72..80`).
4. Runs `check()` and displays the real outcome code (`OK`, `NO_FACT`, `MALFORMED`,
   `BINDING_MISMATCH`, `NOT_YET_VALID`, `EXPIRED`, `RPC_UNAVAILABLE`, etc.), what the pass
   establishes, what it does not reveal, and the RPC trust notice.

**RPC trust limit:** LEZ block headers carry no state root, so this app trusts the configured
RPC for slot state, block time, and that the gate account runs the pinned immutable image.

## Nonce randomness and local-verifier limit

Qt 6 QML (`ui_qml`, without a C++ plugin) exposes no cryptographic random number generator
under `Qt.` or `QtCore` (`QRandomGenerator::system()` and `QUuid::createUuid()` are C++-only).
To produce a 32-byte session nonce without a native CSPRNG, `createNonceGenerator()` in
`qml/verify.mjs` hashes eight `Math.random()` draws, `Date.now()`, a monotonic counter,
`Qt.md5(...)` when running under Qt, and a rolling 32-byte internal pool through SHA-256.
It also keeps an in-memory set of issued and consumed nonces so a nonce is never issued twice
or accepted twice during a session (replaying a used nonce returns `BINDING_MISMATCH` before
any RPC call).

**Honest limit:** this is NOT a cryptographic CSPRNG and does not persist across app restarts.
A local `ui_qml` app's verifier runs on the holder's own machine anyway, so an adversary who
controls the holder's local process can already alter the local verdict. Any remote verifier
(such as a server gating an API or a room) must generate its own 32-byte challenge nonce with
an OS CSPRNG, enforce single-use replay protection server-side, and run verification itself.

## The screen

The page is one left-aligned column next to Basecamp's menu, at most 680 px wide and 56 px
from the window edge (24 px when narrow), styled with the Names Wallet / Vest kit copied
into `qml/kit/`. One primary button ("Check in this app") is strong; secondary controls
are plain outline buttons or links. Every press gives immediate feedback and ends in a
plain result.

- **Check in this app** (primary, off-chain): sends `request_membership_proof` with
  `program` (the network entry's `nftProgram`), `collection`, `purpose` (at most 120 chars),
  `nonce`, and `ttl`, with no account, audience, or context field, then verifies the returned
  pass on chain via `qml/verify.mjs`.
- **On-chain use** ("Sign the members' book"): sends `onchain: { consumer, submission_id }`
  from the resolved config (requires both a valid `consumer` and a valid 64-hex `submissionId`)
  and maps older wallet builds' on-chain refusal plainly while leaving unknown errors unknown.
- **Live status**: follows Names' `app_view()` contract (`status.state`:
  `awaiting-approval`, `checking`, `proving` with `elapsed_seconds`, `sending`,
  `waiting-for-block`, `ready`, `failed` with `code`/`plain_message`, `cancelled`, plus
  top-level `rejected` and `expired`). A failed status read keeps polling and never
  re-enables a second request.
- **What a pass reveals**: states upfront and on the pass result card what is revealed,
  what is not revealed, and the RPC trust boundary.

## Tests

From the repo root, run `node --test miniapp/test/*.test.mjs`. This tests the web page logic,
the QML-safe verifier (`qml/verify.mjs`) against every case in `vectors/gate-vectors.json`
and against `js/gate-verify`, fake-XHR RPC verification paths (all outcome codes, HTTP/JSON/
network errors, unpinned gate, reused nonce), realistic `get_config()` network recognition,
Names `app_view()` fixtures, privacy checks (no account-access calls), static QML V4 syntax
guards (no `BigInt`, `?.`, `??`, `TextEncoder`, or Java reserved identifiers), and packaging
rules. QML rendering and `nix build` require Qt / Nix on the build host.
