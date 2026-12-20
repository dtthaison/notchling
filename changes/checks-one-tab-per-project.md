---
kind: fix
---

Settings > Checks now shows one tab per project. A git worktree belongs to its main repository, so a scorecard read in a worktree updates the project's scorecard instead of adding a tab. Entries whose folder no longer exists are dropped when the scorecards load and each time the list is read. `notchling checks scan` and `notchling checks scorecard` resolve a worktree to its project the same way; the gate and approvals stay per worktree.
