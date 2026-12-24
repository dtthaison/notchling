---
kind: fix
---
A deny rule for a file now holds for shell commands in Notchling Agent too: a command that reads or changes that file is refused.
When a rule like this exists, a command that reads or changes a whole folder holding the file asks first, and so does one whose files can't be told (in Auto, the reviewer decides that one).
Fixes #667.
