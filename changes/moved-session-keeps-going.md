---
kind: fix
---

A session moved to another account keeps going when that account becomes the main one right after (Fixes #683). Move All reads the lane's own files at that moment, moves every session still going there to the main login, and says so before it changes anything when one can't move. A lane that still holds a running session, also one in a terminal, is never removed. An ended session's record moves to the main login first; when both have one, the newer is shown and the older is kept in `~/.claude-lanes/.kept/`. Session moves, Move All and removing a lane now wait for each other, and `notchling accounts move-all` says why and exits with 1 when it had to put everything back or couldn't switch the account. A session that is slow to stop is waited for, and named if it still runs after that.
