---
kind: feature
---
Delegation picks an account by room, reset time and live jobs, and caps jobs per account: at most 2 Gemini jobs on an Antigravity account, at most 1 job on an account past 70% used, none past 85%. Each delegated job keeps why it was picked (`--reason`, `reason` in `notchling delegate --json`), and `delegate claude --account auto` ranks accounts the same way as `delegate-models --for`.
