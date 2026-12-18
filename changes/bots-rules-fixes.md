---
kind: fix
---
Project rules 2 and 3 now do what they say. Turning on An Independent Grader or A Second Person in a project without that bot adds the bot, and the card says so; a refusal shows under the rule's button. A rule whose bot's grant expired reads "on but not running" with a Renew button, and `notchling bot renew` asks on a card. The Reviewer tries the next usable tool of the review role when the first one fails to start or is out of quota, and the run records why. Rule 3 gives the Verifier a trigger on each open pull request head, and `notchling delivery status` says when a required check comes from a bot that has no trigger.
