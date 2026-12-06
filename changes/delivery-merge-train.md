---
kind: feature
---
A merge train tests batches of approved pull requests on top of main and moves main only to the exact commit it tested, finds and sends back the pull request that broke a batch, and keeps a flaky test from landing. It is off at every start; `notchling delivery train status|run|hold|resume` controls it, and the GitHub side comes later.
