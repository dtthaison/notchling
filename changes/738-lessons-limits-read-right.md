---
kind: fix
---
Lessons and Project Checks read a project's line limits and test time limits more truly. A linter's limit set in a folder now counts for that folder only, vendored and ignored folders no longer count, and every linter your CI runs is looked at, not just the first. A limit Notchling can't read for sure, such as one written as a block list or taken from a GitLab template, shows as Can't tell instead of On or Offered. Test runs behind `timeout -s` or under a YAML anchor are now seen.
