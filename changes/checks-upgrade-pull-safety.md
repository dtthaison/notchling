---
kind: fix
---
Upgrade pull requests now check files for Vault secrets, preserve existing branches and explain why opening a pull failed. Changed check sets prompt for approval when the pull opens and when it lands. After closing a pull, use `notchling checks upgrade not-now <job>` to clear its link and start a new run.
