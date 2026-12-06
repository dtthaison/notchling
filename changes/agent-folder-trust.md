---
kind: feature
---
Notchling Agent keeps its own list of trusted folders. In a folder that isn't trusted it loads no project instructions, skills, MCP servers or saved rules, and says so. The terminal session asks once, and `notchling agent trust <folder>` trusts a folder; folders that already had sessions stay trusted. `-p` runs accept `--trust` for one run. An agent can't trust a folder (`notchling agent trust` needs a terminal), and the start card of an agent session says when the folder isn't trusted yet.
