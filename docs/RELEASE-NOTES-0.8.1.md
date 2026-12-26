# Logos Pioneers 0.8.1: release notes

App 0.8.1, core `logos_pioneers_core` 0.6.1, helper `pioneers-cli` 0.3.2 (adds
`collection-claim --note` for mint v4; a mint v2 or v3 claim sends the same bytes as 0.3.1).
Built on 0.8.0: everything in its notes still applies.

## Completion NFTs

A game may now have two NFTs. Its **Finisher NFT** is for finishing it, as before. Its new
**Completion NFT** is for finishing it with no Continue, and each copy keeps the run: the
character played, the score, the time and the lives lost. The referee prints both, after
replaying the run. Santa Run (`lns://santarun`) is the first game with one. Its copies come from
mint v4, a new program on the official 0.4.1 testnet: see
[DEPLOY-PIONEERS.md](DEPLOY-PIONEERS.md) for the ids.

- **One run, one NFT.** When LNS Browser hands over a finished run, Logos Pioneers reads it
  before anything is paid. If the game has a Completion NFT and no step of the run used Continue,
  the sheet offers the **Completion NFT** ("Claim your Completion NFT for Santa Run"). Otherwise
  it offers the Finisher NFT, as in 0.8.0. A run with Continue gets one more line: "This run used
  Continue, so it earns the Finisher NFT. For the Completion NFT, finish without Continue: when
  your lives run out, start again from level 1." Starting again from level 1 is not a Continue.
  While the run is being read, the sheet's title names no NFT yet ("Claim your NFT for Santa
  Run"). The sheet never offers both, and a run that already earned an NFT is never claimed again.
- **Holding the Finisher NFT already?** A new run with no Continue is offered the Completion
  NFT, in a new claim with its own NFT holding: "You hold this game's Finisher NFT. This run used
  no Continue, so it earns the Completion NFT too." A held Completion NFT is final: later runs
  answer that you have it.
- **A claim under way keeps its NFT.** Once an NFT holding was opened (or may have been) for one
  NFT, that claim stays on it. A run with Continue can't go on with a Completion claim: "This run
  used Continue, so it can't go on with your claim for this game's Completion NFT. Finish without
  Continue and claim from the finish screen: your NFT holding is kept, so it isn't paid for
  again."
- **Your copies.** A Completion copy shows its character's own picture (a 384 × 384 picture on
  ChunkTech, loaded like per-copy pictures) and its score and time, e.g. "Score 9,840 · 8:41.62";
  its item view has the character and lives lost too (see "Item and collection views" below). A
  copy whose note is missing or can't be read shows the collection's picture and no game lines.
- **Your claims.** The claims card lists the claims still under way, waiting, refused or failed
  (with Try again and the proving tools as before); a claim that landed leaves the card, since its
  copy is in Your copies. The card's heading reads "Your game NFT claims" while a Completion claim
  is listed ("Your Finisher claims" otherwise), and the card hides when no claim is left.
- **Collections.** The Completion collection lists right after the game's Finisher collection,
  with "Finish Santa Run without Continue in LNS Browser to earn one" where Claim would be.
- The intent's answer is unchanged: `{ok, state, message, replay_cid, number}`, `ok: false` only
  for refused or cancelled with nothing paid. Every 0.7.2 and 0.8.0 rule against paying twice
  holds. Claims saved by 0.8.0 load as Finisher claims and go on as before.

## How "no Continue" is checked

A run record's `runs` list holds `[input, count]` steps. Input bit 512 is Continue (go on in
this level) and bit 1024 is a start over from level 1; the game acts on either only at game
over. The referee refuses the Completion NFT when a Continue it acted on comes after the latest
start over, and it counts the run's score, time and lives lost from that start over. Which
markers took effect shows only by replaying the run, so Logos Pioneers treats any step with bit
512, and any `runs` list it can't read, as a run with Continue, and a start over never clears
it. A start over alone is clean. So a run Pioneers calls clean is clean for the referee too.

If the referee still finds Continue (`USED_CONTINUE`), nothing more is paid and the holding is
kept: "The referee found that this run used Continue, so it can't earn the Completion NFT.
Nothing more was paid, and your stored run record is kept. Finish the game again without
Continue, starting again from level 1 when your lives run out, and claim from its finish
screen: your NFT holding is kept, so it isn't paid for again."

## Collections

When a claim was in a block but no copy came, its words now end "Claiming again uses the same
account, so it can never make a second copy." (they said "Press Try again", and in the
collection's own row that button is Claim: the 0.8.0 known limit). The other claim errors
that said "Press Try again" now say "Claim again in a minute" or "Claiming again checks the
chain for this claim first", which fits both the row's Claim button and the banner.

A claim now waits up to 8 minutes by itself for each of its sends to reach a block (it was 3).
On a busy testnet a send took a little over 3 minutes, so a claim stopped twice with "Press Try
again" although nothing was wrong.

## Item and collection views

