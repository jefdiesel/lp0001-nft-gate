# Which pieces have been drawn: a read for other apps

Logos Pioneers core 0.10.0 and newer (module `logos_pioneers_core`). Any app may call these two. They need no wallet, no approval and no payment.

A mint v6 collection numbers its claims 1, 2, 3… Which piece a claim gets is drawn from the block the claim is in and from a drand round that comes out after it. A piece is a **row** of the collection's table, counted **from 0**: row 0 is a real piece. In an `nft-parts/v1` file that is `rows[row]`.

## `draws(config)`

`config` is the collection's config account (base58 text).

```json
{"ok": true, "config": "…", "copies": 1111, "minted": 42, "drawn": 40, "settled": 12,
 "rows": [17, 903, 0], "state": "drawing", "message": "2 pieces are still being drawn.", "again_ms": 5000}
```

- `rows[i]` is the row of number `i + 1`. Its length is `drawn`, and no row is there twice. (The example is cut short.)
- `minted` is how many are claimed. When `drawn` is smaller, the last ones are still being drawn. The list grows at its end.
- `settled` is how many of the first rows are fixed for good. LEZ can still replace a block for some hours after it came out. That is rare once it has 3 blocks on top, and then the claims in it are drawn again. Show such a piece as drawn, but don't save it as final.
- `state`:
  - `complete`: every claimed piece is drawn.
  - `reading`: the chain is being read. Ask again.
  - `drawing`: a claim's block doesn't have 3 more blocks on top yet (core 0.10.2), or its drand round isn't out. This takes about 3 minutes after a claim, longer when the testnet stalls. The early row is never told: the testnet often replaces its newest block.
  - `unreachable`: the network or every drand relay can't be reached now. What was shown before is still in `rows`, also after a restart. A row is taken back only when its block was read and is another one, or is gone. The claims are safe.
- `message` says the same in plain words, "" when complete. `again_ms` is when asking again is useful.
- Before anything was read, `copies` and `minted` are 0 and the state is `reading` or `unreachable`. Don't show "0 claimed" then.

## `draw_row(config, number)`

`number` is the claim's number as text, from "1".

```json
{"ok": true, "config": "…", "number": 7, "row": 903, "state": "drawn", "message": "", "again_ms": 0}
```

`row` is `null` unless `state` is `drawn`. Test it with `row === null`: 0 is a piece. The other states are `reading`, `drawing` and `unreachable` as above, and `unclaimed` when nobody has that number yet.

## Refusals

`{"ok": false, "error": "…"}`: the account isn't a mint v6 collection, `number` isn't a number the collection has, or this network has no mint v6.

## Calling it

Both answer within about 2 seconds and go on reading in the background, so ask again after `again_ms` instead of waiting. Blocks and rounds are kept on disk, and each is fetched once.

## A claimed piece as a file, and sharing it (core 0.10.1)

Three more that any app may call, each from a button the person pressed. All arguments are text. A refusal is `{"ok": false, "state": "…", "error": "…"}`, with `error` in words to show.

- `piece_png(config, row)` answers `{"ok": true, "name": "Skulls #904", "bytes": 9120, "png": "…"}`: base64 of a PNG of about 1024 a side, each pixel of the art made the same whole number of pixels. A larger picture is made smaller. Only a claimed piece has one. Other states: `unclaimed`, `reading`, `drawing`, `unreachable`, `unsupported`, `bad_request`, `failed`.
- `piece_save(config, row)` writes the same PNG into the person's Downloads folder and answers `{"ok": true, "file": "Skulls-904.png", "path": "…"}`. It never replaces a file: another picture with that name becomes `Skulls-904-2.png`. Also `refused` (the system doesn't let Basecamp write there) and `busy` (one a second).
- `share_x(text)` opens X's page for writing a post, with `text` in it, in the person's browser: `{"ok": true}`. At most 400 characters, no control characters, one in 3 seconds (`busy`). It posts nothing.

Besides random collections, `config` may be one of numbered copies (mint v1 to v3): row 0 is copy 1. NFTs made from a prompt or a game's run are `unsupported`.

Basecamp passes at most 65,536 characters in one string between apps. Cut `png` into parts before handing it to another app in an intent.

## After a claim: `lez.nft.mint`

Ask with `{"version": "1", "config": "…"}` and no `prompt`. Logos Pioneers shows its sheet and answers:

```json
{"ok": true, "state": "landed", "message": "You got Skulls #904.", "config": "…", "number": 7, "row": 903, "piece": "Skulls #904", "holding": "…", "tx": "…"}
```

`piece` is the one name of what the person got: the collection's own name for that row, else `<collection> #<row + 1>`. Show that name, never the claim's `number` with a `#`.

From core 0.10.2 the answer comes as soon as the claim is in a block, so `row` and `piece` are missing for a new claim: it is landed, and its piece is known about 3 minutes later. Ask `draw_row` or `draws` until then, and say that the mint is on chain.

A block that isn't final (about ten hours on the testnet) can still be replaced. Its claims are then drawn again, so a piece you were told can change in rare cases, and so can the claim's `number`. `settled` in `draws` counts the rows that can't change any more. Ask `draws` again for a few minutes after a piece came out, and show the new row when it differs. While a read is under way, `piece_png` and `piece_save` answer `reading` for a row that could change: ask again after a second or two.

 Other states: `working` (sent, not in a block yet), `cancelled`, `refused`. None of them has a `row`. (Logos Pioneers 0.12.0 sent `null` there, and Basecamp dropped such an answer whole.)
