### The Inbox card that asks you to remove something a bot saved. The maintainer reviews every change to this file, in every language.

## What the request does

# What an output request does: removes one saved output. $id is the output's id, $kind is what it is (a report, a log) and $bot is the bot that made it.
consent-output-remove = Removes the output { $id }, a { $kind } from { $bot }
# What stays after a removal. Says the record stays and the text goes. $id is the output's id.
consent-output-remove-record = The record of { $id } stays in the list, marked removed