- **Your copies** is a grid of picture cards ("Santa Run Completion · #4", and for a Completion
  copy "Score 9,840 · 8:41.62"), two a row in a narrow window. "Could not be checked just now"
  stays on a copy it applies to. A card opens the copy's item view.
- **Item view.** The copy's picture, big: a Completion copy's pixel art at its own 384 px (192 in
  a narrow window), scaled by whole steps so every pixel stays sharp; creators' pictures stay
  smooth. Then its name and number, its Character, Score, Time and Lives lost, and what it is for
  (finishing the game, or finishing it without Continue, checked by replaying the run). A copy
  with a picture of its own says so. A folded **Details** holds the holding, the collection and
  the run record, each with Copy, and "Printed in block N". Back returns to Your copies.
- **Collection view.** A press on a collection's row (or its "View collection" link) opens it;
  the row's own picture and Claim keep their presses. It shows the picture, name, creator,
  description, how to earn one or Claim, how many are printed and which copies you hold, then
  its printed copies:
  - a game's **Completion collection**: the referee's list of printed copies, read when the view
    opens and on Refresh only. Each card has its number, character, score and time, and "Printed
    to" the account it was printed to (a copy can change hands, so it never says owner). Your own
    copies are marked "Yours". Sort by Score (high first), Time (fastest first) or Number. If the
    list can't be read, your own copies show under "Your copies" with a line saying so, and Refresh asks again;
  - a **one-picture-per-copy** collection: every copy's own picture, #1 to #N, marked Printed or
    Not printed yet, under the heading "Copies";
  - any other collection: your copies and the printed count.
  Cards show 12 at a time ("Show 12 more"), and their pictures load one after another. Back
  returns to the list where it was.

A claim the faucet had already paid for, with too little LEZ left, now ends "then claim again" (it said "press Try
again"). After a claim from inside a collection view lands, its "You hold copy #N" line shows once.

The Collections tab's notice for Pioneers who haven't entered the room now ends "Game NFTs, earned by finishing a
game in LNS Browser, don't need it.": a game's Finisher and Completion NFTs never needed room entry, but the notice
read as if they did.

## Core

- `mint_program_v4` (network config) and in `status.programs`. Empty means v4 is off: no
  Completion NFTs, and v4 configs aren't read.
- Copy records version 2 (mint v4) are read with their note; the note (JSON, at most 1,024 bytes)
  is checked field by field and capped before anything shows. `collections_state` copies carry
  `completion`: `{game, character, picture, score, time, time_ms, lives, lives_lost, replay}`
  (numbers as strings) or `null`.
- `finisher("quote")` adds `nft` (`"completion"` or `"finisher"`), `completion`, `reason`
  (`""`, `completion`, `continue`, `upgrade`, `earlier_finisher`, `stored_earlier`,
  `earlier_clean`) and `clean_run`. The start takes `nft` from the sheet and starts only that
  one; anything else is refused before anything is paid. Saved claims and their views gain
  `completion` / `nft`.
- `finisher("copies")` with `{"game_id": "<32 hex>"}` reads the referee's list of a game's
  printed Completion copies (`GET <faucet>/finisher/copies?game=<id>`, the same address rules and
  time limits as the games list). The answer is checked as a whole (version 1, the game asked,
  `nft` completion, a base58 collection, at most 1,000,000,000 printed and 1,000 listed) and copy
  by copy (number 1 to printed, a base58 holding, the character, picture, score, time and lives
  lost by the note's rules); a copy that fails is left out and counted in `dropped`. It answers
  `{ok, game_id, collection, printed, copies: [{number, holding, character, picture, score,
  time, time_ms, lives_lost}], dropped}` with numbers as strings, `{ok: true, copies: [], none:
  true}` when the referee has no list for the game (404), and `{ok: false, message}` otherwise.
- New stub modes for the render checks: `completion-copy`, `completion-sheet`,
  `completion-continue`, and for the views `copies-grid`, `copy-view`, `copy-view-finisher`,
  `collection-view-completion`, `collection-view-percopy`, `collection-view-nolist`,
  `collection-view-other`.

## Known limits

- The collection view's list is the referee's: a copy that changed hands still shows the account
  it was printed to, and "Yours" marks only copies whose holding you hold.
- A run that used Continue and then started again from level 1 earns the Finisher NFT here,
  though the referee would take it for the Completion NFT: without replaying the run, Logos
  Pioneers can't tell which markers the game acted on.
- A held Completion NFT is final for that game: a later run, even one with Continue, answers
  that you have it. The referee would print that run a Finisher NFT in a new holding, but
  Logos Pioneers doesn't open one.
- Logos Pioneers doesn't claim on mint v4 itself: a v4 collection that isn't the referee's
  shows Claim, and the claim is refused before anything is sent.
- An earlier run of the game that is already stored goes on (it was paid for), even when the run
  handed over now has no Continue and the stored one did: that claim earns the Finisher NFT, and
  a new run after it lands earns the Completion NFT.
- If the referee's list stops showing a game's Completion NFT while its claim waits, Try again
  waits too ("The referee's list doesn't show this game's Completion NFT just now…").
