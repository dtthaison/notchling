---
kind: feature
---
Picking a model for a job (`notchling delegate-models --for <role>`) now looks at every account a delegated job can use, not only the active login. It skips accounts that are signed out, turned off for delegated work or past 85% of a limit, takes the one with the most room, and says which account it chose and why.
