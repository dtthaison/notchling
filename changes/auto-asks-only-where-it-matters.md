---
kind: fix
---
Auto mode in Notchling Agent asks you less: a `.env.example` file, a `timeout` before a command, a link on a web page and installing your project's own dependencies are no longer reasons to ask by themselves. A command that would ask only because it runs a file written in the session, a file Git doesn't have unchanged, or code typed on the command line is first run in the sandbox; it asks if it's run again. (Fixes #679)
