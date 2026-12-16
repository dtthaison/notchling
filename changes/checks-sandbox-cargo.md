---
kind: fix
---
Checks run cargo and local test servers inside their sandbox: a set can write to cargo's build folder and, with `"network": "loopback"`, reach this Mac only. A step that can't start says "couldn't run" instead of failing, and a failed step shows its exit code and the line that names the failure.
