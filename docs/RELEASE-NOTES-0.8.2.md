# Logos Pioneers 0.8.2: release notes

App 0.8.2, core `logos_pioneers_core` 0.6.2, helper `pioneers-cli` 0.3.3 (adds `--no-simulate`
to `app chunk-upload --replay` and `app holding-open`). Built on 0.8.1: everything in its notes
still applies.

## Pictures

- **Square tiles.** Picture tiles are now square and fill their card to the edges, with rounded
  corners: Your copies, a collection's printed copies and the Collections list (now 120 px, like
  the cards). A picture that isn't square is centred and cropped. The collection view's header
  goes to its edges too. The item view still shows the whole picture.
- **Animated GIF pictures play** on the picture cards, in the item view and in the collection
  header. Logos Pioneers' core decodes the frames itself, and they are shown through Basecamp's
  sandboxed images (Basecamp 0.4.1 or later). Animations pause when off screen, on another tab,
  or when another Basecamp app is shown.
- **Small pixel art is drawn sharp** at whole-pixel steps. The item view shows it as large as
  fits, up to 480 px (a 40 px picture at 12 times).
- **What still shows the first frame:** a GIF over the limits (256 KiB, 512 × 512 frames, 48
  frames, 40 ms shortest delay), an animated WebP, and older versions of Logos Pioneers.
- **Traits.** Completion copies can carry a scene, a hat, an outfit and a picture number. They
  show as rows in the item view (Scene, Hat, Outfit, and Picture as "No. 42") and as a short line
  on each copy card, both in Your copies (under the title, above the score line) and in a
  collection's printed copies (under the character). The line ends in "…" after two lines. A
  collection's copies can be sorted by scene. Copies without traits look as before.

## A game NFT claim needs no proving tools

Claiming a game's Finisher or Completion NFT no longer asks for, checks for or uses the proving
tools (RISC Zero's r0vm). A game claim makes only public sends: the run record's piece and
manifest on ChunkTech, and `InitializeHolding` for the new NFT holding. The tools were needed
only because LEZ 0.4.1's wallet simulates each public send to price it. Helper 0.3.3 now gives
these sends a fixed gas limit and fee cap instead, so nothing is simulated.

- **The limits.** Each limit is about 1.5 times what the send used when measured on the official
  0.4.1 testnet (by dry run, 2026-12-26):

  | Send | Measured (cycles) | Limit (gas) |
  | --- | --- | --- |
  | A piece of the run record | 5,050 + about 1,562 a KiB (8,863 for a 16,815-byte Santa Run run, 2,535 bytes in zstd; 404,844 for 256 KiB) | 7,600 + 2,350 a KiB (14,650; 609,200) |
  | The manifest | 8,110 to 8,211 (`replay.json`); 11,664 with a 256-byte name | 17,500 |
  | `InitializeHolding` | 41,488 (two signers, or the holding alone) | 62,500 |
  | A native transfer (only if the holding must pay for itself) | 0 | 1,000 |

  Each send's bytes are capped at its instruction plus 1,200 (784 measured at most).

  On the testnet, with no r0vm anywhere the app or helper looks, a Santa Run Completion NFT
  landed as #2 of Santa Run Christmas and a Santa Run Finisher NFT as #2 of Santa Run Finishers.
  Each claim's three sends paid about 511,000 in all (the piece about 102,000, the manifest about
  70,500, the holding about 339,000), against the sheet's estimate of about 2,770,000.

  A send that reverts is charged its whole limit, so the limits are kept close to what is used.
  The fee cap (`max_fee`) is only a cap: it is the limit priced at the highest base fee the next
  few blocks can reach. The fee paid is what the send used, at the block's base fee, as before.
- **Checked before anything is sent.** The simulation also caught a send that would fail. The
  helper now checks this itself before the first send:
  - the holding still belongs to this wallet and is empty;
  - pieces already on chain are not sent again;
  - the account holds the reserve of every send the claim still makes, at the fixed limits,
    including the holding opened after the run record. If it doesn't, nothing is sent: "Your
    Pioneers account doesn't hold enough LEZ for this claim's sends, so none went out. Nothing
    was paid. Get test LEZ, then press Try again in Logos Pioneers → Collections."
- **Opening the holding.** The holding signs and the main account pays, as before. If the
  wallet won't build that send, and only before anything went out, the holding is given what it
  lacks and pays for itself (both sends checked first, also with fixed limits). Nothing is ever
  sent again for a send that went out.
- **The sheet.** The proving tools' button, warning and recheck are gone from the game claim
  sheet and its Try again row. "Checking this run…" now adds "The first time can take up to a
  minute."
- **Claims saved by 0.8.1** that stopped for want of the tools now read "This claim stopped
  because the proving tools weren't installed. A game NFT claim doesn't need them any more: press
  Try again." (with "Nothing was paid." or "What was paid is kept, so nothing is paid twice.").
- **An older helper is never used for a game claim**: it would simulate. Right after Logos
  Pioneers opens, the sheet asks again in a few seconds; if the helper is still older it reads
  "This claim needs Logos Pioneers 0.8.2. Update or reopen Logos Pioneers, then try again."

