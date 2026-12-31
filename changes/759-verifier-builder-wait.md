---
kind: fix
---
The Verifier and the Builder now wait for a tool with room, say why for each tool, and start again by themselves. One tool at its usage limit no longer stops the others or a check you ask for. A model turned off in Models & Costs is no longer started, a second tool gets its turn after a failure or a reply that can't be read, and a refused pull request check is now recorded. A build that stopped while publishing or waiting for checks is picked up again, waits while another build publishes, and keeps its pull request text up to date. A review that keeps failing is given up after three tries.
