### The Inbox card that asks you to approve a project's check set on this Mac.
### The maintainer reviews every change to this file, in every language.

# What the request does: approve one check set so agents may run it. $set is the set's name, like fast; $project is the project folder; $steps lists every step as "id: command", separated by semicolons; $hash is the full SHA-256 the approval is bound to.
consent-checks-approve = Approve the { $set } check set of { $project } on this Mac. Steps: { $steps }. Approval holds only for SHA-256 { $hash }; any change to the files below needs a new one.
# What the set may reach, shown after consent-checks-approve. $network is consent-checks-network-on or consent-checks-network-off; $writes lists the folders the steps may write, or consent-checks-none; $env lists the environment variables passed to the steps, or consent-checks-none; $files lists every file hashed, a script followed by its SHA-256.
consent-checks-scope = Network: { $network }. May write: { $writes }. Environment passed: { $env }. Files hashed: { $files }.
# Shown after "Network:" when the set may use the network.
consent-checks-network-on = allowed
# Shown after "Network:" when the set runs with no network.
consent-checks-network-off = blocked
# Shown after "Network:" when the set may reach only servers on this Mac (localhost). A local proxy or tunnel can still forward further.
consent-checks-network-loopback = this Mac only (localhost)
# Shown after "May write:" or "Environment passed:" when the list is empty.
consent-checks-none = none
# Shown instead of the request when it is too long to show in full, so nothing that runs is hidden.
consent-checks-unshown = This request is too long to show in full here. Deny it, and approve the set in Settings > Checks, where every step is listed.
# One line of the Set up checks card: turn on Gate on Stop. $project is the project folder; $set is the set the gate runs, like fast; $retries is how many times Claude Code is sent back before the gate gives up.
consent-checks-setup-gate = Turn on Gate on Stop for { $project }: the { $set } set runs each time Claude Code stops, with { $retries } retries.
# One line of the Set up checks card, shown when Claude Code's Stop hook is missing from its settings.
consent-checks-setup-hook = Install Claude Code's Stop hook, keeping your other hooks and a backup of settings.json.
# The card that asks you to turn Gate on Stop off. $project is the project folder.
consent-checks-gate-off = Turn Gate on Stop off for { $project }. Claude Code then stops without the checks passing.
