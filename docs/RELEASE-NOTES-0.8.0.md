# Logos Pioneers 0.8.0: release notes (draft)

App 0.8.0, core `logos_pioneers_core` 0.6.0, helper `pioneers-cli` 0.3.1 (unchanged from 0.7.2).
Built on 0.7.2: everything in its notes still applies.

## Portraits tab

A third tab, **Portraits**, draws sets of original 24 × 24 pixel portraits and turns them into
a collection with one picture per copy. See [PORTRAITS.md](PORTRAITS.md) for how they are drawn
and the full rarity table.

- **Seed and count.** The tab opens with a random seed (e.g. `K7QH-2MXA`). Type your own, or
  press **Shuffle** for a new one. Choose 1 to 100 portraits (the faucet pays for storing up to
  100 pictures) and press **Generate**. The same seed always gives the same portraits, and no
  two portraits in a set look the same.
- **Six traits.** Kind (six skin tones, Robot, Stone, Skeleton, Lantern spirit), background,
  hair or hat (including a Pioneer hat, Lamp helmet, Node crown and Head lantern), eyes, mouth
  and accessory. 604,800 mixes in all.
- **Grid and large view.** Tap a portrait to see it large, with each trait's chance and how
  rare its whole mix is. **Replace** swaps it for a new one; **Remove** drops it. Portraits are
  drawn pixel for pixel, never blurred.
- **Make a collection from these** (Pioneers who entered the room) saves the pictures as
  240 × 240 PNG files of about 550 bytes each and opens the Collections tab's **Add a
  collection** form with:
  - the name `Portraits <seed>`;
  - copies = the number of portraits;
  - one picture per copy, in order (copy 1 = #1, the cover);
  - a **From Portraits** note listing the trait counts. A collection doesn't store a
    description, so this list stays in the app.
- From there it is the ordinary add, with the same cost line and the same approval and payment
  sheets. Nothing is sent or paid until you press **Add collection** there.
- The hand-off stops with a plain line when one picture per copy isn't offered, a collection is
  being added, or an unfinished collection waits.

The top tabs now wrap onto a second line in a narrow window.

## Finisher claim sheet

The claim sheet's cost line is lower and closer to what a claim reserves. It still covers the
fee each transaction reserves before it is sent (its max_fee), not only what it pays: on testnet
0.4.1 a claim with a 15,633-byte run record and a new holding reserved about 1.0M LEZ and paid
about 0.5M, and the sheet now says about 2.1M for it (0.7.2 said about 5.3M).

## Core

Three new owner-only methods: `portraits_generate`, `portraits_replace` and `portraits_save`
(see PORTRAITS.md). Saved pictures live under the core's data folder in `portraits/`. A saved
folder stays while an unfinished collection still reads from it; older ones go on the next save.

## Known limits

- The trait-count list is not on chain: mint v2 (one picture per copy) has no description field.
- A set of more than 100 portraits isn't offered, because the faucet pays for up to 100 pictures.
- The seed and each portrait's traits are not on chain either; only the pictures are.
- If opening a Finisher holding needs the fallback (a fresh holding account funded with 3M LEZ),
  the sheet's estimate doesn't include that 3M. A claim short of it stops after the run record is
  stored; Try again after a top-up reuses the record.
