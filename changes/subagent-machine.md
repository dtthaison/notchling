---
kind: feature
---
A delegated job in Chat's Details Panel names the machine it runs on after the tool, for example `Running · Claude Code · m1 · <account> · opus high`. A job on this Mac shows its name only when the cluster has more than one machine. `notchling delegate --machine <node> --json` also prints the machine. The phone's subagent rows don't show it yet: the optional `agentconsole.v1` field is left for a later change.
