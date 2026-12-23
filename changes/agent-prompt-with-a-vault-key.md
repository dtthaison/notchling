---
kind: fix
---
`notchling agent -p` and `notchling agent probe` work again with an endpoint whose key is in the Vault: Notchling starts the run itself and hands it the key, so the command you typed never sees it. A session in the terminal still can't use such an endpoint, and now says so and names what works.
