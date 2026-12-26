# Logos Pioneers (Basecamp mini-app)

Logos Pioneers is the LP-0001 reference app (testnet only). Its built-in wallet, the
`logos_pioneers_core` module, claims a free Logos Pioneers NFT into a private account, makes a
private membership proof to enter the Logos Pioneers room on chain (no one sees which NFT or
which account), and claims or adds collections. It uses its own wallet even when Names Wallet
is installed, until a Names Wallet release can claim and enter (`NAMES_WALLET_CAN_CLAIM` in
`qml/pioneers_ui.mjs`).

Other Basecamp apps ask this app's wallet for a private membership proof through the members
gate SDK (`sdk/gate/`, which says how an app asks and checks a pass). The app answers on its
proof request sheet (`qml/ProofRequestSheet.qml`, 0.9; see "The proof request sheet" below).
The old reference view `qml/SdkProofView.qml` was retired in 0.9.

| | |
|---|---|
| Basecamp name | `logos_pioneers` (`metadata.json` `name`), shown as "Logos Pioneers" |
| Author | `lns:nameswallet` (the LNS name that vouches for the packages in the Program Registry) |
| Type | `ui_qml` (`qml/Main.qml`, icon `src/icons/icon.png`) |
| Dependency | `logos_pioneers_core` (version in `metadata.json`); `names` optional |
| Version | in `metadata.json`; signed releases are listed in the Program Registry |

## Building and installing in Basecamp

`flake.nix` builds the `ui_qml` package with `logos-module-builder.lib.mkLogosQmlModule`
using `metadata.json`, with the core as the `logos_pioneers_core.url = "path:./core"` flake
input (`nix build .#lgx-portable` here and in `core/`). Calls to an optional Names Wallet use
`lidl/names.lidl` (`dependency_overrides` in `metadata.json`).

**The helper inside the package (0.7.0).** The `pioneers` helper is built from the same commit
and shipped in `qml/bundled/pioneers`, its SHA-256 written into `qml/pioneers_ui.mjs`
(`BUNDLED_HELPER`) by `sh tools/bundle-helper.sh put <pioneers-cli>` before `nix build`; after the
build, `sh tools/bundle-helper.sh check <app .lgx>` checks every variant. The app sends the path and
checksum to the core, which checks the bytes and puts them at `<data_dir>/bin/pioneers` (once per
opening, quietly; it keeps the same file or a newer one). There is no separate pioneers-tools
download any more. RISC Zero's prover (`r0vm` 3.1.0) is shared by every Logos app: the core looks in
`~/.config/logos-prover/risc0-3.1.0/r0vm`, then Names Wallet's `~/.config/logos-names/bin/r0vm`,
then beside the helper, and "Install proving tools" fills the shared folder (it links to an existing
good link, copies an existing file, or downloads RISC Zero's archive).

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

`qml/verify.mjs` is the QML-safe off-chain verifier (pure-JS SHA-256, base58, base64 and
`gate_core` derivations; no `BigInt`, `TextEncoder`, WebCrypto, `?.` or `??`). The members gate
SDK ships the same file (`sdk/gate/verify.mjs`, kept in step by `sdk/gate/tools/sync.mjs`) and
reads the chain through the app's own backend, with a nonce from the system's secure random
source: see `sdk/gate/README.md`. LEZ block headers carry no state root, so a verifier trusts its
RPC for the slot state, the block time and the gate's image.

## The proof request sheet (0.9)

When another app asks for a membership proof (`request_membership_proof`) and brings Logos
Pioneers forward, the app reads `pending_requests` every 2 s and shows the sheet above every tab,
before anything is proved: who asks (the display name from the app's installed package, with
the module name Basecamp reports beside it, which the proof is bound to; the name it reported
when the app asked through its `_backend` module; "Not in the Registry" until listings exist),
the collection, the app's purpose, what the app learns (that you hold the NFT, until about when
the pass is good: the asked length rounded up to 1, 6 or 24 hours from the last whole 10 minutes,
and a pass number that is the same each time the same NFT proves), what anyone watching the chain
sees and what nobody learns (core 0.7.0's own lists), the cost (about 5.4M LEZ at the chain's
base fees now, at most 9.5M, from the private account, which needs 9.5M for the proof, plus the
move to it when needed) and the time (the core's: about 8 minutes on this computer). Approve and
Not now stay in view below the sheet's text, which scrolls in a short window. The proof's
progress follows (core 0.7.0 lets this app read any app's request): proving, then "Sent · waiting
for a block", then the done line with the pass's end time, or the failed line, and **Back to
<app>** (`basecamp.apps.launch`). A request that expires (10 minutes) or that the app withdraws
leaves one short line.
Only off-chain requests from other apps open the sheet. Every core call it makes is in
`Ui.PROOF_SHEET_API` (`qml/pioneers_ui.mjs`).

**Get a top-up** (on the wallet card, and on the sheet when the balance is below the proof
reserve) calls the core's owner-only `topup("request")`, which asks the faucet's top-up route
for this wallet's own public account. The line beside it gives the route's amount and limits
from `topup("info")` (read once when the button shows, and again after a press), and each
refusal code has plain words. A sent top-up says it arrives in a few minutes, turns into
"Arrived" once the public balance goes up, and gives the time of the next top-up (one a day).

## Tests

From the repo root, run `node --test miniapp/test/*.test.mjs`. This tests the web page logic,
the QML-safe verifier (`qml/verify.mjs`) against every case in `vectors/gate-vectors.json`
and against `js/gate-verify`, fake-XHR RPC verification paths (all outcome codes, HTTP/JSON/
network errors, unpinned gate, reused nonce), realistic `get_config()` network recognition,
Names `app_view()` fixtures, privacy checks (no account-access calls), static QML V4 syntax
guards (no `BigInt`, `?.`, `??`, `TextEncoder`, or Java reserved identifiers), and packaging
rules. QML rendering and `nix build` require Qt / Nix on the build host.
