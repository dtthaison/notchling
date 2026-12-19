---
kind: fix
---
A writing delegate in a Rust project now builds in its own target folder, so builders working at once no longer overwrite each other's builds and fail with errors in code they didn't touch.
