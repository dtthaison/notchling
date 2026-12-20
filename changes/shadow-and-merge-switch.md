---
kind: feature
---
The daemon now records, for every open pull request it sees, whether the evidence check would have merged it or what evidence was missing, and later what you did with it. `notchling delivery shadow` shows the counts and every disagreement. A merge switch, off at every start, can only be turned on by you on a card that shows that comparison, and only once the delivery-gate check is pinned and the shadow week is compared; `notchling delivery merge status` names what is missing, `merge ask` opens the card, and any agent may turn it off with `merge off`. Nothing merges with it yet: the train still waits for your approval.
