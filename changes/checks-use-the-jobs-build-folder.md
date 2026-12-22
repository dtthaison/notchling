---
kind: fix
---
When your projects share one Cargo folder, the cargo checks after a delegated job now build in that job's own folder. They no longer fill the shared folder, and they reuse what the job built.
