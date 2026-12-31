---
kind: fix
---

The Verifier's tests of a bug can start again on current macOS, where the sandbox ended every program before it ran. The sandbox still has no network and can't read your files. When the sandbox does refuse to start a test, the issue is now shown as not checked, with that reason, and not as a failed check. (Part of #759)
