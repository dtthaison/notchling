### Secret Vault sheet: the search box, the quick filters in its Sidebar and the Details Panel of the secret picked in the list.
### A secret is a saved login or token. Its value never shows here unless the person asks for it.

## Search

# Placeholder in the search box at the top of the list of secrets.
vault-search-placeholder = Search secrets

# Count beside the search box while nothing is typed and the filter is All. $total is how many secrets are saved.
vault-count-total = { $total ->
    [one] 1 secret
   *[other] { NUMBER($total) } secrets
}

# Count beside the search box while a word is typed or a filter is picked. $shown is how many secrets match and $total how many are saved.
vault-count-of = { NUMBER($shown) } of { NUMBER($total) }

# Shown in the list when the search or filter matches no secret.
vault-no-match = No secrets match.

## Sidebar

# Quick filter in the Sidebar of the Secret Vault: every secret.
vault-filter-all = All

# Quick filter in the Sidebar of the Secret Vault: secrets that are logins (a username and a password).
vault-filter-logins = Logins

# Quick filter in the Sidebar of the Secret Vault: secrets that are tokens (one value).
vault-filter-tokens = Tokens

# Quick filter in the Sidebar of the Secret Vault: secrets that have expired or expire within a week.
vault-filter-renew-soon = Renew Soon

# Quick filter in the Sidebar of the Secret Vault: secrets that ask the person before an agent may use them.
vault-filter-asks = Asks Each Time

# Small heading in the Sidebar of the Secret Vault above the filters that pick one organization.
vault-filter-organizations = Organizations

## Details Panel

# Label above the text that says how to get a new value for the secret.
vault-detail-how-to = How to renew

# Line in the Details Panel with the day the secret was last saved. $date is that day, like 2026-11-01.
vault-detail-updated = Updated { $date }

# Shown in the Details Panel while no secret is picked in the list.
vault-detail-pick-one = Select a secret to see its details.

## Use approval card

# Label before the three choices of how long Always Allow lasts, on the card that asks whether an agent may use a secret.
vault-allow-for = Allow for

# Choice on the approval card: stop asking for this secret for the next 8 hours.
vault-allow-hours-eight = 8 Hours

# Choice on the approval card: stop asking for this secret for the next day.
vault-allow-day-one = 1 Day

# Choice on the approval card: stop asking for this secret for the next 7 days.
vault-allow-days-seven = 7 Days

# Button on the approval card that goes back from the Always Allow choices to Allow Once and Deny.
vault-allow-back = Back

# Extra line on the approval card, shown when the command reads input while it runs: a yes lets the agent keep talking to that program for as long as it runs.
vault-input-stays-open = The agent can keep sending input to this command while it runs, with no time limit.

# Tip on the Always Allow button of the approval card. { $names } is the list of secret names. Always Allow ends after the time the user picks next.
vault-always-tip = Stop asking for { $names } for a while: 8 hours, 1 day or 7 days

# What a running command prints on its error output when it is stopped because the yes for its secret ran out, on a machine that gets secrets from another one.
vault-grant-ran-out = notchling: the grant for this secret ran out, so the command was stopped.

# Why a command didn't start: the machine that holds the Vault runs an older Notchling, which doesn't know about commands that stay running.
vault-needs-newer = The machine with the Vault needs a newer Notchling for this. Update Notchling there, then run the command again.

# Why a command didn't start: too many commands with a Vault value are running. { $count } is how many run now.
vault-live-full = { $count } live Vault commands are already running. One of them must end before another can start.
