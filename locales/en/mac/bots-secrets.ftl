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

## Secrets tab of a personal bot's page

# Heading over the Vault secrets the bot may use through a connector.
bots-secrets-uses-title = Secrets It Can Use
# Heading over the secrets the bot asked for and owns.
bots-secrets-owned-title = Its Own Secrets
# Heading over share requests that wait for the user on an Inbox card.
bots-secrets-pending-title = Waiting in the Inbox
# Shown when the bot may use no secret.
bots-secrets-empty = This bot can't use any secret. Share one from the Vault.
# One rule: the connector the secret goes through. $connector is notion or gmail.
bots-secrets-through = Through { $connector }
# One rule: the day it ends. $date is the day.
bots-secrets-until = Until { $date }
# One rule that has no end date.
bots-secrets-forever = No end date
# One rule: how often it was used in the last 7 days.
bots-secrets-week = { $count ->
    [one] { $count } use this week
   *[other] { $count } uses this week
}
# One rule: when it was used last. $age is how long ago, such as 3h.
bots-secrets-last = Last used { $age } ago
# One rule: it works only in turns the user started in their own chat.
bots-secrets-owner-only = Only in your own chats
# One rule: a run that used it read text from outside.
bots-secrets-tainted = A run read outside text
# Button that ends one rule at once and stops its connector.
bots-secrets-revoke = Revoke
# A share request on an Inbox card. $entry is the secret, $connector the connector, $days how long.
bots-secrets-pending-line = { $entry } through { $connector } for { $days } days

## Who Uses This, in the Vault

# Heading over the bots that may use a Vault entry.
bots-secrets-who-title = Who Uses This
# Shown when no bot may use the entry.
bots-secrets-who-none = No bot uses this secret.
# One bot that may use the entry. $bot is the bot, $connector the connector.
bots-secrets-who-line = { $bot } through { $connector }
# The entry belongs to a bot, which asked for it. $bot is the bot.
bots-secrets-who-owner = { $bot } owns this secret
