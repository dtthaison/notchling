---
kind: fix
---
Bots such as the Reviewer can keep running on Antigravity when its usage limits are old and no recent limit was hit or measured at 60%/70% for a window that hasn't reset yet. Tools whose limits normally refresh on their own still wait with a notice when their numbers are old.
