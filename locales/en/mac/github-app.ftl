### The Organization's GitHub App: Accounts › Organization › GitHub, the Create Bot sheet, the receiver's pages and the Inbox cards for missing permissions.

## The Inbox card for a missing permission

# Title of the card. $feature is the bot feature's name (Verifier, Reviewer…), $permission is GitHub's permission name, $access is read or write, $owner is the GitHub account the App is installed on.
github-app-missing-title = { $feature } needs { $permission }: { $access } on { $owner }
# The line under the title.
github-app-missing-detail = Its posts wait until the App's owner grants it on GitHub and { $owner } accepts.
# Button on the card: opens the App's permissions page on GitHub.
github-app-grant = Grant on GitHub

## The Inbox card for a permission Notchling never asks for

# Title of the card. $permission is GitHub's permission name (administration, secrets…), $owner is the GitHub account the App is installed on, or the App itself.
github-app-extra-title = The bot has { $permission } on { $owner }
# The line under the title.
github-app-extra-detail = Notchling never needs this permission. Remove it on GitHub to keep the bot safe.
# Button on the card: opens the App's permissions page on GitHub.
github-app-extra-open = Remove on GitHub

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
# The line under the heading.
github-app-intro = The bot posts on GitHub for this organization's projects. Its key stays in the Vault.
# Label before the row of organizations to pick from.
github-app-organization = Organization
# Heading over the list of accounts the App is installed on.
github-app-installations = Installations
# Shown when the App is installed nowhere yet.
github-app-no-installations = Not installed anywhere yet
# Field label on the Create Bot form: the GitHub user or organization that will own the App.
github-app-owner = Owner on GitHub
# Choice on the Create Bot form: the owner is a personal GitHub account.
github-app-owner-user = Personal Account
# Choice on the Create Bot form: the owner is a GitHub organization.
github-app-owner-org = GitHub Organization
# Label before the features to turn on, on the Create Bot form.
github-app-features = Features
# Button: closes a form without doing anything.
github-app-cancel = Cancel
# Button on the Use Existing Bot form: links the App.
github-app-link = Link Bot
# Shown when the browser came back but GitHub's reply couldn't be used. $reason is a short code.
github-app-failed = Creating the bot failed ({ $reason }). Try again.
# Shown when nobody finished on GitHub in time.
github-app-expired = The 15 minutes ran out. Try again.
# The question before forgetting the bot.
github-app-forget-ask = Forget this bot? The App stays on GitHub.
# Choice when forgetting: keep the private key in the Vault.
github-app-forget-keep = Forget, Keep Key
# Choice when forgetting: remove the private key from the Vault too.
github-app-forget-remove = Forget and Remove Key
# Field label on the Paste the Address form.
github-app-address = Address GitHub ended on
# Line under the bot's name: who owns it on GitHub. $owner is the GitHub account.
github-app-owned-by = Owned by { $owner }
# Line under the bot's name for a bot linked by number. $id is the App ID.
github-app-linked-id = App ID { $id }
# Shown while a request runs.
github-app-working = Working…
# Shown when an agent's request opened this page. $action is what it asked, create or link.
github-app-asked = An agent asked for this. Finish here to tell it done.

## Refusals of a GitHub command from outside a project

# Said to an agent or a terminal whose organization Notchling cannot tell. The command needs a session in a project's folder, or the app.
github-app-no-organization = Notchling does not know this session's organization. Run this from a session in the project's folder, or use the app.
# Said when the organization named is not the caller's own.
github-app-other-organization = There is no such organization.
# Said when a page size or cursor is not a number.
github-app-bad-page = limit and cursor are whole numbers.
