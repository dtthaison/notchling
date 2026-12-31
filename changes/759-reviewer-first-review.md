---
kind: fix
---
`notchling bot review <pr>` now also reviews a draft that a bot opened, even when the Builder reviewed that commit itself before. `--dry-run` on a `notchling bot` command no longer changes anything or makes a card, and a command with no dry run says so instead of acting. A review that failed is tried again when you ask for it again, and so is a Builder review that hit its limit too often. The Builder no longer overwrites the text of a pull request whose branch someone else moved. When the Verifier waits, it says why for every tool. A reproduction that ran and failed is reported as failed, not as unavailable, and one that only met a usage limit is tried again later. After three limits, those of the judge included, the issue ends as failed with that reason.
