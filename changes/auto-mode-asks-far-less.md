---
kind: fix
---

Auto mode in Notchling Agent asks you far less often. In the sandbox with the network off, a command that only looks at your project runs at once, and so does an edit of an ordinary file inside the project folder. Everything else goes to the reviewer first, which can now read the scripts a command runs. You still decide when a command would delete your files, throw away Git work, read a secret file, change the settings of an agent or of your Mac, or act outside the sandbox. A card about an MCP tool that may change something now offers "Allow for Session" and "Always Allow", and an allow rule for a server counts in Auto mode too. Reading a secret file through Git or `grep -e` asks you now. (Fixes #648)
