---
kind: fix
---
In Chat, a session whose folder was deleted shows "Folder missing" on its row, and its conversation says so with Remove Session and New Session buttons. The Terminal panel says it opened in your home folder instead of doing it silently, and `notchling sessions --json` marks such a session with `folderGone`.
