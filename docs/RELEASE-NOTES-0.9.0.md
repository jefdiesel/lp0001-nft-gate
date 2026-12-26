# Logos Pioneers 0.9.0: release notes

App 0.9.0, core `logos_pioneers_core` 0.7.0, helper `pioneers-cli` 0.4.0, members gate SDK
(`sdk/gate`) 0.2.0. The app needs core 0.7.0 or later. Built on 0.8.2: everything in its notes
still applies.

## Membership proofs for other apps (LP-0001)

Another Basecamp app can now ask Logos Pioneers to prove that this wallet holds a Logos Pioneers
NFT, without learning which NFT, which account or any balance. The app gets a short-lived pass
it checks on chain itself. The members gate SDK in `sdk/gate` does the asking and the checking.

- **The request.** An app calls the core's `request_membership_proof` with the collection, a
  purpose (at most 120 characters, shown on the sheet), a 32-byte nonce and how long the pass
  should last (at most 24 hours). The proof is bound to the module name Basecamp reports for the caller (`my_app_backend` counts as
  `my_app`, never as Logos Pioneers), to the zone, and to the purpose and nonce exactly as sent.
- **Refusals start with their code**: `UNSUPPORTED_COLLECTION:` (only the Logos Pioneers
  collection can be proved), `BAD_REQUEST:` (a field is missing or malformed, or the purpose has
  control or bidirectional characters), `TOO_MANY_REQUESTS:` (8 requests from one app already
  waiting) and `UNKNOWN_CALLER:` (Basecamp didn't say who asked).
- **The sheet, before anything is proved.** Logos Pioneers reads `pending_requests` every 2 s;
  when another app asks, the sheet opens above every tab. It shows:
  - who asks: the module name Basecamp reports, the name it reported when the app asked through
    its `_backend` module, and "Not in the Registry" (listings come later);
  - the collection's name and the app's purpose;
  - what the app learns: that you hold the NFT, how long the pass lasts, and a pass number that
    is the same each time you prove with the same NFT;
  - what anyone watching the chain sees and what nobody learns, from the core's own lists;
  - the cost: about 4,600,000 LEZ in network fees from this wallet's private account, which
    needs about 9,500,000 LEZ in it for the proof, plus about 5,500,000 LEZ to move test LEZ into
    it first when it is short;
  - the time: about 8 minutes of proving on this computer, with about 7.5 GB of memory. Keep
    Basecamp open until it's done;
  - that a newer proof replaces the older pass.
- **Approve or Not now** give feedback at once. After Approve the sheet follows the proof to the
  end (core 0.7.0 lets Logos Pioneers read any app's request), then shows the done or failed line
  and **Back to <app>**. A request that waits out its 10 minutes, or that the app withdraws,
  leaves one short line. Only other apps' off-chain requests open the sheet; the room proof
  doesn't.
- **The pass length** is the asked length rounded up to 1, 6 or 24 hours. The sheet says the
  rounded length: an app that asks for 2 hours gets, and the sheet shows, a 6-hour pass.
- **Without the proving tools** Approve is off and the sheet says why, or that they are still
  downloading. A request approved or waited out without them ends `PROVER_MISSING`.
- **One pass per NFT.** Another app's proof retires the room's unused proof, and a room entry
  waits while another app's proof is on its way.
- **Which text wins on the sheet.** The core's facts are used: the pass length, the chain and
  nobody lists, the time and the collection's name. Logos Pioneers keeps its own words for the
  cost (in this wallet's numbers, with the reserve the proof needs), the pass number line and
  "one pass per NFT". A core list with a line that calls the pass fresh or the collection hidden
  is replaced as a whole by the app's own list.

## Get a top-up

- **Get a top-up** sits on the wallet card, and on the sheet when the private account holds less
  than the proof needs. It calls the core's owner-only `topup("request")`, which asks the
  faucet's top-up route for this wallet's own public account.
- The line beside the button gives the route's own amount and limits from `topup("info")`: "A
  top-up adds 20,000,000 LEZ: once a day, up to 3 times in 30 days.", and adds when top-ups are
  paused or today's are all given out. It is read once when the button shows and again after a
  press, never on a timer.
- Each refusal has plain words: too soon (with the faucet's time when it gives one), the 30-day
  limit, not a Pioneer, the day's top-ups given out, paused, busy, the chain or the faucet out of
  reach, the faucet empty, a send that failed, and a send the faucet can't confirm ("Check your
  balance in an hour before asking again"). A code the app doesn't know gets the core's words.
- The FEE_RESERVE words in the members gate SDK point to this button.

## Game claims

- **A likely cost beside the cap.** The game claim sheet now says "about X (at most Y)": the
  quote's `likely_storage`, `likely_holding` and `likely_total` (the measured sends at the
  chain's base fees now) beside the fee cap. Santa Run at today's base fees: about 515,000 LEZ,
  against a cap of about 2,760,000. When the fees can't be read the likely fields are null and
  the sheet shows the cap as before. Whether the account holds enough is still judged on the
  cap.
- **One line while the NFT is on its way.** The referee's note ("… is being printed on chain")
  now replaces the "Verified" line on the sheet and in the claims row, instead of showing both.
- **A first claim's row shows when it is verified.** The finished job adds the row from its own
  answer, so it no longer waits about 15 s for the next claims list. A claims list asked before
  the change no longer moves a row back to an earlier state.

## The app

- **The Your Pioneer card fits a 390 px window**: below 520 px of card width the picture sits
  above the facts.
- `SdkProofView.qml` and `NamesWallet.qml` are gone: nothing loaded them. Apps ask and check
  through `sdk/gate`.

## Core 0.7.0

- `request_membership_proof` takes off-chain requests from any app, as above. Pending requests
  carry `status.check` ("needs_prover", "downloading_prover"); off-chain sheets add `caller`,
  `collection_name`, `ttl`, `this_app_learns`, `chain_sees`, `nobody_learns`, `cost`, `time` and
  `note`. The proof is ready only once the pass reads back from chain with the right binding;
  the app gets `gate`, `slot`, `not_before`, `expires_at` and `tx_hash` and fixed plain words.
- `membership_proof_status` answers Logos Pioneers for any app's request, and the asking app
  for its own.
- `get_config` adds `membership_proof {gate, collections, prover}`, with no account, balance or
  holding in it. `status`, `job`, `collections_state`, `faucet` and `prepare_picture` answer only
  Basecamp and Logos Pioneers.
- `topup("info" | "request")`, owner-only, with plain words per code. A refusal keeps the
  faucet's retry time when it is short plain text or a number.
- The proving tools count as ready only for an r0vm that answers `--version` cleanly with
  3.1.0; the status says why another one isn't used.
- `pending_requests` writes the request file only when a request changed. Loading and status
  reads save what they change (a new store's handle secret, a request that waited out).
- The room proof's "what becomes public" says "A proof slot on chain".

## Helper 0.4.0

- `app prove --offchain --caller-identity <app> --purpose|--purpose-hex <..> --app-nonce <hex>`
  proves for another app: the pass is bound to that app's module name, the zone, and the purpose
  and nonce byte for byte. The result carries the binding, which the core checks before it trusts
  a pass.
- `prover-status` needs the same clean r0vm 3.1.0 answer as the core.

## Members gate SDK 0.2.0

- A request the wallet refuses with `BAD_REQUEST`, `TOO_MANY_REQUESTS` or `UNKNOWN_CALLER` ends
  `REFUSED`, and one that ends `NOT_LANDED` or `INTERNAL` ends `WALLET_FAILED`, each in words of
  its own. `e.detail` keeps the wallet's text. The code a refusal starts with wins over one it
  mentions later.
- A purpose with bidirectional controls (U+202A to U+202E, U+2066 to U+2069) is `APP_SETUP`
  before anything is asked. Plain right-to-left text still works. The practice wallet refuses it
  too.

## Known limits

- Only the Logos Pioneers collection can be proved. Other apps get off-chain proofs; on-chain
  use for them is not built yet, and the SDK asks only for off-chain proofs. Names doesn't answer
  proof requests yet.
- Every app shows as "Not in the Registry" on the sheet until listings exist.
- A proof for another app replaces this NFT's earlier pass, including one another app is still
  using.
- The pass number is the same for each NFT, so two apps that compare notes can tell the same
  holding proved to both. The sheet says so.
- The top-up limits on the card are read when the button shows. If the faucet changes them while
  Logos Pioneers is open, the line is out of date until the next press.
- A proof takes about 8 minutes and about 7.5 GB of memory, and Basecamp must stay open for it.
