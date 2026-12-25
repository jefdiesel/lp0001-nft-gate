# Logos Pioneers 0.8.0: release notes

App 0.8.0, core `logos_pioneers_core` 0.6.0, helper `pioneers-cli` 0.3.1 (the same file as 0.7.2).
Built on 0.7.2: everything in its notes still applies.

## Portraits tab

A third tab, **Portraits**, draws sets of original 24 × 24 pixel portraits and turns them into
a collection with one picture per copy. See [PORTRAITS.md](PORTRAITS.md) for how they are drawn
and the full rarity table.

- **Seed and count.** The tab opens with a random seed (e.g. `K7QH-2MXA`). Type your own, or
  press **Shuffle** for a new one. Choose 1 to 100 portraits (the faucet can pay for storing up
  to 100 pictures) and press **Generate**. The same seed always gives the same portraits, and no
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

## Collections and the proving tools

Add collection, Resume and Claim now wait until Logos Pioneers' proving tools are installed,
with an Install proving tools button beside them (and beside each Try again that waits), and the
core refuses them before anything is paid or sent (this fixes the 0.7.2 known limit).

- A claim that was already sent and isn't on chain yet stays followable without the tools: its
  Claim checks that claim, says whether it landed or no copy came, and never sends a second one.

## Core

Three new owner-only methods: `portraits_generate`, `portraits_replace` and `portraits_save`
(see PORTRAITS.md). `collections_state` also lists `sent_claims` (`{config, job_id}`): the
collections whose claim was sent and isn't seen on chain yet, which Claim follows. Saved
pictures live under the core's data folder in `portraits/`. A saved folder stays while an
unfinished collection still reads from it; older ones go on the next save.

## Known limits

- The trait-count list is not on chain: mint v2 (one picture per copy) has no description field.
- A set of more than 100 portraits isn't offered, because the faucet can pay for up to 100 pictures.
- The seed and each portrait's traits are not on chain either; only the pictures are.
- Storing the pictures takes a while: each is stored on its own. A set of 100 took 6 hours on
  testnet 0.4.1 (2026-12-24, about 3.5 minutes a picture), then a few minutes to create and list
  the collection. Keep Basecamp open until it says the collection is listed.
- A claim cut off by closing Basecamp before it was sent through comes back as stopped. Its Try
  again waits for the proving tools like any new claim; Refresh still finds a copy that landed.
  Try again reuses the same holding, so it can never make a second copy.
- When a claim was in a block but no copy came, its words say "Press Try again"; in the
  collection's own row that button is called Claim.
- An app asking Logos Pioneers to enter the room is not checked for the proving tools first (as in
  0.7.2): without them the entry fails with the helper's own words, and nothing is sent.
