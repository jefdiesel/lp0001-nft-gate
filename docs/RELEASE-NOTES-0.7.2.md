# Logos Pioneers 0.7.2: release notes (draft)

App 0.7.2, core `logos_pioneers_core` 0.5.2, helper `pioneers-cli` 0.3.1.

## Finisher NFTs

Finish a game in LNS Browser, and its finish screen can claim the game's Finisher NFT through
Logos Pioneers. The referee replays your run with its own copy of the game. If you finished it,
the referee prints your copy at no cost. Copy numbers follow finishing order.

- **First claim: Basecamp asks which app to use.** The first time LNS Browser asks for a
  Finisher NFT, Basecamp shows its own "Use this app?" chooser: *LNS Browser wants
  lez.game.finish*. Pick **Logos Pioneers** and press **Open**. Logos Pioneers then opens its
  claim sheet on the Collections tab.
- The sheet shows the main Pioneers account, what it holds, and what the claim costs. That cost
  covers storing the run record and opening the account the NFT goes to. Nothing is paid until
  you press Claim.
- Your copy shows under Logos Pioneers → Collections → Your copies once it is in a block.

## What LNS Browser is told (answer contract)

Every answer to `lez.game.finish` has `{ok, state, message, replay_cid, number}`. Every field
except `ok` is a string, and `number` is the copy number or "".

- `ok: true` once anything has been paid or sent: the run record's upload started, the NFT
  holding opened, or the referee was asked. `state` is then one of these:
  - `working`: the claim is still running, or it stopped and can go on from Logos Pioneers →
    Collections with Try again. This includes a referee refusal after paying. Nothing is paid
    twice.
  - `verified` or `sent`: the referee accepted, and the copy is on its way.
  - `landed`: the copy is in a block. A request for a game whose copy you already hold answers
    `landed` with its number, and pays nothing.
- `ok: false` only when nothing was started. `state` is then:
  - `refused`: a refusal before paying, such as too little LEZ, a run record that is too long,
    a game without Finisher NFTs, or a run record whose game root is not one the referee lists
    exactly (for example a `cid://…` form).
  - `cancelled`: you pressed Cancel or Close, or nobody pressed Claim within 9 minutes.
- A second request for a claim that is already running starts nothing new. It answers
  `ok: true`, `working`: "Logos Pioneers is already working on this claim. See Logos Pioneers →
  Collections."

## Fixes after the first live claim

- A claim that runs past 9 minutes now answers `working` (`ok: true`), no longer a refusal, so
  LNS Browser never offers to pay a second time.
- A second request for the same game, or the same run, while a claim runs joins that claim
  instead of starting another.
- A network that stops answering no longer holds a claim step for 15 minutes:
  - every call the helper makes to the sequencer has a time limit (10 s to connect, 60 s per
    request);
  - the wait for a transaction to land has a fixed total;
  - Logos Pioneers stops a paid step that runs too long (5 minutes for opening the holding,
    scaled by size for the run record).
- When a step stops, the chain is checked first. "Nothing was paid" is said only when no
  transaction went out and the account's nonce did not move. A holding that opened anyway is
  used.
- Messages are plain words. For example: "The network didn't answer while opening your NFT
  holding. Nothing was paid for it. Try again."
- A run record whose game root is not exactly one the referee lists is refused before anything
  is paid.
- The claim sheet scrolls into view when a request arrives. Its "holds N LEZ" line is read again
  after each paid step.
- A claim the referee accepted and then lost no longer shows "on its way" for ever. The same
  stored run record and the same NFT holding are sent again, and nothing new is paid. If the
  referee refuses it then, the claim says why, with Try again.
- Every claim on its way is checked, not only the latest one: for 15 minutes after it was sent,
  and for 15 minutes again each time Logos Pioneers is opened.
- Leaving the claim sheet (Cancel, Close, or no press for 9 minutes) answers "working", not
  "cancelled", when the run record or NFT holding was already paid for.
- The sheet's buttons wrap on a narrow window, so Cancel stays on screen at 390 px.
- The sheet names the game as the referee lists it. The asking app's name appears only in the
  "Asked by" line, without right-to-left or other direction characters.
- Whether a claim is paid for is judged per game, not per run: once a run record or the NFT
  holding was paid for, every answer for that game is "working", even for a newer run, and
  Cancel no longer says nothing was paid.
- A request that arrives while another claim runs or another sheet is open answers that game's
  own state (landed, or working if paid); only a game with nothing paid is told to wait.
- A claim the referee lost and can't be reached for is sent again every few minutes while Logos
  Pioneers is open, also after Check now or a restart. After about 9 minutes of resends the claim
  says the referee couldn't be reached and offers Try again, which pays nothing new.
- The "not enough LEZ" sheet reads the balance every 12 seconds and turns Claim on by itself
  once the faucet's LEZ arrives.
- A refusal ends the sheet (Basecamp takes one answer per request): ask again from LNS Browser,
  or use Try again on the claim in Collections.
- Opening the NFT holding gives up within 5 minutes on a silent network, the new account and the
  wallet's wait included.
- Get test LEZ on the claim sheet asks the faucet the way the first steps do, by the main
  account's initial key, so it works for an account never used on chain.
- A finished sheet for one game no longer shows another game's progress when that game is tried
  again from Collections.
- A request whose run can't be read, or whose sheet the core didn't answer in time, waits for
  the saved claims before it answers. Its sheet says "Checking this run…" and has no Close until
  then. If the saved claims can't be read either, the answer is "working", never a refusal.
- A refused sheet names the game when Logos Pioneers knows it. A game that already landed ends
  the sheet with its own state.
