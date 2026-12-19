---
kind: fix
---
Checks no longer ask again for every worktree of the same project: a worktree whose checks are exactly the ones you approved in another worktree of that repository uses that approval with no card, while changed checks still ask. A gate you turned off stays off, and offers and cards for removed worktrees go away.
