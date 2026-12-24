---
kind: fix
---

New Session takes any model an endpoint serves. Its new field finds a model in a long list, or takes a name that the endpoint's list leaves out, such as a free model. Notchling asks the endpoint first and then keeps the model. `notchling agent endpoint test <name> --model <model>` does the same, so an agent can start a session on it too. A list is no longer cut at 50 models.
