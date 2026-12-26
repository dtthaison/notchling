---
kind: fix
---
An answer now names the question it is for: allowing a Notchling Agent permission needs the prompt's id and answering its question in the app needs the question's id (`notchling session answer` takes it as an optional `--ask-id`), an answer to an earlier question gets "Already answered", "always" picks the lasting rule when one is offered, a card goes when the session stops asking, and a time-out in Chat or Notchling closing its side leaves the terminal's question open. (Fixes #705)
