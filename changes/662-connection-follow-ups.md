---
kind: fix
---
Notchling's background service handles lost connections a little better: it records a lost connection even after another error on the same one, it can tell the links to your phone and other machines apart on macOS, and a service that is just starting waits a moment before it decides that another one is already running.
