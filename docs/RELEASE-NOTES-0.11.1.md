# Logos Pioneers 0.11.1 with wallet module 0.9.1 (release candidate)

- **After an update, Send and the other steps work at once.** The module from before the update could
  leave a read of your wallet running, for half an hour after a long time offline, and every step
  was refused meanwhile. Logos Pioneers now ends such a read within a few seconds. It only ever ends a
  read: a step that sends, or may be sending, is never stopped.
- When an earlier step is still sending, the words say so, that nothing new was sent, and how long
  it can take.
- Updating Logos Pioneers now brings the wallet module it needs (0.9.1) with it. Where the module is
  still older, the line under an NFT names it: "Logos Pioneers Wallet".

Core 0.9.1; the helper is the one of 0.11.0 (0.6.0), unchanged.
