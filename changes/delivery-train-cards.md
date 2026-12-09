---
kind: feature
---
The merge train now tells the Inbox when a batch landed, when a pull request was sent back (with the reason, including the new recheck reasons) and when it held itself after three failures in a row; the held notice has a Resume button. An agent that wants the train on, or resumed after a hold, asks with `notchling delivery train ask --reason <text>`: a card asks the user, and Allow does exactly what the user's own switch does. `notchling delivery train log` shows what the train landed, sent back, held and resumed (kept in the data folder, bounded), with how many pull requests landed in 7 and 30 days and the median wait from approval to land.
