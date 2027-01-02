---
kind: fix
---
Lessons and Project Checks read a project's line limits and test time limits more truly. CI files are read as real YAML, every linter your CI runs is looked at, and a limit set in a folder counts for that folder only. Where Notchling can't be sure, it shows Can't tell instead of On or Offered.
