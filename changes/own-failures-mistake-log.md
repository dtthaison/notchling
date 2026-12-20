---
kind: feature
---
A delegated job that has had no new output for 10 minutes (it was 20) is now stopped as stalled. When it stalled and no other account has room, it runs again once on another tool that the role allows in `delegate-models`, and the result says so. Notchling's own failures now go to the mistake log under their own source, `notchling`: the daemon running out of file descriptors, a builder that stopped answering and could not be ended cleanly, and a job ended by the time limit. `notchling checks mistakes --source notchling --json` lists them. A job can still set its own window with `--stall <minutes>` (0 turns it off).
