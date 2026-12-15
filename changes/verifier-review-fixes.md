---
kind: fix
---
A Verifier check stopped before it starts no longer frees an extra check past the daily cap. `notchling github poll` waits out GitHub's rate limits and refusals and asks each repository at most once a minute. A card you send still posts while the Verifier is paused, and resuming clears its failed-post count.
