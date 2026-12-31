---
kind: feature
---

The upgrade jobs you tick on one setup card now end on one branch and one pull request. Each job starts from the last ready one before it, so the last branch holds them all, and a job that fails adds nothing. Open Pull Request on any of them opens the one pull request for the setup, once all its jobs have ended. The Inbox notice and `notchling checks upgrades` name the branch.
