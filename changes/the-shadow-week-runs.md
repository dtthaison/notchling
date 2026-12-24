---
kind: fix
---
The shadow record now runs on its own, without the merge train or the merge switch: every ten minutes Notchling reads each project's open pull requests through its GitHub App, with read permissions only, and records what it would have merged. It never puts a card in front of you, and `notchling delivery shadow` shows both Autonomy levels, what is pending and why the last pass stopped short. (Part of #528)
