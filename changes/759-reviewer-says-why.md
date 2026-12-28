---
kind: fix
---

Every failed or blocked Reviewer run now records a plain reason in `bot_runs.note` with no paths, tokens, emails, or prompt text, and runs that find nothing to review say why (for example bot drafts, untrusted authors, untrusted labels, or waiting after failure). Repeated Reviewer failures raise one Inbox notice per project until a review succeeds and back off per pull request head from 1 hour up to 24 hours. `notchling bot show reviewer` (`bots.get`) now includes additive `lastReviewedMs`, `lastFailedMs`, and `lastFailedReason` fields. (#759)
