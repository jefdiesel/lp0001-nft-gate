# Portraits (Logos Pioneers 0.8.0)

The **Portraits** tab draws a set of original 24 × 24 pixel portraits from a seed, then hands
them to the Collections tab's own **Add a collection** form as one picture per copy. Logos
Pioneers draws every portrait itself (`logos_pioneers_core`, `portraits.rs`): the head shapes,
colours, traits and drawings are ours, made for Logos Pioneers.

## How a portrait is made

- **Seed.** 1 to 32 characters: letters A–Z or a–z, digits, spaces, `-`, `_` or `.` (trimmed).
  The tab starts with a random seed such as `K7QH-2MXA`; **Shuffle** picks a new one and draws.
- **Draws.** Portrait number *n* of a seed is fixed by SHA-256 of
  `logos-pioneers/portraits/v1 ‖ 0x00 ‖ len(seed) ‖ seed ‖ n` (one zero byte; `len(seed)` and `n` as little-endian u64s). Bytes 4i..4i+4
  of the hash, as a little-endian u32 modulo 1000, pick trait *i* by the weights below. There are
  no floats and no system randomness, so **the same seed always gives the same portraits, byte for
  byte**, on every machine.
- **No repeats.** A set takes draws 0, 1, 2, … and skips a draw whose six picks match one already
  in the set, so no two portraits of a set look the same. **Replace** takes the next draw after
  the last one looked at whose mix matches none of the set. **Remove** drops one.
- **Drawing.** Layers on a 24 × 24 grid: background, shoulders in a jacket, neck, head (each kind
  has its own front-facing head shape), hair or hat, a dark outline round the whole figure, then
  shading, eyes, mouth and accessory. Hair and jacket colours follow from the six picks, so one
  mix always looks the same.
- **Picture.** Each grid pixel becomes a 10 × 10 block (nearest-neighbour, no smoothing): a
  240 × 240 indexed PNG of about **550 bytes** (at most about 700 in tests, always under 4 KB).
  The faucet can pay for storing up to 100 pictures (a Pioneers account that already holds
  enough pays itself), so a set is 1 to 100 portraits.

There are 10 × 10 × 12 × 8 × 7 × 9 = **604,800** different mixes, and every one draws a different picture (a core test draws them all: no trait ever hides another completely). A portrait's rarity is the
product of its six chances; the large view says "About 1 in N portraits has this exact mix".

## Rarity table

Weights are out of 1000 in each trait. Skipping a repeated mix within a set changes these
chances by a hair; over many sets they hold.

<!-- rarity:start (generated from portraits.rs; a core test checks it) -->
| Trait | Value | Weight | Chance |
|---|---|---:|---:|
| Kind | Light skin | 140 | 14.0% |
| Kind | Fair skin | 140 | 14.0% |
| Kind | Golden skin | 140 | 14.0% |
| Kind | Tan skin | 140 | 14.0% |
| Kind | Brown skin | 140 | 14.0% |
| Kind | Deep skin | 140 | 14.0% |
| Kind | Robot | 60 | 6.0% |
| Kind | Stone | 45 | 4.5% |
| Kind | Skeleton | 35 | 3.5% |
| Kind | Lantern spirit | 20 | 2.0% |
| Background | Slate | 150 | 15.0% |
| Background | Moss | 130 | 13.0% |
| Background | Brass | 120 | 12.0% |
| Background | Dusk | 120 | 12.0% |
| Background | Sky | 120 | 12.0% |
| Background | Rose | 110 | 11.0% |
| Background | Sand | 110 | 11.0% |
| Background | Night sky | 60 | 6.0% |
| Background | Sunrise | 50 | 5.0% |
| Background | Signal grid | 30 | 3.0% |
| Hair or hat | Bare | 120 | 12.0% |
| Hair or hat | Crop | 130 | 13.0% |
| Hair or hat | Parted | 120 | 12.0% |
| Hair or hat | Curls | 110 | 11.0% |
| Hair or hat | Long locks | 110 | 11.0% |
| Hair or hat | Top knot | 80 | 8.0% |
| Hair or hat | Pioneer hat | 100 | 10.0% |
| Hair or hat | Lamp helmet | 80 | 8.0% |
| Hair or hat | Laurel | 60 | 6.0% |
| Hair or hat | Sprout | 50 | 5.0% |
| Hair or hat | Node crown | 25 | 2.5% |
| Hair or hat | Head lantern | 15 | 1.5% |
| Eyes | Bright | 250 | 25.0% |
| Eyes | Sleepy | 160 | 16.0% |
| Eyes | Wide | 140 | 14.0% |
| Eyes | Wink | 100 | 10.0% |
| Eyes | Round specs | 130 | 13.0% |
| Eyes | Monocle | 80 | 8.0% |
| Eyes | Signal visor | 100 | 10.0% |
| Eyes | Star eyes | 40 | 4.0% |
| Mouth | Calm | 230 | 23.0% |
| Mouth | Grin | 200 | 20.0% |
| Mouth | Smirk | 160 | 16.0% |
| Mouth | Surprised | 130 | 13.0% |
| Mouth | Whistle | 110 | 11.0% |
| Mouth | Toothy grin | 100 | 10.0% |
| Mouth | Tongue out | 70 | 7.0% |
| Accessory | None | 300 | 30.0% |
| Accessory | Pioneer scarf | 130 | 13.0% |
| Accessory | Freckles | 120 | 12.0% |
| Accessory | Compass pendant | 100 | 10.0% |
| Accessory | Node pin | 100 | 10.0% |
| Accessory | Plaster | 80 | 8.0% |
| Accessory | Firefly | 70 | 7.0% |
| Accessory | Hand lantern | 60 | 6.0% |
| Accessory | Feather | 40 | 4.0% |
<!-- rarity:end -->

## Making a collection

**Make a collection from these** (room entrants only) reads the collections list first. It stops
with a plain line if one picture per copy isn't offered, if an unfinished collection waits
(finish or discard it first), or if a collection is being added. Otherwise the core writes the
set as `portrait-001.png` … in a folder of its own under its data folder
(`portraits/<id>/`), and the Collections tab opens **Add a collection** with:

- the name `Portraits <seed>` (edit it as you like);
- copies = the number of portraits;
- **one picture per copy** in set order (copy 1 = #1, the cover), checked by the form's own
  picture check;
- a **From Portraits** note with the trait counts. A collection doesn't store a description
  (mint v2 has no field for one), so this list stays in the app.

From there it is the ordinary add: the same cost line, the same approval and payment sheets.
Nothing is sent or paid before you press **Add collection** there. A saved folder stays while an
unfinished collection still reads its pictures; older saved folders are removed on the next save.

## Core methods (owner only)

| Method | What it does |
|---|---|
| `portraits_generate(seed, count)` | `count` (text, 1–100) portraits: draw number, six traits with weight and percent, `one_in`, 24 × 24 RGBA (`rgba_b64`) and the PNG's size, plus `last_draw`. |
| `portraits_replace(seed, args_json)` | `{after, keep}`: the next draw after `after` whose mix matches none of `keep`. |
| `portraits_save(seed, draws_json)` | Writes the draws (copy order) as PNG files and returns `paths`, `sizes`, `folder`, `name`, `description` and `counts`. |
