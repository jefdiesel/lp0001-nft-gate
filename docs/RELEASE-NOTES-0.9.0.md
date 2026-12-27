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
  - who asks: the display name from the app's installed package with the module name Basecamp
    reports beside it ("My Club (my_club_ui)"; the proof is bound to the module name, and an app
    whose package has no display name shows its module name only), the name Basecamp reported when
    the app asked through its `_backend` module, and "Not in the Registry" (listings come later);
  - the collection's name and the app's purpose;
  - what the app learns: that you hold the NFT, until about when the pass is good ("until about
    18:20 (up to 1 hour from when you approve)", worked out as the wallet does it), and a pass
    number that is the same each time you prove with the same NFT;
  - what anyone watching the chain sees and what nobody learns, from the core's own lists;
  - the cost: "about 5,400,000 LEZ in network fees (at most 9,500,000)" from this wallet's
    private account, which needs 9,500,000 LEZ in it for the proof, plus about 5,500,000 LEZ to
    move test LEZ into it first when it is short. The likely figure is the measured proof
    (430,000 execution and 240,000 storage gas, rounded up) at the chain's base fees now; the
    first real proof cost 5,288,392. When the fees can't be read the sheet gives only the "at
    most" figure;
  - the time: about 8 minutes of proving on this computer, with about 7.5 GB of memory. Keep
    Basecamp open until it's done;
  - that a newer proof replaces the older pass.
- **The sheet fits the window.** Its text scrolls inside it, with a scroll bar, a fade and "More
  below · scroll to read it all"; Approve and Not now always stay in view below it (checked at
  1512x859, 1400, 1000 and 390 px wide).
- **Approve or Not now** give feedback at once. After Approve the sheet follows the proof to the
  end (core 0.7.0 lets Logos Pioneers read any app's request): proving, "Sent · waiting for a
  block" as soon as the proof is sent, then "Done. <app> has its pass, good until HH:MM." or the
  failed line, and **Back to <app>**. Once the app comes forward, the "If it doesn't come
  forward" line goes away. A request that waits out its 10 minutes, or that the app withdraws,
  leaves one short line. Only other apps' off-chain requests open the sheet; the room proof
  doesn't.
- **The pass length** is the asked length rounded up to 1, 6 or 24 hours, counted from the last
  whole 10 minutes before the proof starts, so a pass lasts up to that long. The sheet says the
  rounded length and the likely end time: an app that asks for 2 hours gets, and the sheet shows,
  a pass of up to 6 hours.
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
- A sent top-up says "It arrives in a few minutes." When the public balance goes up, the line
  turns into "Arrived: 20,000,000 LEZ is in your public account." The card then says "Next
  top-up after HH:MM" (or "tomorrow HH:MM"), from the core's `next_topup_ms`.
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

## Game NFTs with labelled rows

The first is Parallel Shelf darts: each copy keeps the game's own rows, such as "Game 501 · Score
501 to 156 · Darts 9".

- **A Finisher collection may be mint v3 or mint v4.** The core checks it under whichever program
  holds its config. A mint v4 Finisher copy keeps the referee's note, and the claim saves the
  program its collection was checked under, so the holding, the copy record and the note are
  read under the right one.
- **The games row's `finisher` object** (`{"collection", "config"}`, the referee's
  `mint_program` beside it is not trusted) names what 0.9 claims into. The plain `collection` and
  `config` stay on the collection 0.8.x claims. When the `finisher` collection doesn't verify,
  the plain one counts, so a bad object never breaks a claim. A chain that can't be read is
  not taken as a bad object.
- **Note v2 rows.** `{"v":2, "rows":[[label, value], …]}`: at most 6 rows, a label of 1 to 24
  characters and a value of 1 to 48, after control and direction characters are taken out. Longer
  text is never cut: that row is left out, and each bad row is left out on its own. Version 1
  notes read exactly as before. The rows show on the copy card's short line and in Your copies,
  and the item view lists them, then "Printed in block N".
