# Logos Pioneers 0.10.1: release notes

App 0.10.1, core `logos_pioneers_core` 0.8.1, helper `pioneers-cli` 0.5.0. The app needs core 0.8.0.

## NFTs made from what you type

Another Basecamp app can hand over a collection and a prompt; Logos Pioneers shows one sheet and
claims the copy. Zombies is the first. A wallet can hold many copies of such a collection, and
Collections shows each one's prompt. No proving tools are needed.

- **The request:** `logos.request("lez.nft.mint", {version: "1", config, prompt}, callback)`, all
  strings. The asking app lists the intent under `uses`.
- **The answer:** `{ok, state, message, config, prompt, words, holding, number, tx}`. `state` is
  `landed`, `working` (sent, not in a block yet: ask again, nothing is paid twice), `taken`,
  `refused` or `cancelled`.
- Only free mint v5 collections without a minter can be claimed this way.
- Collections shows each Zombies copy as its own zombie, drawn from its prompt by `zombies_core`
  (an optional package). Without it, a copy shows the collection's picture.
- 0.10.0 was a test build with the same code; it was never public.
