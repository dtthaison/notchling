---
kind: feature
---
The Verifier now watches each project's GitHub repository through its Organization's bot, tries to reproduce new bugs with one failing test on this Mac or on a machine marked for checks, and shows on the Bots page who reported each issue, how confident it is and where it was tried. A bug from someone outside the project is tried only after you choose Try It on its Inbox card. It stays within 10 reproductions and 20 verdicts a day per project and 3 re-checks per issue, keeps what it could not check today for tomorrow, and an agent can ask you on an Inbox card to change its settings. Nothing is posted to GitHub yet.