- **The referee's copies list version 2** (`nft: "finisher"`, entries `{number, holding, rows,
  block?}`) is checked like version 1. Its cards show the rows and the collection's picture, and
  sort by number only.
- **The block a referee-printed copy was printed in** is found on the chain once, in the
  background: from the block of the transaction that opened its holding, the first block that
  names its copy record (at most 240 blocks). The chain's answer always wins: a `block` in a
  referee list entry (the referee no longer sends one) only stands in until the chain is read,
  and when the read fails the line is left out. The result is saved with the copy, and the holding transaction is kept on
  the copy when a new claim of the game takes the old claim's place.
- **`min_pioneers`** (a string such as "0.9.1") on a games row newer than this app: the game is
  not offered for claims. The sheet and its Collections card say "Update Logos Pioneers to claim
  this game's NFT.", and Try again sends nothing. A value that isn't three whole numbers is
  ignored.
- **When a game's NFT moves to a new collection.** A claim not yet accepted whose holding was
  opened for the earlier collection opens a new holding for the listed one. Its stored run record
  and upload are kept, so nothing is paid for twice, and the sheet says so. A landed Finisher NFT
  of a collection the game no longer lists lets one new winning run claim from the listed one.
  The old copy stays in Your copies, and the run that earned it is refused as already used.
  Otherwise the 0.8.x wording stays.
- **A game's earlier collection** shows in Collections only while this wallet holds a copy of
  it, marked "This game's earlier collection. New copies are claimed from its new one."

## The app

- **One LEZ total everywhere**: the wallet card, the Your Pioneer steps and the sheet count what
  can be spent now (public plus private) and add "plus X on its way" while private LEZ is still
  arriving.
- The six "used before its declaration" warnings Qt printed while loading the app are gone, and
  a test keeps every top-level variable declared above its first use.
- **The Your Pioneer card fits a 390 px window**: below 520 px of card width the picture sits
  above the facts.
- `SdkProofView.qml` and `NamesWallet.qml` are gone: nothing loaded them. Apps ask and check
  through `sdk/gate`.

## Core 0.7.0

- `request_membership_proof` takes off-chain requests from any app, as above. Pending requests
  carry `status.check` ("needs_prover", "downloading_prover"); off-chain sheets add `caller`,
  `collection_name`, `ttl`, `this_app_learns`, `chain_sees`, `nobody_learns`, `cost`, `time` and
  `note`, and `display_name` (the asking app's package name, when its installed manifest has
  one and names the same module), `pass_ms`, `pass_quant_ms` and `pass_skew_ms` (to work out the
  end time as the wallet does), and `cost_likely` (null when the base fees can't be read),
  `cost_at_most` and `cost_on_hand`. The proof is ready only once the pass reads back from chain
  with the right binding; the app gets `gate`, `slot`, `not_before`, `expires_at` and `tx_hash`
  and fixed plain words.
- Once the helper says it is sending the proof, the status is `waiting-for-block` with
  `sent: "proof"` and the `tx_hash`, and the request is done as soon as the pass reads back from
  chain, without waiting for the helper to finish its own wallet sync. In the first real run
  that sync kept "done" about 2 minutes behind the block.
- `membership_proof_status` answers Logos Pioneers for any app's request, and the asking app
  for its own.
- `get_config` adds `membership_proof {gate, collections, prover}`, with no account, balance or
  holding in it, and its features no longer list `membership_proof_onchain` (other apps can't ask
  for on-chain proofs). `status`, `job`, `collections_state`, `faucet` and `prepare_picture`
  answer only Basecamp and Logos Pioneers.
- **One refusal for every owner-only method** (`status`, `pending_requests`, `approve_request`,
  `reject_request`, `topup` and the rest) when another app calls it: `{"ok": false, "success":
  false, "value": null, "code": "OWNER_ONLY", "error": "OWNER_ONLY: Only the Logos Pioneers app
  can do this."}`.
- `topup("info" | "request")`, owner-only, with plain words per code. A refusal keeps the
  faucet's retry time when it is short plain text or a number. A sent top-up and later `info`
  answers carry `next_topup_ms`: the send time plus the route's hours between top-ups, for this
  wallet's public account, while that time is still ahead.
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
- Just before it sends an off-chain proof it prints `SENDING_PROOF {slot, slot_pda, not_before,
  expires_at, binding}` on stderr, then the usual `SENDING_TX <hash>`, so the core knows the
  proof is out before the helper ends.
- **A wallet behind on a busy stretch catches up again.** The sequencer answers at most 10 MiB,
  and a block of proofs holds about 300 KB a proof, so the wallet's 100-block catch-up steps
  failed ("Response is too big") once it fell about 100 blocks behind such a stretch. Every proof,
  claim and room entry then ended `RPC_UNREACHABLE` before anything was proved. The helper now
  asks for at most 20 blocks at a time and asks again in halves, down to one block, when a part
  still fails.

## Members gate SDK 0.2.0

- A request the wallet refuses with `BAD_REQUEST`, `TOO_MANY_REQUESTS` or `UNKNOWN_CALLER` ends
  `REFUSED`, and one that ends `NOT_LANDED` or `INTERNAL` ends `WALLET_FAILED`, each in words of
  its own. `e.detail` keeps the wallet's text. The code a refusal starts with wins over one it
  mentions later.
- A purpose with bidirectional controls (U+202A to U+202E, U+2066 to U+2069) is `APP_SETUP`
  before anything is asked. Plain right-to-left text still works. The practice wallet refuses it
  too.
- The `waiting-for-block` step reads "Sent · waiting for a block".

## Known limits

- Only the Logos Pioneers collection can be proved. Other apps get off-chain proofs; on-chain
  use for them is not built yet, and the SDK asks only for off-chain proofs. Names doesn't answer
  proof requests yet.
- Every app shows as "Not in the Registry" on the sheet until listings exist.
- A proof for another app replaces this NFT's earlier pass, including one another app is still
  using.
- The pass number is the same for each NFT, so two apps that compare notes can tell the same
  holding proved to both. The sheet says so.
- The faucet's top-up route doesn't say when an account may ask again, so the next top-up time
  is this wallet's own count from its last sent top-up. A top-up sent from another copy of the
  wallet isn't in it.
- "At most" on the sheet is the fee reserve the wallet asks to have on hand. A proof could cost
  more only if the chain's base fees rose sharply between the dry run and the send.
- The top-up limits on the card are read when the button shows. If the faucet changes them while
  Logos Pioneers is open, the line is out of date until the next press.
- A proof takes about 8 minutes and about 7.5 GB of memory, and Basecamp must stay open for it.
- The page needs 320 px beside Basecamp's sidebar: in a Basecamp window narrower than about
  430 px its right side is cut off.
