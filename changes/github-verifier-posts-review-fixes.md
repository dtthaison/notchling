---
kind: fix
---
The Verifier's comments are checked against every value in the Vault before they go to GitHub, and nothing is posted when that check can't run. Pressing Send while Bots or the Vault is off, or when GitHub doesn't answer, keeps the card open with a note so you can press Send again. A Status change that fails after the comment landed no longer marks the comment as failed. A post cut short by a quit or crash is sent again on the next try. A re-check after a comment now shows the new comments to the Verifier. A newer verdict that holds its post removes the old card, an expired card can be asked for again, and `notchling bot status` follows the Bots switch.
