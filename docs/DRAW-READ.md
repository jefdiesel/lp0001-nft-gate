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
- `settled` is how many of the first rows are fixed for good. LEZ can still replace a block for some hours after it came out. That is rare, and then the claims in it are drawn again. Show such a piece as drawn, but don't save it as final.
- `state`:
  - `complete`: every claimed piece is drawn.
  - `reading`: the chain is being read. Ask again.
  - `drawing`: a block or a drand round isn't out yet. This takes about half a minute after a claim.
  - `unreachable`: the network or every drand relay can't be reached now. What was read before is still in `rows`. The claims are safe.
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

## After a claim: `lez.nft.mint`

Ask with `{"version": "1", "config": "…"}` and no `prompt`. Logos Pioneers shows its sheet and answers:

```json
{"ok": true, "state": "landed", "message": "You got Skulls #904.", "config": "…", "number": 7, "row": 903, "piece": "Skulls #904", "holding": "…", "tx": "…"}
```

`piece` is the one name of what the person got: the collection's own name for that row, else `<collection> #<row + 1>`. Show that name, never the claim's `number` with a `#`.

The sheet waits about a minute for the draw. If it isn't there by then, `row` and `piece` are `null` and the claim is still landed: ask `draw_row` later. Other states: `working` (sent, not in a block yet), `cancelled`, `refused`. In all of them `row` is `null`.
