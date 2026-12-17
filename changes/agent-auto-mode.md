---
kind: feature
---
Notchling Agent has an Auto mode: a reviewer model decides the calls that would otherwise ask you. It keeps Full's boundaries. Your Ask rules, risky calls (pushes, deletes, publishing, ssh, secrets, startup and settings files), calls that quote text the session read, and any reviewer failure still ask you, and each reviewer decision is written to the session log. Pick it with `--mode auto`, `/mode auto`, the New Session sheet or Default Mode in Settings. The reviewer is the session's own model unless `--reviewer-endpoint` and `--reviewer-model` choose another. For now a headless run (`-p`) refuses a call that needs you; cards for those come next.
