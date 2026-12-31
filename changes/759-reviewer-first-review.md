---
kind: fix
---
`notchling bot review <pr>` now also reviews a draft that a bot opened. `--dry-run` on a `notchling bot` command no longer changes anything or makes a card, and a command with no dry run says so instead of acting. A review you ask for again after it hit its limit too often asks a tool again. The Builder no longer overwrites the text of a pull request whose branch someone else moved. When the Verifier waits, it says why for every tool, and a reproduction that ran and failed is reported as failed, not as unavailable.
