---
kind: feature
---
Notchling can now set up checks for a project that has no `.notchling/checks.json` yet, drafting one from the project's existing commands or taking `--file`. One yes writes the file safely, approves and runs the checks, turns on the gate with failure replies for tools without a Stop hook, and leaves the gate off until the first passing run when checks fail.
