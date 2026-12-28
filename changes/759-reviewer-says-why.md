---
kind: fix
---

Every failed or blocked Reviewer run now records a plain reason with no paths, tokens, emails, or prompt text — including when the pull request list can't be read, a run stops unexpectedly, or a repost fails. Runs that find nothing to review say why (for example bot drafts, untrusted authors, untrusted labels, waiting after failure, or today's reviews used up, which no longer counts as a failure). Repeated Reviewer failures raise one informational Inbox notice per project until a review succeeds, close it on success, and show it again on a new series of failures; pull request list failures are counted apart and clear on the next readable list (including not modified). Heads waiting to retry no longer block other pull requests from using a run's slots, and `notchling bot show reviewer` now says when and why the Reviewer last reviewed, failed, or is being held from starting. (#759)
