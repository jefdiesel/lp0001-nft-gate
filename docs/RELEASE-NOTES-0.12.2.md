# Logos Pioneers 0.12.2 with wallet module 0.10.2 (release candidate)

- **Your piece follows the testnet.** The testnet sometimes replaces a new block. A claim in it is then drawn again, and you may get another piece. Pioneers now shows the piece you have everywhere: after a claim, in Collections, when you download or share it, and when you send it. If it changes while the claim page is open, the page says so. A claim whose block is gone for a moment shows as being drawn, not as lost.
- **Download and share buttons show at once.** They used to appear up to a minute after you opened a piece. They now say "Reading the chain…" until they can be pressed.
- **Share and Download check first.** Before a file is saved or X or Somewhere opens, Pioneers checks that the piece is still yours. If it changed, it shows the right one and opens nothing.
- "Nobody has claimed this piece yet" is only said after a finished look at the chain.
- After "Share on Somewhere", the page says what to do if you had already started a post there.

Known limits: as in 0.12.1. The app you claimed from hears about your claim once, so it has to look again itself to see a changed piece.