- A games list from the referee that leaves a game out, as just after it restarts, no longer ends
  a paid claim for good. The claim says to press Try again in a few minutes, and the stored run
  record is kept.
- A new run handed over while an earlier run's record was still being stored finishes storing
  that record. It doesn't pay for a second one: the sheet says "at most" what is left.
- A copy the referee printed after its claim was marked lost is found in the NFT holding on
  chain, so the claim shows as landed with nothing paid or sent.
- Answers to LNS Browser for a game paid for in part never say "Nothing was paid". A claim the
  referee refused for good answers with its own reason, since Try again can't help there, and
  leaving the sheet for a newer run of that game says to claim again from the finish screen. An
  NFT holding whose send may still land is never called unpaid on a later try.
- A Finisher claim needs the proving tools, also with Names Wallet. Without them Claim stays off
  and the sheet offers to install them; Claim turns on once they're ready. A claim or Try again
  without them pays nothing and says to install them, no longer "Try again in a minute" for ever.
- The claim sheet's cost line covers each transaction's fee reserve, which is lower than before:
  a claim with a 15,633-byte run record and a new holding now shows about 2.1M LEZ (it reserves
  about 1.0M and pays about 0.5M).

## Room entry

- An entry is followed from the moment it goes out. If you close Logos Pioneers while your entry
  waits for its block, it knows the entry when you open it again: the page shows that the entry
  is on its way, turns the Enter button off, and updates itself when the entry lands. Nothing is
  paid for a second proof.
- A new proof is held for 60 minutes after an entry was sent (it was 15 minutes from approval),
  so a slow network can't lead to paying twice. After an entry goes out, it counts as failed
  only when the sequencer refused it before taking it, or it reverted; a lost connection, a
  stopped helper or a timeout counts it as sent.
- An entry still running counts as on its way, also after closing and reopening the Logos
  Pioneers tab, so the Enter button stays off.
- If an entry is not on chain 60 minutes after it went out, the page says so (NOT_LANDED) and
  offers Try again. An entry that reverted while Logos Pioneers was closed shows the reason.
- If the Logos Pioneers page is closed while the room proof is being made, or the entry step
  stopped before its send, opening it again goes on with that proof and enters the room with the
  note typed before, without a new press. Only the entry's fee is paid; the proof is not paid again.
- A new room proof request uses an earlier unused proof when there is one, and waits while an
  earlier proof is sent and not yet in a block. A sent proof that never lands ends at its expiry,
  or after 60 minutes.
- An entry whose place was taken by another transaction ends with Try again after about a minute,
  not after the hour.
- A refused entry says why in plain words and is not ticked as posted; "You would be #N" is
  read again.

## Known limits

- The claim sheet's costs are estimates of the fee reserves, so the balance check is not too
  tight. The two live claims on testnet 0.4.1 (2026-12-24) each paid about 0.5M LEZ in all.
- If opening the NFT holding needs the fallback (a fresh holding account funded with 3M LEZ), the
  estimate leaves out that 3M; a claim short of it stops after the run record is stored, and Try
  again after a top-up reuses the record.
- A referee that never answers keeps a claim marked verified, with Check now but no Try again.
  Only a referee that says it lost the claim leads to Try again. A lost claim is sent again only
  while Logos Pioneers is open.
- A run record's last part (its manifest) that lands more than 2 minutes after it was sent may
  be stored a second time by Try again: the upload checks the chain for it only within that time.
  This upload code is shared with pictures and art lists and changes in a later helper.
- A new run that names a different copy of the game (another root) while an earlier run's record
  is still being stored is stored as its own record. What the earlier upload sent is not reused.
- When a new run finishes an earlier run's upload, the referee judges the earlier run. If it
  refuses that run, claiming with the new run again pays for the new run's record.
- A game the referee really removes from its list stops each Try again at the list, with "doesn't
  show this game just now", rather than with the referee's own refusal.
- An entry that never left the computer, because the connection failed right at the send, is
  also held for 60 minutes before a new one is offered.
- An answer lost while the proof itself is sent, or quitting Basecamp just after the proof went
  out, can still cost a second proof. The same holds for the move to private and the NFT claim.
- After a refused entry, one whose place was taken by another transaction, one that never landed
  or one that reverted, Try again makes and pays for a new proof (and its move to private).
- Creating a collection, claiming a copy and storing pictures in Collections need the proving
  tools too, but are not held back without them yet: they stop with an error that doesn't name
  the tools. Install them first (on the Your Pioneer tab, or from a Finisher claim sheet when
  Logos Pioneers uses Names Wallet). The Finisher claim already checks.
- After those 15 minutes, a claim on its way is looked at only when you press Check now, once per
  press, so a copy that landed can still read "on its way" until then.
- Proving tools that are installed but broken (they answer with the right version, yet can't
  run) are not recognised: storing the run record then says the network didn't answer, and Try
  again says the same. Nothing is paid. Install the proving tools again from a claim sheet.
- When opening the NFT holding fails, the sheet says "Nothing was paid for it" about the holding;
  a run record already stored was paid for and is kept for Try again.
- Get test LEZ on the claim sheet is the first steps' faucet, which gives each account its Logos
  Pioneers funds once. An account that already had them is told so by the faucet and needs LEZ
  from elsewhere; a room entrant usually has enough left for a claim.
- LNS Browser hears only Logos Pioneers' answer to its request. If a claim is finished later from
  Logos Pioneers → Collections (Try again), the copy shows there; LNS Browser's finish screen
  shows it after you press its claim button again, which costs nothing.
- On a slow network a run record can take longer than the upload's time limit to land in a
  block. The sheet then says so and offers Try again, which checks what was stored first.
