# Logos Pioneers 0.10.3 (release candidate)

- **Claims no longer wait for the balance refresh.** After a day away, Logos Pioneers reads every
  block since it was last open, and an NFT claim from another app waited behind that (17 minutes in
  one case). The refresh now gives way to the claim and goes on afterwards.
- **The claim is done once it is in a block.** It no longer reads the missed blocks before it says so.
- **The claim page's buttons stand beside the picture,** right under the facts, with the status
  below them. The picture is larger in a larger window.

Core 0.8.2, helper 0.5.1.
