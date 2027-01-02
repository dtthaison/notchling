---
kind: feature
---
You can take back what setting up checks did in a project: `notchling checks setup undo` asks on one card that lists what goes back and what stays. The check file, its approvals, Gate on Stop, the Stop hook and the upgrade jobs go back; what you changed since, a file git tracks, a branch with work on it and pull requests stay and are named. `--dry-run` shows the list and asks nobody. The Undo Setup button in Settings > Checks shows the same list first.
