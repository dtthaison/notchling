---
kind: fix
---
The checks Notchling runs after a delegated Rust job now build in that job's own folder, not in the Cargo folder your projects share, so they no longer fill the disk and they reuse what the job built.
