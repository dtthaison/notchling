---
kind: fix
---
Lessons and Project Checks read a project's line limits and test time limits more truly. CI files are read as real YAML, and a linter's line limit counts as On only when your CI runs that linter on every file of its language, a failure there fails CI, and one plain settings file or the linter's own default sets the limit. Where Notchling can't be sure, it shows Can't tell instead of On or Offered.
