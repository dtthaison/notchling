---
kind: feature
---
The Reviewer can post its review on the pull request through the Organization's GitHub App: one comment-only review per head, with line comments on changed lines, the rest in the summary, and the findings fixed since the last head. It reads the project's rules from the base branch, never from the pull request. Posting is off until it is turned on for the project, and `bots.reviews` shows `posted`, `reviewUrl` and `fixed`.
