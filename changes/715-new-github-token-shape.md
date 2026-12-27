---
kind: fix
---
Bots and the delivery shadow pass work again with the longer tokens GitHub now gives a GitHub App. Those tokens are also hidden to their end in bot reports, Ask cards, Inbox reasons and search results. A bot run that failed on GitHub now says why, in `notchling bot runs` and in the project's list of runs. When the GitHub App lacks a permission, `notchling delivery status` and `notchling delivery shadow` name the ones it needs.
