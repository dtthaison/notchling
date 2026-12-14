# Notification title when Work Status reached its daily limit. $repo is owner/repository.
bots-work-status-limit = Work Status reached its limit for { $repo }
bots-work-status-limit-detail = No more Status moves today.
# Title of the daily list of Status moves. $repo is owner/repository.
bots-work-status-digest = Work Status moves for { $repo }
# A line of that list. $number is an issue number, $status the Status it moved to.
bots-work-status-digest-line = #{ $number } moved to { $status }
# Notification title when Work Status can't run because the project has no GitHub App. $repo is owner/repository.
bots-work-status-no-app = Work Status needs the GitHub App for { $repo }
bots-work-status-no-app-detail = Set up the App for this project. Work Status starts again when it appears.
# Notification title when Work Status gave up on one issue. $number is an issue number, $repo is owner/repository.
bots-work-status-failed = Work Status couldn't move #{ $number } in { $repo }
bots-work-status-failed-detail = It tried five times. Move the issue by hand.

# Notification title when Work Status can't get the GitHub App's key or token. $repo is owner/repository.
bots-work-status-credentials = Work Status can't use the GitHub App for { $repo }
bots-work-status-credentials-detail = The App's key was not released or GitHub refused its token. Check the App and the Vault. Work Status tries again in a few hours.
# Notification title when Work Status can't read a repository's branches or pull requests. $repo is owner/repository.
bots-work-status-unreadable = Work Status can't read branches or pull requests in { $repo }
bots-work-status-unreadable-detail = GitHub didn't give the list. Check the repository name and the App's access. Work Status tries again later.
# Notification title when GitHub gave an unexpected answer to Work Status asking for an App token. $repo is owner/repository.
bots-work-status-token = Work Status can't get a GitHub token for { $repo }
bots-work-status-token-detail = GitHub answered in a way Work Status doesn't know. Check the App's install. Work Status tries again in five minutes.
