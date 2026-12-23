---
kind: fix
---
Notchling Agent no longer takes an answer as finished when the model's server closes the connection in the middle of it: it asks the model to go on from there. When a server never says that an answer is finished, Notchling Agent tells you once that the answer may be incomplete. The result of a one-shot run holds the whole answer after a dropped connection, not only its last part.
