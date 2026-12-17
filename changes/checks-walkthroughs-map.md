---
kind: feature
---
Checks has a walkthrough map: `.notchling/features.json` lists a project's features, where each is reached, the journeys to walk and the test targets they run against. `notchling checks features` reads it, `checks features draft` proposes one from the project's feature map, README and web routes, and `checks features propose` asks you on a card before writing it. The card names the test targets and how many steps the journeys spell out. Targets must be test hosts (localhost, `.test`, `.localhost`, or a staging, dev, test, qa, sandbox or preview host). The scorecard gains a Walkthroughs item, met when the file is valid and lists at least one feature. Doors (how a walker gets into each surface) and scripts (recorded walks) come in a later version of the file.
