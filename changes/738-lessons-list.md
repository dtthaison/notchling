---
kind: feature
---
`notchling checks lessons` lists the good practices that fit a project, each of them On (its files have it), Offered (a setup can add it) or Off. Turn one off with `notchling checks lesson off <id> --reason "…"`: no setup offers, ticks or starts it again in that project, and the list shows your reason. `notchling checks lesson on <id>` takes that back. Two new lessons: a limit on the lines of a file, with a list of the files over it that may only shrink, and a time limit for every test run. A job that can't wait behind a running one now says why.
