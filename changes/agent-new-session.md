---
kind: feature
---
An agent can start a Notchling Agent session with `notchling session new <folder> --tool agent --endpoint <name> --model <model>` (or `session.start` with `tool: "agent"`): the card shows the endpoint, model and mode, never Full, and the session opens in your Terminal. For now it is view-only in Chat: replies can't reach it from there. The card is withdrawn if the endpoint is removed, changes its address or drops the model before you allow it. `notchling agent --endpoint <name>` also takes a Vault entry that has a URL, with the key from the Vault and no `notchling secret` wrapper.
