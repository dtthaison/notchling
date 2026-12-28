---
kind: fix
---

When a turn of a Codex or Antigravity session fails, its chat now says so and why, on the Mac and on the phone, until the next turn starts. It is not repeated when the conversation already shows the error, and nothing is said for a turn that was stopped. `notchling sessions --json` carries the reason as `turnFailed`, with secrets masked and a long one cut. A turn of an Antigravity session is no longer cut off when a terminal that had the session open lets it go. (#736, part of #719)
