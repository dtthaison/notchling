---
kind: feature
---
Delivery reads its required checks from Checks. A project's `.notchling/checks.json` can name the CI checks each set stands for, under `ci` (`pr`, `train` and `repro`). While those sets are approved and unchanged, the merge train requires those checks on pull requests and batches, and uses that bug repro check. The flaky tests come from the mistake log's accepted test failures from CI. When a set isn't approved, has changed or can't be read, Delivery keeps using `.notchling/delivery.json`. `notchling delivery status` and `delivery.status` show where each value came from and why. The CI names are part of the set's approval, so changing them needs a new approval. Reviewer and auto-merge settings still come from the delivery file.
