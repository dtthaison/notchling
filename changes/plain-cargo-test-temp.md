---
kind: fix
---

Plain `cargo test` on macOS and Linux no longer fills the temporary folder: each test program gets a temp folder of its own, which is removed when it ends, also after a failure or Ctrl-C.
