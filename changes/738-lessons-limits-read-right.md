---
kind: fix
---
Lessons and Project Checks read a project's line limits and test time limits more truly. CI files are read as real YAML, and a linter's line limit counts as On only when one plain settings file sets it for everything and your CI runs that linter. Where Notchling can't be sure, it shows Can't tell instead of On or Offered.
