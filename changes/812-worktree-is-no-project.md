---
kind: fix
---
A git worktree is no longer set up as a project of its own. Checks, scorecards, Gate on Stop and upgrades belong to the repository's main folder, old worktree entries are folded into it or dropped, checks approved in each worktree stay approved, and the card shows which folder it is about.
