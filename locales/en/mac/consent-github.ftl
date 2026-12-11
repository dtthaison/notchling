### The Inbox card where an agent asks to create, link or forget the Organization's GitHub bot.
### The maintainer reviews every change to this file, in every language.

# What the request does: Allow opens Accounts › GitHub, where you create the bot yourself. $org is the Organization's id.
consent-github-create = Create a GitHub bot for { $org }. Allow opens Accounts › GitHub; you create it there, on GitHub.
# What the request does: Allow opens Accounts › GitHub, where you pick the App and its key. $org is the Organization's id.
consent-github-link = Link an existing GitHub App to { $org }. Allow opens Accounts › GitHub; you pick the App and its key there.
# What the request does: Allow removes the bot from the Organization. The App on GitHub stays. $org is the Organization's id.
consent-github-forget = Forget the GitHub bot of { $org }. The App stays on GitHub.
# Shown after consent-github-forget when the key is removed from the Vault too.
consent-github-forget-key = Its key is removed from the Vault too.
# Shown after consent-github-create with the features the agent asked for. $features lists them.
consent-github-features = Features: { $features }.
