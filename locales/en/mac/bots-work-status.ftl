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
