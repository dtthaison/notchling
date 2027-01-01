---
kind: feature
---

`notchling delegate-models --for <role> --explain` lists every model and account that could take a job, and what a new way of choosing would say about each. The new choice itself is off: Notchling still picks as before, and the list only shows what it would do. `--written-by <tool>[:<model>]`, `--urgent` and `--waiting-since <time>` change only that list for now, and the last two change nothing yet on `notchling delegate`. Notchling's own list of delegated jobs now also keeps how much of the plan was used before and after each job. A job started with `notchling delegate agy --account` is now listed with its account and counts as running on it.
