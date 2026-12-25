---
kind: fix
---

In Auto mode, a command that needs only the network, such as fetching a web page or listing the apps of a connected phone, no longer asks you each time when Network is off. It runs in the sandbox with the network on for that one call, and the reviewer model decides. Uploads, files that may hold secrets and commands that really leave the sandbox still ask you. The permission card says when a call has the network. With Network on, a command in the sandbox that quotes what a tool returned goes to the reviewer model too, instead of always asking you. In Full mode with Network off, a command that wants the network asks you first. (Fixes #692)
