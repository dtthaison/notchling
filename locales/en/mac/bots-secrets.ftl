### Inbox notices about the Vault secrets that personal bots use.

## Secret notices

# Title of an Inbox notice: a connector sent back the value of a Vault secret. The bot saw only a mask. $bot is the bot's name.
bots-secrets-leak-title = A secret came back to { $bot }
# The line under that title. $entry is the Vault entry's name, $connector the connector (Notion or Gmail).
bots-secrets-leak-detail = The answer from { $connector } held the value of { $entry }. { $bot } saw only a mask. Rotate the secret in the Vault to be safe.
# Title of an Inbox notice: a bot may use a Vault secret only a few more days. $bot is the bot's name, $entry the Vault entry's name.
bots-secrets-ending-title = { $bot } can use { $entry } for { $days } more days
# The line under that title: what to do.
bots-secrets-ending-detail = Share it again on the bot's Secrets page to keep it working, or let it end.
