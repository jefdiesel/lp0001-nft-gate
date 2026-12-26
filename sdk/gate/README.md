# Members gate SDK (LP-0001), 0.1.0

Lets a Basecamp app ask the person's wallet for a private proof that they hold an NFT of a
collection, then check that proof itself. The app learns only that they hold one, until when.
It never learns which NFT, which account, or any balance.

v1 proves membership of the Logos Pioneers collection, on the LEZ testnet, through the Logos
Pioneers wallet (Names Wallet later, with no change to your app).

## Files

Copy these into your app's `qml/gate/` folder and don't edit them:

| File | What it is |
|---|---|
| `MembersGate.qml` | The QML component |
| `gate.mjs` | Everything the component does, in plain JavaScript |
| `words.mjs` | Plain words for every code and step |
| `network.mjs` | The pinned testnet ids (generated) |
| `stub.mjs` | Practice mode: a pretend wallet and chain |
| `verify.mjs` | The proof check (same file as the Logos Pioneers app's) |
| `wallet-sdk.mjs` | Names Wallet SDK 1.1, unchanged |
| `VERSION` | This package's version |

`test/` and `tools/` are for this repo only.

## Use it

```qml
import "gate"

MembersGate {
    id: gate
    app: "my_club_ui"                  // must equal "name" in your metadata.json
    purpose: "Open the members' lounge"
    ttl: "1h"                          // "1h", "6h" or "24h"
    remember: true                     // keep the pass until it ends
    onPassed: function(p) { root.pass = p }
    onEnded: root.pass = null          // the pass ended, or a newer proof replaced it
}
Label { text: gate.words }
Button {
    text: "Prove I hold a Logos Pioneers NFT"
    enabled: gate.state === "ready" || gate.state === "needs_prover" || gate.state === "failed"
    onClicked: gate.prove()
}
Button { text: "Stop"; visible: gate.state === "asking"; onClicked: gate.cancel() }
Component.onCompleted: gate.check()
```

Your `metadata.json` lists `{ "intent": "basecamp.apps.launch" }` under `uses`, so the
wallet can be brought forward and can bring the person back. It also lists
`logos_pioneers_core` and `names` under `optional_dependencies`, each with its `.lidl` file
under `dependency_overrides`: without them Basecamp doesn't let your app call a wallet, and
the gate says "No wallet found". Optional, so your app still opens with neither installed.

| Call | What it does |
|---|---|
| `check()` | Finds a wallet without asking for any account. `state` becomes `checking`, `no_wallet`, `needs_prover`, `wrong_network`, `unsupported` or `ready`. With `remember`, a kept pass is checked again too. |
| `prove()` | Asks the wallet, follows it, and checks the proof before `passed`. `state` runs `asking`, `proving`, then `valid` or `failed`. |
| `verify(pass, done)` | Checks a saved pass again: `done({valid, code, words, validUntil})`. |
| `cancel()` | Withdraws a request the person hasn't approved yet. |
| `forget()` | Drops the pass held (for a "Forget pass" button). |
| `wordsFor(code)` | Plain words for a code. In JavaScript: `Gate.words(code)`. |

How long `check()` takes: every wallet is asked at once, and `ready` comes in a moment (up to
3 s when the wallet listed first isn't installed). Basecamp has no call that says whether a
module is installed, and answers a call to a missing one only when the call times out. So
`no_wallet`, or a finding short of `ready` while one wallet isn't installed, comes after about
30 s (`Gate.PROBE_MS`). A wallet that timed out isn't waited for again while another answers,
so the next `check()` or `prove()` is quick; one installed while your app is open is seen from
the second check on, or when the app is opened again.

Read `state`, `words` (one sentence for the person), `code`, `stage` and `elapsed` (while
proving), `pass` and `walletName`. Signals: `passed(pass)`, `failed(code, words)`,
`ended(code, words)`.

Without QML: `Gate.create({ bridge: logos, backend, app, later })` gives the same calls, with
`prove(options, { progress, done, failed })`. See the top of `gate.mjs`.

## The pass

```js
{ valid: true, practice: false,
  collection: "BbxXG4…", collectionName: "Logos Pioneers",
  validFrom: 1767000000000, validUntil: 1767003600000,     // from the chain, Unix ms
  proves: "You hold an NFT of Logos Pioneers",
  hides: ["Which NFT", "Which account holds it", "Your balances"],
  txHash: "…", proof: { … } }                               // proof: pass it back unchanged
```

An NFT has one live pass at a time. If the person proves again, in your app, another app or
the Pioneers room, the old pass stops checking out: `verify` and `check` then say `REPLACED`.

A saved pass is as trustworthy as your app's own storage. Only check passes your app saved.

## Codes

Every code has words in `words.mjs`.

- Finding the wallet: `READY`, `NO_WALLET`, `NEEDS_PROVER`, `PROVER_INSTALLING`,
  `WRONG_NETWORK`, `UNSUPPORTED` (update the wallet), `UNSUPPORTED_COLLECTION`.
- Your app: `APP_SETUP` (your settings: `e.detail` says which), `NO_BACKEND`.
- Talking to the wallet: `WALLET_BUSY`, `WALLET_UNCLEAR`, `NO_ANSWER`, `REFUSED`. The
  wallet's refusals `BAD_REQUEST`, `TOO_MANY_REQUESTS` and `UNKNOWN_CALLER` come as `REFUSED`
  with words of their own (`e.detail` has the wallet's text).
- The wallet's answer: `REJECTED`, `REQUEST_EXPIRED` (nobody approved within 10 minutes),
  `CANCELLED`, `PROVER_MISSING`, `NOT_A_MEMBER`, `FEE_RESERVE`, `ACCOUNT_BUSY`,
  `PROVER_OUT_OF_MEMORY`, `RPC_UNREACHABLE`, `OUT_OF_WINDOW`, `NOT_STARTED`, `NOT_KEPT`,
  `GATE_NOT_PINNED`, `UNEXPECTED_OUTCOME`, `PROOF_ON_ITS_WAY`, and `WALLET_FAILED` for any
  other (the wallet's own code is in `e.detail`). `NOT_LANDED` and `INTERNAL` come as
  `WALLET_FAILED` with words of their own.
- Checking the pass: `OK`, `NO_FACT`, `MALFORMED`, `BINDING_MISMATCH` (made for another app
  or use: check `app` matches your metadata), `REPLACED`, `NOT_YET_VALID`, `EXPIRED`,
  `RPC_UNAVAILABLE`. `NOT_AUTHORIZED` is for on-chain use only (v2).

## What your app's backend gives

Basecamp gives QML no network, so your app's small C++ backend (`logos.module(app)`, a `.rep`
class) makes the chain reads and the random numbers. Every argument and answer is text:

| Slot | Answer |
|---|---|
| `rpc(method, paramsJson)` | `{"result": …}` or `{"error": "…"}`. Only `getAccountView`, `getLastBlockId` and `getBlock`, sent over HTTPS to the pinned endpoint in `network.mjs`, never to a URL from QML. |
| `nonce()` | 32 bytes from the system's secure random source, as 64 lower-case hex characters. |
| `keep(key, value)` | Stores the text (empty text removes it). |
| `recall(key)` | The stored text, or empty text. |

The gate never uses the wallet to read the chain: the wallet that made a proof doesn't get to
report on it. It trusts your endpoint, as LEZ blocks carry no state root yet. Use your own
node for higher stakes.

## Practice mode

`MembersGate { practice: true; practiceAs: "approve" }` swaps in a pretend wallet and chain:
a pass in about 5 seconds, marked `practice: true`, and never accepted outside practice. Pick
any path with `practiceAs` (`Gate.SCENARIOS`, described in `stub.mjs`): `reject`, `wait` (to
press Stop), `request_expires`, `no_wallet`, `prover_missing`, `not_member`, `fee_reserve`,
`replaced`, `ends_soon`, each check outcome, and more. Turn it off before you release.

## Qt-safe JavaScript

Basecamp runs Qt 6.9. In your own JavaScript:

- no `?.`, `??`, arrow functions, spread, generators, `async`, or BigInt (a `0n` literal stops
  the whole file loading);
- no reserved word after a dot (`p.catch`, `x.default`);
- don't rely on `Array.prototype.sort` being stable, or give it a comparator that returns
  true or false;
- every argument to a module call is text.

## For the wallet

A wallet can prove for this SDK when its `get_config` declares `wallet_sdk` 1.1, the feature
`membership_proof`, `zone.zone_id` (the zone id, not the channel), and
`membership_proof: {gate, collections: [...], prover: "ready" | "missing" | "installing"}`.
Then `request_membership_proof`, `membership_proof_status` and `cancel_membership_proof` as in
`docs/WALLET-INTEGRATION.md`, with failures as `status.code`, and request-time refusals whose
error text starts with the code (`UNSUPPORTED_COLLECTION: …`).

## In this repo

```
node sdk/gate/tools/sync.mjs          # remake network.mjs, verify.mjs, wallet-sdk.mjs
node sdk/gate/tools/sync.mjs --check
node sdk/gate/tools/lint.mjs
node --test sdk/gate/test/*.test.mjs
```
