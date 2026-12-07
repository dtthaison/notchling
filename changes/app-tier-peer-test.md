---
kind: fix
---
A local API test that checks another process can't use the app's connection no longer fails now and then: it waits for the reply without touching the socket itself.
