---
kind: fix
---
A reply to an ended Claude Code session whose folder Claude Code never trusted no longer retries forever with "Workspace not trusted". The message waits and says "Trust <folder> so Claude Code can wake the session", with a Trust Folder button; once the folder is trusted the wake runs again by itself. `notchling outbox --json` shows `why: untrusted` with the `folder`, and the `folder.trust` op accepts that folder.
