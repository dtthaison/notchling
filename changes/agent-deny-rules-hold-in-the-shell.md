---
kind: fix
---
A deny rule for a file now holds for shell commands in Notchling Agent too: a command that names that file is refused, and Grep and Glob follow Read rules.
On macOS the sandbox hides what's in the file from everything else a command does, so builds, tests and searches run without a question. Its name can still be listed.
When the sandbox can't hold every rule, the agent says why at the start and commands ask first. Grep and Glob say which rule left paths out.
Without the sandbox, a command that reads or changes a whole folder holding the file asks first, and so does one whose files can't be told (in Auto, the reviewer decides that one).
A script that itself runs Git can read what Git has stored, so a secret that was ever committed isn't hidden by a deny rule.
Fixes #667.
