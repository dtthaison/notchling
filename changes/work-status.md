---
kind: feature
---
Work Status moves an issue to In progress when an agent branch for it appears and to In review when a pull request that closes it opens, with no comment: turn it on or off with `notchling bot work-status`. Only pull requests from collaborators move issues, drafts are skipped, and what already exists when it is turned on moves nothing.
