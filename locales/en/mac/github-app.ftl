### The Organization's GitHub App: Accounts › Organization › GitHub, the Create Bot sheet, the receiver's pages and the Inbox cards for missing permissions.

## The Inbox card for a missing permission

# Title of the card. $feature is the bot feature's name (Verifier, Reviewer…), $permission is GitHub's permission name, $access is read or write, $owner is the GitHub account the App is installed on.
github-app-missing-title = { $feature } needs { $permission }: { $access } on { $owner }
# The line under the title.
github-app-missing-detail = Its posts wait until the App's owner grants it on GitHub and { $owner } accepts.
# Button on the card: opens the App's permissions page on GitHub.
github-app-grant = Grant on GitHub

## Feature names, as the card and the page show them

# The Verifier bot feature.
github-app-feature-verifier = Verifier
# The Work Status feature: moves an issue's Status as work goes on.
github-app-feature-work-status = Work Status
# The Reviewer bot feature.
github-app-feature-reviewer = Reviewer
# The Ready to Merge cards.
github-app-feature-merge-cards = Merge Cards
# The Builder's publishing of branches and pull requests.
github-app-feature-builder = Builder
# What every feature needs: reading the repository's metadata.
github-app-feature-core = Notchling

## The pages the loopback receiver shows in the browser

# Title of the page that sends the App's settings to GitHub.
github-app-receiver-title = Create Bot
# Button on that page, shown only when the browser doesn't send the form by itself.
github-app-receiver-continue = Continue to GitHub
# The page GitHub returns to after the App was made.
github-app-receiver-done = Done. You can close this tab.

## Accounts › Organization › GitHub

# Heading of the section.
github-app-heading = GitHub
# Button: makes a new GitHub App for this organization.
github-app-create = Create Bot
# Button: links an App the user already has.
github-app-use-existing = Use Existing Bot
# Button: opens GitHub's page to install the App on accounts and repositories.
github-app-install = Install on GitHub
# Button: lists the installations again.
github-app-check = Check Again
# Button: removes the App from this organization (the App on GitHub stays).
github-app-forget = Forget Bot
# Shown when the organization has no App.
github-app-none = No bot yet
# Shown once the App is made. $login is the App's name, like name[bot].
github-app-created = Bot created: { $login }
# Shown while Notchling waits for the browser to come back from GitHub.
github-app-waiting = Waiting for GitHub…
# Field label: the App's number on GitHub.
github-app-app-id = App ID
# Field label: the Secret Vault entry that holds the App's private key.
github-app-key-entry = Key in the Vault
# Button on the Create Bot sheet: opens GitHub in the browser.
github-app-continue-browser = Continue in Browser
# Button on the Create Bot sheet when the browser can't reach this Mac: paste the address GitHub ended on.
github-app-paste-address = Paste the Address
# A row for an installation that lacks permissions. $count is how many.
github-app-missing-count = { $count ->
    [one] 1 permission missing
   *[other] { $count } permissions missing
}
# A row for an installation that has everything the turned-on features need.
github-app-all-granted = All permissions granted
# A row for a suspended installation.
github-app-suspended = Suspended on GitHub
