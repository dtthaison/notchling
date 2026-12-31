---
kind: fix
---
The Verifier and the Builder now wait for a tool with room, say why for each tool, and start again by themselves. A model turned off in Models & Costs is no longer started, a second tool gets its turn after a failure, and a refused pull request check is now recorded. A build that stopped while publishing or waiting for checks is picked up again, and a review that keeps failing is given up after three tries.
