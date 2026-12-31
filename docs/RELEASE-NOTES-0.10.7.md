# Logos Pioneers 0.10.7 (release candidate)

0.10.6 was a test build only.

- **The claim page fits narrow windows.** "Add LEZ from Names Wallet" ran off the right edge at 700 px and less.
- **The NFT you asked for last is the one you see.** Asking for a second one in Zombies, while the first still
  waited for Claim, used to show the first one.
- **A sent NFT leaves a trace.** Until it is in a block, a line under Your copies says so.
- **No network, plain words.** No addresses or raw network errors. When the network is back, the picture, the
  room and the list of collections are read again by themselves.
- **The first "Add LEZ from Names Wallet" ends on the payment.** After you shared an account, Names Wallet
  switched back to Pioneers and its payment page stayed hidden behind it.
- **Keyboard.** Tab reaches the text boxes and the pictures, Return opens a picture, and the page follows.
- Portraits says a wrong number once, and stops saying it when you correct it.

App only; the wallet module stays at 0.8.2 and the helper at 0.5.1. Nothing stored changes, so going back
to 0.10.5 or 0.10.4 works.
