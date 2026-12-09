---
kind: feature
---
An agent can add a machine to the cluster by its address with `notchling cluster add user@host`: one card adds the machine to Machines, turns Cluster Node on for it and lists every step it may need, and one Allow runs them all. A machine already in Machines with Cluster Node off gets it turned on in the same plan. `notchling cluster add status` shows each step as done, waiting or failed with the reason, and a health line for the member after the join.
