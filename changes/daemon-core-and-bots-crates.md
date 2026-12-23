---
kind: internal
---
The daemon's lower layer is now the crate `notchling-notchlingd-core`, and its bots, checks, delivery and GitHub ops are `notchling-notchlingd-bots`. `notchling-notchlingd` keeps the wiring and the `notchling` binary, so nothing changes for users. (Part of #527)
