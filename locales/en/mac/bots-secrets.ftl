### Inbox notices about the Vault secrets that personal bots use.

## Secret notices

# Title of an Inbox notice: a connector sent back the value of a Vault secret. The bot saw only a mask. $bot is the bot's name.
bots-secrets-leak-title = A secret came back to { $bot }
# The line under that title. $entry is the Vault entry's name, $connector the connector (Notion or Gmail).
bots-secrets-leak-detail = The answer from { $connector } held the value of { $entry }. { $bot } saw only a mask. Rotate the secret in the Vault to be safe.
# Title of an Inbox notice: a bot may use a Vault secret only a few more days. $bot is the bot's name, $entry the Vault entry's name.
bots-secrets-ending-title = { $days ->
    [one] { $bot } can use { $entry } for 1 more day
   *[other] { $bot } can use { $entry } for { $days } more days
}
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
bots-secrets-pending-line = { $days ->
    [one] { $entry } through { $connector } for 1 day
   *[other] { $entry } through { $connector } for { $days } days
}
# Title of a share card. $entry is the secret, $connector the connector, $days how long, $machines the machines it may run on.
bots-secrets-share-card = { $days ->
    [one] { $entry } through { $connector } for 1 day on { $machines }
   *[other] { $entry } through { $connector } for { $days } days on { $machines }
}
# Ends a share card title when the secret works only in chats the user started.
bots-secrets-share-owner-only = only in your own chats
# Ends a share card title when routines and reminders may use the secret too.
bots-secrets-share-routines = routines may use it too

## Who Uses This, in the Vault

# Heading over the bots that may use a Vault entry.
bots-secrets-who-title = Who Uses This
# Shown when no bot may use the entry.
bots-secrets-who-none = No bot uses this secret.
# One bot that may use the entry. $bot is the bot, $connector the connector.
bots-secrets-who-line = { $bot } through { $connector }
# The entry belongs to a bot, which asked for it. $bot is the bot.
bots-secrets-who-owner = { $bot } owns this secret

## A secret a bot asked for and owns

# Inbox notice: the user saved the secret a bot asked for, so the bot can use it now. $bot is the bot, $entry the secret's name.
bots-secrets-own-title = { $bot } can now use { $entry }
# The line under that title.
bots-secrets-own-detail = The bot asked for this secret and keeps it until you revoke it on its Skills tab, under Secrets.
# Inbox notice: the secret saved for a bot is too short to be masked, so the request was dropped. $entry is the secret, $bot the bot.
bots-secrets-own-short-title = { $entry } is too short for { $bot }
# The line under that title.
bots-secrets-own-short-detail = A secret a bot uses needs at least 8 characters. Ask the bot to request it again.

## Telegram

# The privacy line on the card that connects a bot to Telegram.
bots-secrets-channel-privacy = Replies and cards are sent to Telegram.
# What the card that connects a bot to Telegram does. $entry is the Vault entry that holds the Telegram bot token.
bots-secrets-channel-use = Connect it to Telegram with the bot token in the Vault entry { $entry }, on this Mac, for 14 days.
# What the card that pairs a bot's Telegram channel does.
bots-secrets-channel-pair-card = Pair its Telegram channel with your Telegram account. After you allow, the code to send is in the Inbox.
# Inbox title with the one-time pairing code. $bot is the bot's name.
bots-secrets-channel-pair-title = Pair { $bot } with Telegram
# Inbox line with the one-time pairing code. $code is the code. Keep /pair untranslated.
bots-secrets-channel-challenge = In a private chat with your Telegram bot, send /pair { $code } within 10 minutes. Keep this code private.
# Shown when a bot has no Telegram channel yet.
bots-secrets-channel-missing = Connect Telegram to this bot first.
# Shown when a bot or Vault entry already has a Telegram channel.
bots-secrets-channel-conflict = This bot or Vault entry already has a Telegram channel. Remove it first.
# Shown when the Telegram channel is already paired.
bots-secrets-channel-paired = Telegram is already paired. Remove the channel to pair another account.
# Sent in Telegram once pairing worked.
bots-secrets-channel-connected = Paired. You can now write to your bot here.
# Sent in Telegram when a turn failed.
bots-secrets-channel-turn-failed = Your bot could not reply. See the conversation in Notchling.
# Sent in Telegram for a file the bot cannot read yet.
bots-secrets-channel-file-later = Files sent here are not read yet. Send text instead.
# The button on an action card sent to Telegram.
bots-secrets-channel-review = Review in Notchling
# The title of an action card sent to Telegram. It never shows what the action would send. $bot is the bot's name, $tool the tool it asks to use.
bots-secrets-channel-action = { $bot } asks to use { $tool }
# Shown in Telegram when the owner taps that button.
bots-secrets-channel-instruction = Open Notchling on your Mac to see the full action and decide.
# Sent in Telegram for a forwarded message, which the bot never acts on.
bots-secrets-channel-forwarded = I don't act on forwarded messages. Tell me in your own words what you want done.
# Sent in Telegram for a message that waited more than 10 minutes, which the bot does not act on.
bots-secrets-channel-stale = This came in while your Mac was away, so I didn't act on it. Send it again if you still want it.
# Inbox title once someone paired a bot's Telegram channel. $bot is the bot's name.
bots-secrets-channel-paired-title = { $bot } is paired with Telegram
# Inbox line naming the Telegram account that paired. $account is that account, $bot the bot's name. Keep the command untranslated.
bots-secrets-channel-paired-detail = The Telegram account { $account } can now write to it. If that isn't you, remove the channel: notchling bot channel remove { $bot }
# A Telegram account with a username. $handle is the username, $id the account number.
bots-secrets-channel-account-named = @{ $handle } (id { $id })
# A Telegram account without a username. $id is the account number.
bots-secrets-channel-account = id { $id }
# Inbox line under the title that says a bot's Telegram channel ends soon. $bot is the bot's name, $entry the Vault entry. Keep the command untranslated.
bots-secrets-channel-ending-detail = Renew it with notchling bot channel add telegram { $bot } --token-entry { $entry }. It stays paired.
