---
kind: fix
---
A deny rule for a file now holds for shell commands in Notchling Agent too: a command that names that file is refused, and Grep and Glob follow Read rules.
On macOS the sandbox hides the file from everything else a command does, so builds, tests and searches run without a question.
Without the sandbox, a command that reads or changes a whole folder holding the file asks first, and so does one whose files can't be told (in Auto, the reviewer decides that one).
Fixes #667.
