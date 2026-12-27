---
kind: fix
---
A message that was in a session's queue when the Mac restarted, or when the session ended some other way, no longer stays there for good: Chat says it was not sent (or, when that isn't certain, that it may already be in the session) and offers Retry, and the messages behind it go on within 2 minutes, or at once with Retry or Remove. (Fixes #729)
