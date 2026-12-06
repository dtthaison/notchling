---
kind: fix
---
The merge train's GitHub side now checks that a gate verdict was posted by its own passing run for this pull request and is newer than the delivery rules, and handles busy or moved GitHub answers without stalling.
