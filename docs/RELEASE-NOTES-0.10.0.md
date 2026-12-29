# Logos Pioneers 0.10.0: release notes (not released)

App 0.10.0, core `logos_pioneers_core` 0.8.0, helper `pioneers-cli` 0.5.0. The app needs core 0.8.0.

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
- Known limit: Collections shows the collection's picture for every copy, not each copy's own.

## The signed files (installed on real Basecamps since 2026-12-29)

A public release must be these exact files, or carry a higher version: Basecamp doesn't replace a
package with another build of the same version. They claimed a copy end to end on the testnet
(collection `9aw1Uxuk6pEkuyvJBnexoRFpUyjNCTp3zf2e4jPndmwD`, one copy, full).

```
ce12835bb7de6a437312bcb0b010a688c490ac82c3951855049b8b9e32cb015e  logos_pioneers_core-0.8.0.lgx
b608f1347a65804b06dca87044689020ec6f71c28fb0b662cdab2c2c327e5227  logos_pioneers-0.10.0.lgx
43951aafad85e1183c7d632f2de6f92e4ea4ac1a4da8e0daff319bd839f97224  zombies_core-0.2.1.lgx
6bc32a5ce46ccd8592c8e274f07fd6f0c000eacfce8151524af5692485fb2a6b  zombies_ui-0.2.1.lgx
```
