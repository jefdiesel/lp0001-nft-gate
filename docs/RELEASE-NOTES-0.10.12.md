# Logos Pioneers 0.10.12 with wallet module 0.8.4 (not published)

- **A claim cut off while it is being sent is remembered.** If Basecamp closed or crashed at that
  moment, asking for the same words again offered Claim as if nothing had happened. Now Logos
  Pioneers looks on the chain first. If the NFT arrived, it shows it. If not, it says "This claim may
  still be on its way", and claims again only after "Claim again".
- Your copies shows such a claim after a restart too, for up to 10 minutes.
- The same for claims from Collections, for adding a collection (the first Resume says that it may
  still arrive), and for opening the account of a game NFT.

Core 0.8.4, helper 0.5.1 (the same file). The app also works with core 0.8.2, and core 0.8.4 with
app 0.10.9.
