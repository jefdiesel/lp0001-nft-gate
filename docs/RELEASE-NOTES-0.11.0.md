# Logos Pioneers 0.11.0 with wallet module 0.9.0 (release candidate)

- **Send an NFT to another wallet.** Open a copy in Collections → Your copies and press Send. Copy
  the link for the other person: in Names Wallet they use it under Collectibles → Receive an NFT, and
  send you the account it gets ready. Paste that account. Logos Pioneers checks it on the chain,
  shows the NFT, the whole account and the fee, and sends only after you confirm. A send can't be
  undone.
- It says so before anything is sent when the account isn't ready for the collection, already holds
  an NFT, is your own, or isn't an account, and when the fee can't be paid.
- A send is remembered before it goes out. After a crash or a lost answer Logos Pioneers reads the
  chain to learn how it ended, and holds back a second send until then.
- The copy's number, its own picture, its words and a game's score are recorded for the account it
  was made into, so another wallet may show only the collection.
- Claiming a collection whose copy you sent asks first: it makes a new copy, in a new account, and
  pays its fee.
- The private Pioneer has no Send.

Core 0.9.0, helper 0.6.0 (in the app's package). The app also works with core 0.8.2 and later, and
then says that sending needs an update.
