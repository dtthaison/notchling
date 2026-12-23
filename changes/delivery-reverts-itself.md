---
kind: feature
---

The merge train now takes back a landing that breaks the main branch. When a check on main fails after pull requests landed without a person, and fails again when run once more, the train holds the project, lowers its Autonomy by one level, opens a revert pull request and lands it once its checks pass, then lets itself go on. It never reverts what a person approved, and it tells you when a person has to look. This works from phase 3 with a delivery App. (Part of #528)
