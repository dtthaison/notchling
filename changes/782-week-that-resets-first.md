---
kind: fix
---

When Notchling picks an account for a delegated job, it now takes the one whose week resets first, so room that is about to expire gets used. An account close to its 5-hour limit is passed over until that resets, and the job's reason says when the week resets if that decided it.
