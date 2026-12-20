---
kind: feature
---
Notchling now clears the build folders it makes for editing jobs. `notchling disk clean` lists them with their sizes, newest last, and says which ones can go: the job's worktree is gone, or its branch is already merged. It deletes only those, and only after you allow it on a card; `--dry-run` shows the list and deletes nothing. The "Disk Almost Full" card in the Inbox now names the three biggest folders and has a Clean button. When free space falls under the new "Pause Jobs When Free Space Is Under" (10 GB by default, in Settings next to the other disk settings), Notchling pauses the running editing jobs and puts a card in the Inbox with Resume and Clean. They continue by themselves when space is back, or when you press Resume.
