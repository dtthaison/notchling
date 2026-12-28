---
kind: feature
---
`commands.list` on the Mac's phone bridge now answers for every tool from the same source as `session.commands`, adding optional `route`, `routeWithValue`, `source`, and `available` fields on each command row plus optional `reason` and `complete` fields on the answer. On the phone, typing `/` shows the Mac's list for every tool, marks terminal, Mac-app, and unavailable commands with a word and icon (dimming unavailable rows), keeps held commands in the box with the reason instead of sending them, holds unknown `/word` commands only when the Mac sent a full list, and keeps the previous behavior with older Macs or empty lists.
