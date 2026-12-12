---
kind: feature
---
The Verifier now watches each project's GitHub repository through its Organization's bot, gives each new issue a verdict, and shows on the Bots page who reported it and how confident it is. An issue from someone outside the project is read by no model: it is marked Needs a Maintainer until you choose Try It on its Inbox card. Trying to reproduce a bug with one failing test is built but stays off: it runs only on this Mac, and nothing is tried until a tool can write the test with its tools and network turned off by its provider, which none can yet. It stays within 20 verdicts a day per project and 3 re-checks per issue, keeps what it could not check today for tomorrow, and an agent can ask you on an Inbox card to change its settings. Nothing is posted to GitHub yet.
