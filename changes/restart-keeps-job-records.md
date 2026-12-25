---
kind: fix
---
A delegated Claude Code job that ends while Notchling restarts now waits a few seconds to report its end before leaving it for later. A job that died without any report is now noted in the delegation log as ended with an unknown result, instead of disappearing. (#599)
