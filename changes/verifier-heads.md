---
kind: fix
---
The Verifier now runs on every open pull request. Each hour it checks each new pull request head once: it verifies the issues the pull request closes, posts its usual note on each issue, and when an issue carries the bug label from `.notchling/delivery.json` it posts the required repro check on the head, passing only when the bug was reproduced and linking to the verdict. Installing the Verifier gives it a live grant and this hourly trigger, turning rule 3 on adds or turns on the trigger and turning it off turns the trigger off, and `notchling delivery status` stops warning about the repro check once the trigger is on.
