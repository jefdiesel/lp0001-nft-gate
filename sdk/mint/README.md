# Mint: options for new collections

**Planned, not built yet.** Every mint program after v5 must offer the options below (decided
2026-12-30, after most of the first 852 Zombies went to what looks like one bot with many
wallets). Read this before starting a new mint program or collection.

Zombies and mint v5 stay as they are: v5 is immutable, and its config can't change after `Init`.

## Options, each off unless the creator turns it on

| Option | What it does |
|---|---|
| **Allowlist (WL)** | Only wallets on the creator's list can claim. |
| **Limit per wallet** | At most N claims for each paying wallet; with an allowlist, N can differ per wallet. |
| **Price** | LEZ paid to the treasury for each claim. |

They must work alone and together, for ordinary collections and for prompt collections.

## What exists in v5

- Price: in the program (`price`, `treasury`). The helper's `prompt-claim` refuses `price != 0`
  (`client/src/ops/prompt.rs`), so the app side is missing.
- `minter`: one account signs and pays every claim. Usable as an approval server, but not an
  allowlist: people can't claim for themselves.
- Limit per wallet: nothing.

## Proposed build (to be checked in design)

- **Allowlist without a server:** the config keeps a Merkle root over `(wallet, allowance)`; the
  claim carries the proof. The creator publishes the list so the app can make proofs.
- **Limit:** a counter account at a PDA of `(config, payer)`, raised in the same transaction as
  the print, so a refused claim counts nothing.
- **The payer must sign.** v5's claim checks the payer's grant itself only when there is a minter,
  and a price needs it for the transfer. With a list or limit the program must always require
  `Actor::native_balance(payer)` in the grants, or a claim could name someone else's wallet.
- **App:** the create screen offers the three options; the claim page shows the price, whether this
  wallet is on the list and how many claims it has left, before anything is sent.
- **Tests that must fail the claim:** not on the list, someone else's proof, a named payer who did
  not sign, one over the limit, price not covered, two claims in one block at the limit.

## Limits to state plainly

- A limit per wallet alone does not stop a bot: it makes more wallets. It works with an allowlist.
- A price stops little on testnet, where LEZ is free.

## Open questions, to settle before a deploy (fixed values)

- Can the creator change the list, limit or price, or pause, after the collection is made? If so,
  can they lock it for good?
- Is there a public phase after the allowlist phase?
