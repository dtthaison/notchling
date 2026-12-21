---
kind: feature
---
The merge conditions now check the real thing for each pull request. The daily lines cap counts the changed lines of every landing, a first-round green review counts as an other-model review, the verified issue and Beta first are checked per pull request, the repro check counts only from the Verifier's App (`verifierAppId` in `delivery.json`), and a revert job is armed only for landings that no person approved.
