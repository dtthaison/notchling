---
kind: fix
---
The work status watch counts failed reads again from zero after any pass whose reads worked, so earlier failures no longer add up to a false "cannot read" notice.