The Pioneer claim, room entry, collection claims and per-copy pictures are unchanged: they still
use the proving tools (the Pioneer claim and room entry are private sends, which need them).

## Your claims

- **The claims row keeps up with the top box.** After "#N is in Logos Pioneers → Collections"
  showed at the top, the claim's row could still say "on its way" for up to about 45 seconds. The
  top box took its words from the status reply, but the row waited for a separate claims read,
  which queued behind other calls to the core and was dropped if it timed out. Every reply that
  sets the top box now updates that game's row too: the watch's status, Check now, a claim job
  that ends, and a quote or start that finds the claim already accepted.
- A Try again refused at the start (for example by an older helper) now shows its words in the
  row; before, with no sheet open, they showed nowhere.
- **A Completion NFT of a collection the game no longer lists** no longer blocks the one it lists
  now. Santa Run's Completion NFT moved to a new collection, Santa Run Christmas: a wallet holding
  a copy of the first collection read "You already have this game's Completion NFT" and could not
  claim the new one. A landed Completion NFT counts as the game's only while the referee lists its
  collection for the game; the earlier copy stays in Your copies. (The refusal came from Logos
  Pioneers itself: the referee keys its claims by holding, and a new claim opens a new one.)
- **Santa Run Christmas copies** each get a picture drawn at random, whatever character was
  played, so the sheet now says "…prints your Completion NFT at no cost, with your score and
  time on it." for collections listed in the network config's `randomPictureCompletions`.

## The room

Name hand-overs stopped after entry #14, so the app no longer promises a name:

- The line before entering says that entrants #1 to #14 hold the permanent LNS name for their
  number (pioneer0001 to pioneer0014) and that hand-overs for later entrants are paused. It then
  shows only the next number: "You would be #32."
- After entering, the app says "You entered the room. You are Pioneer #N." The line saying your
  LNS name comes to your wallet is gone.
- On the Your Pioneer card, the LNS name row reads "Hand-overs paused" before you enter and for
  entrants after #14. Entrants #1 to #14 still see their name.
- In the room list, pioneerNNNN shows only for entries #1 to #14. Later entries show the
  account's own LNS name, or the short account.

## Core

- `finisher("quote")` and the start no longer check the proving tools for a game claim, and their
  answers no longer carry `prover_missing`. They check for helper 0.3.3 instead
  (`PINNED_HELPER_VERSION`), with `retry_soon` on the quote.
- The game claim's failure words never ask for the proving tools. `UPLOAD_SHORT_UNPAID_WORDS` is
  new (the helper's balance check refused before any send).
- The claims view shows 0.8.1's saved proving-tools words as the new words above.
- The sheet's estimates follow the fixed limits, at 25 LEZ a gas: about 760,000 plus 24 a byte of
  run record to store it, and 1,600,000 for the holding (they were 600,000 plus 8 a byte, and
  1,400,000). They cover the reserves the helper checks for a run record that compresses at least
  3.4 times (Santa Run's compress 6.6 times).
- `finisher("quote")` and the start: a landed Completion claim whose collection (`definition`)
  differs from the one the referee's list gives the game now starts a new claim, for either NFT,
  with a new holding; one of the listed collection is final, as in 0.8.1. The referee's
  Completion collection per game is remembered with its name for the start.
- A held copy found by the quote that is not the saved claim's own copy (the game's other NFT,
  or a Completion NFT of a moved collection) now gets a claim record of its own. Before, it took
  over the saved record and kept that record's holding, so the claim could show one copy's
  number with another copy's holding.

- `cid_pixels` answers an animated GIF with `anim` beside the still: every frame decoded in Rust
  (transparency and disposal handled as browsers do, identical neighbouring frames joined, pixel
  art drawn N times larger reduced to its true pixels), packed into one atlas PNG with each
  frame's own delay. The still is the first frame; older apps ignore `anim`. Every cap is checked
  before the pixels it limits are made; anything over a cap, or that fails to decode, falls back
  to the still.
- A Completion copy's optional traits (`scene`, `hat`, `outfit` as plain text cut at 48
  characters, `no` as a whole number from 1 to 100,000) are read from the referee's note and its
  list of printed copies through one table (`NOTE_TRAITS` in `collections.rs`). A trait that is
  missing or fails a check is left out on its own.

## Helper 0.3.3

- `app chunk-upload --replay --no-simulate [--then-open-holding]`: a run record's piece and
  manifest with fixed limits and fee caps (named in `client/src/network.rs`), after the balance
  check above. `--then-open-holding` adds the holding's reserve to the check. A run record over
  256 KiB, or one that makes more than one piece, is refused.
- `app holding-open --no-simulate`: `InitializeHolding` with a fixed limit, after the checks
  above.
- Without `--no-simulate` both run as in 0.3.2.

## Known limits

- A run record that compresses less than 3.4 times may pass the sheet and then be refused by the
  helper's own balance check, before anything is sent ("…doesn't hold enough LEZ…").
- The fallback for opening a holding (the holding funded, then paying for itself) has fixed limits
  too, but no claim has needed it: the two-signer send was taken in every measurement.
- The limits are fixed in the helper. If a later LEZ version or ChunkTech program makes these
  sends use much more, they revert (and pay their limit) until a new helper raises them.
