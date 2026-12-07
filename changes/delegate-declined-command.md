---
kind: fix
---
A delegated Antigravity run that asks for a shell command is told to use its file tools and carries on, and a `--write` run that ends with no file changed after a declined command now fails with `declined_no_edits` instead of reporting done.
