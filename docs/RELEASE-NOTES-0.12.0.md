# Logos Pioneers 0.12.0 with wallet module 0.10.0 (release candidate)

- **Random collections.** An app can offer a collection where nobody knows beforehand which piece they
  get. You press Mint in that app and approve the claim here. About half a minute after your claim is on chain, your
  piece is drawn and shown, with its traits. No piece comes up twice.
- **The draw is public.** It comes from the block your claim is in and a drand random number that is
  published at least 30 seconds later. Anyone can work it out again. Needs an internet connection to a drand
  server; if none answers, your claim is safe and the piece shows later. Whoever makes the blocks could
  influence a draw; nobody else can. Near the end of a collection, people can work out which pieces are left.
- **Collections** draws your own piece of such a collection from its parts, with its traits and how many share
  them. Send uses the same name.
- From 0.11.1: after an update, Send and the other steps work at once; an update brings the wallet module it needs.

For builders: mint program v6 `Go15JrG42mH6MdKfA82b27XD7sAdCRHF8GzbsKAoa6oL` (immutable, LEZ testnet 0.4.1; format in
`programs/mint/V6.md`), other apps can ask which pieces are drawn (`docs/DRAW-READ.md`). The program has an allowlist, a limit per
wallet and a price, all off unless the collection's maker sets them; this release claims only from collections without them.

Helper 0.7.0.
