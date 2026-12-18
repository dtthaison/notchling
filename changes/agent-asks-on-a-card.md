---
kind: feature
---
A headless Notchling Agent run (`notchling agent -p`) no longer stops at a call that needs you: it asks on a Notchling Ask card with the tool, a short form of the call with secrets hidden, the folder and the reason, and waits for Allow or Deny. Allow runs that one call; Deny, no answer within `--ask-timeout` (600 seconds unless set, at most an hour) or no Notchling to ask refuses it. Nothing becomes a rule. Each answer is written to the session log as decided on the card, and `--output-format stream-json` shows the card's id while it waits. `--fail-on-deny` keeps refusing at once, with no card.
