---
kind: fix
---
Checks: the Review item counts Notchling's own Reviewer bot. When the project's Reviewer is on and bots are on, the item is met and its line says Notchling Reviewer with how active the bot is, so the scorecard and its upgrade jobs no longer suggest adding another review tool. A worktree or another checkout of the same repository counts too, and turning the Reviewer on or off shows at once without a rescan. When bots are off, or Notchling can't tell yet, the line says so. Code owners still count as before.
