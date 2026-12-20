---
kind: fix
---

The `delivery-gate` check is now posted as success only when the change has a merge verdict: the project's Autonomy level is above Ask, every condition is met (gate pinned, merge switch on, shadow week compared), the phase allows it, the tier is not T2 and the evidence pack is complete. Otherwise it is posted as pending with the missing conditions in its summary, never as a failure. The gate is read only from the App named by `deliveryAppId` in `.notchling/delivery.json`, matched by App id instead of the dropped `reviewerApp` name, and that also sets the "gate pinned" condition. `notchling delivery gate status --json` rows now carry `merges`. A success is checked again every ten minutes and goes back to pending as soon as a condition is no longer met. Today the daemon reads no evidence sources (CI result, reviewer verdict, repro and smoke checks), so in production the gate cannot be posted as success yet and every gate waits until those sources exist. (Part of #528)
