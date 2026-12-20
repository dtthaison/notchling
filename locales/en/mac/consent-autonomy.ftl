### The Inbox card that asks you to raise how much agents may do on their own in one project.
### The maintainer reviews every change to this file, in every language.

# The card's title in the Inbox. $who is the agent's name, $project is owner/repo, $level is the new level's name (Tiered or Full).
consent-autonomy-title = { $who } asks to raise Autonomy for { $project } to { $level }

# What the request does. $project is owner/repo; $from and $level are level names (Ask, Tiered or Full).
consent-autonomy-raise = Raise Autonomy for { $project } from { $from } to { $level }. It takes effect once .notchling/delivery.json on the default branch allows it too.

# The card's title when an agent asks to let a tier merge on evidence again after a revert. $who is the agent's name, $project is owner/repo, $tiers lists tiers like T0, T1.
consent-autonomy-reset-title = { $who } asks to let { $project } merge { $tiers } on evidence again

# What the reset request does. $project is owner/repo; $tiers lists tiers like T0, T1.
consent-autonomy-reset = A merge in { $tiers } was reverted in { $project }, so it needs a person. Allow lets { $tiers } merge on evidence again.
