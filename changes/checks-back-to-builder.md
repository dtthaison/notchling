---
kind: feature
---

A delegated job that may write now runs its rule's full loop. When a project check fails after the job, the failure goes back to the same builder as a fix round, the way a review finding does, and checks and findings share the 3 rounds. The reviewer sees only the fix since the last reviewed commit, and not the author's own model: a check step that lists `NOTCHLING_REVIEW_SINCE` and `NOTCHLING_REVIEW_NOT_BY` under `env.pass` gets both. When the rounds run out, the job moves once to the stronger model the Cost Profile picks for the next role up (Fix, then Judge, then Hardest); if that also fails, the result says a person must decide (`needsPerson`). `notchling delegate` records each round (`review.log`), the stronger model (`review.escalatedTo`) and `review.needsPerson`. Codex write jobs now take their default check commands from `.notchling/checks.json` like Claude and Antigravity jobs, and are told which checks to run.
