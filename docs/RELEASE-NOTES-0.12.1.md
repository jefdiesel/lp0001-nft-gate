# Logos Pioneers 0.12.1 with wallet module 0.10.1 (release candidate)


- **Download and share a piece.** Your piece's page and the page after a claim have three buttons: Download puts the picture in your Downloads folder, Share on X opens X with a text you can change, and Share on Somewhere hands the picture and text to Somewhere. You press post there yourself. Somewhere needs a version that takes pictures from other apps; until you have it, the button says so.
- **The claim page shows your piece only.** For a random collection it shows a "?" until yours is drawn, no longer a picture of the whole collection. A piece that is drawn late appears by itself.
- **A slow testnet is said.** After 90 seconds without a block the page says so, and you can close it. Your claim goes on.
- **The app you came from hears how it ended.** After a cancel, or a claim that wasn't confirmed or drawn yet, Basecamp dropped the answer, so the app could say that nothing had changed.
- The fee shown before a claim is now close to what is paid (it was about 24% too high).
- "Back to" uses the app's name.

For app makers: `piece_png`, `piece_save` and `share_x` in `docs/DRAW-READ.md`.

Known limits: NFTs made from a prompt (Zombies) and game NFTs with a picture of their own have Share on X only.
