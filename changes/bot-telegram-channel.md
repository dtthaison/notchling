---
kind: feature
---
A personal bot can talk on Telegram. `notchling bot channel add telegram <bot> --token-entry <entry>` asks on a card to connect it with the bot token in a Vault entry ("Replies and cards are sent to Telegram"), and `notchling bot channel pair <bot>` puts a one-time `/pair` code in the Inbox. The first private message with that code becomes the only person the bot answers; anyone else starts nothing and is logged. The Mac long-polls Telegram's Bot API: no port is opened and there is no webhook. Replies go back as messages, and an action card goes out only as a title and a Review in Notchling button. `notchling bot channel list|remove` and the `bots.channels` and `bots.channel.*` ops do the same for agents.
