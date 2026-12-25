---
kind: fix
---

In Auto mode, a command that needs only the network, such as fetching a web page or listing the apps of a connected phone, no longer asks you each time when Network is off. It runs in the sandbox with the network on for that one call, and the reviewer model decides. Uploads, files that may hold secrets and commands that really leave the sandbox still ask you. The permission card says when a call has the network. (Fixes #692)
