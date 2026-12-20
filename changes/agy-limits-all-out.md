---
kind: fix
---
When every Antigravity login of a pool was out or busy, `notchling limits` could still show the pool as usable at 0%, and `notchling delegate agy` then failed after starting. A login that another run is using now counts as busy, not as room, so the pool reads full and the run is refused up front.
