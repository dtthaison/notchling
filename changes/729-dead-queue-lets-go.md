---
kind: fix
---
A message that was in a session's queue when the Mac restarted, or when the session ended some other way, no longer stays there for good: Chat says it was not sent (or, when that isn't certain, that it may already be in the session) and offers Retry, and the messages behind it go on within 2 minutes, or at once with Retry or Remove. A message to a session that ended with the Mac now wakes it: Chat shows "Waking the session…", and Retry when that fails. A session you stopped in Notchling is not woken by a message, also when the Mac died right after the stop: the message offers Resume and Send. A message sent while Resume is starting the session waits for it, and the session is started only once. (Fixes #729)
