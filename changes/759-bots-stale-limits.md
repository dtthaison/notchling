---
kind: fix
---
Bots such as the Reviewer start again when a tool's usage limits haven't been read for a while, instead of waiting without end. They now treat only a short, standalone limit reply as a usage limit (capped at one hour), check every fallback pick against the same limits before running it, keep unknown-label measured limits blocking until their reset time, and record a hit only if the active account did not change during the run.
