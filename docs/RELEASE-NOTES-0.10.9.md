# Logos Pioneers 0.10.9 (release candidate)

- **A long collection can no longer take Basecamp down.** Qt 6.9.2, which Basecamp uses, crashes when an app
  adds and removes entries in the same table again and again. Pioneers did that for every picture and every
  name it looked up.
- **Many copies open faster.** With 100 copies the app froze for up to 9 seconds at a time while their pictures
  came in. Now it stays usable, and all pictures are there in half the time.

App only; the wallet module stays at 0.8.2 and the helper at 0.5.1. Nothing stored changes, so going back
to an earlier version works.
