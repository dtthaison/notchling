---
kind: feature
---
Every merge condition now has a real source. The other-model review is read from the delegate record of the branch and head, the Verifier's repro check from the PR's check run, the verified issue from the issue's label or author, the daily merge and line caps from the train log and `delivery.json`, Beta first from the appcast, and auto-revert from a revert record the train writes for each landing. A pull request from an outside author always takes the strict path, and the merge switch lists only the conditions whose source is missing.
