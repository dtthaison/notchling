---
kind: internal
---
Try-build has a case for lost connections, `send-lost-connections`: it brings the background service's listening socket into the draining state from outside, by looking at the service's starting children, then checks that new connections are answered and that a message arrives once. On Linux it is skipped.
