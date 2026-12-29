---
kind: fix
---
Fixed Codex private lane cleanup so ending a turn checks whether the folder is still in use before reading the login and never deletes a login that changed while being saved, keeping the lane open so a later turn can reuse it and sweeping idle lanes before switching accounts. Shared history is now linked only when every saved Codex account belongs to the same Organization, only links pointing into the shared home are removed, and damaged lane records are moved aside instead of blocking future updates.
