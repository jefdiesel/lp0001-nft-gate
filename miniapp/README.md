# Logos Pioneers: the LP-0001 app

The LP-0001 reference token-gating application, built in two forms (the Basecamp app runs against
the gate, consumer and room deployed on the official testnet 0.4):

- [`web/`](web/index.html): a static page (HTML + ES modules, no server, no Worker). Serve the repo
  root with any static server and open `miniapp/web/`. In Basecamp it talks to Names Wallet through
  [`js/wallet-shim`](../js/wallet-shim/src/membership.mjs); in a plain browser, screen 2 verifies a
  pasted proof object from `gate-cli prove --out` against the RPC you name (tracking used nonces
  to prevent replay), and screen 3 verifies an on-chain gated action from its LEZ v0.4.1 `Act`
  transaction hash (via an optional indexer `getEvents` URL, or the sequencer `getTransaction` +
  `getTransactionReceipt` fallback). The RPC must allow the page's origin (a local sequencer may
  need a CORS-allowing proxy of your own).
- [`basecamp/`](basecamp/README.md): a packaged Basecamp `ui_qml` module (`flake.nix` using
  `mkLogosQmlModule`, `metadata.json`, `qml/Main.qml`, QML-safe `qml/verify.mjs`, `qml/logic.mjs`,
  `qml/networks.mjs`). It requests only the standalone `membership-proof` capability (never account
  access) from Names Wallet (`docs/WALLET-INTEGRATION.md`), tracks session nonces to prevent
  replay, and verifies returned off-chain proofs directly in QML V4 over `XMLHttpRequest` against
  the configured LEZ RPC (see [basecamp/README.md](basecamp/README.md) for the QML verifier and
  RPC/nonce trust notes).

Screens: (1) request: "Check in this app" / "Sign the members' book"; (2) off-chain use: `"Valid"`
or the outcome code and its plain meaning, `"Establishes: holder of [collection], until [time]"`,
`"Does not reveal: Which NFT, which account."`, and the RPC named as trusted; (3) on-chain use:
the gated action (acting account, block, sequencer receipt status, pass) and the same pass checked
in the page's own code ("same proof, both ways").

Tests (from the repo root):

```sh
node --test miniapp/test/*.test.mjs
```

This runs the web page logic, replay/XSS/v0.4.1 `Act` tests, Names Wallet `app_view()` fixture
tests, QML-safe verifier parity against `vectors/gate-vectors.json` and `js/gate-verify`, fake-XHR
RPC verification tests, privacy checks (no account-access calls), and static QML V4 syntax guards.
Live QML rendering and `nix build` require Qt / Nix.

See [docs/INTEGRATION-GUIDE.md](../docs/INTEGRATION-GUIDE.md) for the worked SDK and verification
guide, and [docs/WALLET-INTEGRATION.md](../docs/WALLET-INTEGRATION.md) for the canonical wallet
wire protocol.
