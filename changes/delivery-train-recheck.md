---
kind: feature
---
Just before the merge train moves main it reads every pull request in the batch again: if a head moved after the test, an approval is gone, changes were requested or the pull request no longer merges, that pull request is sent back with the reason and main does not move. While the train is on and the phase is 1 or more, the daemon also posts the `delivery-gate` check on each open pull request head from the tier classifier (never approving or merging), and `notchling delivery gate status` shows each pull request's tier and whether the gate is posted.
