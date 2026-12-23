---
kind: fix
---
Notchling Agent no longer takes an answer as finished when the model's server closes the connection in the middle of it. It asks the model to go on from there, and says so when a server never marks the end of its answers.
