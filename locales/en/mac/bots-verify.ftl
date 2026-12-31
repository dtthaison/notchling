### The Bots board in Chat: what the Verifier found out about each GitHub issue of a project.

## Verdicts

# Heading of the latest issue checks of a project.
bots-verify-verdicts = Issue checks
# Shown when the project has no checked issue.
bots-verify-no-verdicts = No issue checked yet
# One checked issue. $number is the issue number, $class is a word such as Bug, $outcome is a word such as Reproduced.
bots-verify-line = #{ $number } · { $class } · { $outcome }
# Note under a checked issue that repeats an earlier one. $number is the number of that earlier issue.
bots-verify-duplicate-of = Same as #{ $number }
# Note under a checked issue that lacks details. $items is a list of what is missing, such as version, steps.
bots-verify-missing = Missing: { $items }
# Under a checked issue: the person who opened it can push to the repository.
bots-verify-reporter-collaborator = From a collaborator
# Under a checked issue: the person who opened it is not a collaborator of the repository.
bots-verify-reporter-stranger = From outside the project
# Under a checked issue: code checked the evidence, so the verdict could go out without asking.
bots-verify-confidence-high = Confident
# Under a checked issue: the verdict needs a person to look before anything goes out.
bots-verify-confidence-low = Not confident
# Under a checked issue: the bug was tried on this Mac.
bots-verify-ran-on-mac = Tried on this Mac
# Under a checked issue: where the bug was tried. $machine is a machine name.
bots-verify-ran-on = Tried on { $machine }
# Under a checked issue: the project's machine was offline, so the bug was tried on this Mac. $machine is a machine name.
bots-verify-ran-on-mac-offline = Tried on this Mac ({ $machine } was offline)

## Classes

# What kind of issue it is: something is broken.
bots-verify-class-bug = Bug
# What kind of issue it is: a new thing is asked for.
bots-verify-class-feature = Feature
# What kind of issue it is: something existing should get better.
bots-verify-class-enhancement = Enhancement
# What kind of issue it is: none of the other kinds.
bots-verify-class-other = Other

## Outcomes

# Outcome of an issue check: the same issue was reported before.
bots-verify-outcome-duplicate = Duplicate
# Outcome of an issue check: the bug happened again when tried.
bots-verify-outcome-reproduced = Reproduced
# Outcome of an issue check: the bug did not happen when tried.
bots-verify-outcome-not-reproduced = Not reproduced
# Outcome of an issue check: the issue does not say enough to try it.
bots-verify-outcome-needs-details = Needs details
# Outcome of an issue check: it was not checked.
bots-verify-outcome-unverified = Not checked
# Outcome of an issue check: it comes from someone outside the project, so no model read it; a maintainer decides.
bots-verify-outcome-needs-maintainer = Needs a maintainer
# Outcome of an issue check: the requested feature fits the goals of the project.
bots-verify-outcome-fits = Fits the goals
# Outcome of an issue check: the requested feature does not fit the goals of the project.
bots-verify-outcome-no-fit = Does not fit
# Outcome of an issue check: the issue is neither a bug nor a feature.
bots-verify-outcome-other = Not a bug or feature
# Outcome of an issue check: the check itself broke.
bots-verify-outcome-failed = Check failed

## Approval before posting to an issue

# $repo is owner/repository. $number is the issue number.
bots-verify-post-title = Post this comment on { $repo }#{ $number }?
# Card title when the comment says the issue fits the project: the Send button posts it and also approves the issue.
# $repo is owner/repository. $number is the issue number.
bots-verify-fits-title = Post the comment and approve { $repo }#{ $number }?
# First line of that card. "Send" is the card's button.
bots-verify-fits-counts = Send also approves this issue as written: later, a pull request for it may merge without asking you. If the text changes, you're asked again.
# $repo is owner/repository. $number is the issue number.
bots-verify-close-title = Close { $repo }#{ $number } as not planned?
# The action that will accompany the comment. $status is the GitHub status name.
bots-verify-move = Set Status to { $status }
bots-verify-unchanged = Leave Status unchanged
bots-verify-unavailable = Status not available here
bots-verify-send = Send
bots-verify-close = Close
bots-verify-edit = Edit
bots-verify-preview = Preview
bots-verify-skip = Skip
bots-verify-evidence = Edit the evidence for this comment
# Note on an approval card when Send failed and the card stays open.
bots-verify-not-sent = Not sent. GitHub didn't take it; press Send again.
# Note on an approval card when Send failed because a switch is off.
bots-verify-not-sent-off = Not sent. Turn on Bots and the Vault, then press Send again.
bots-verify-expired = Skipped
bots-verify-posted = Posted
bots-verify-held = Held
bots-verify-waiting = Waiting for your decision
# Under a Verifier run in the project's list of runs. The repro check is a check on a pull request. $why is a short reason, like no_app.
bots-verify-check-waits = The repro check could not be posted ({ $why }). The Verifier waits before it posts it again; its passes are still saved.
# Notification about the project's daily limit. $repo is owner/repository.
bots-verify-limit = The Verifier reached a limit for { $repo }
bots-verify-limit-comments = No more comments today.
bots-verify-limit-status = No more Status changes today.
bots-verify-limit-cards = Answer a pending card to make room for another.
# Auto-queue added its daily number of queue labels; the issue waits for a person.
bots-verify-limit-labels = No more queue labels today. The issue waits for you to queue it.
bots-verify-limit-rechecks = This issue has reached its recheck limit.
bots-verify-limit-reproductions = No more reproduction attempts today.
bots-verify-paused = The Verifier paused after three failed posts for { $repo }.
bots-verify-check-app = Check the GitHub App before resuming.
# Notification title when the GitHub App lacks permission to write to issues. $repo is owner/repository.
bots-verify-missing-permission = The GitHub App can't write to issues on { $repo }.
bots-verify-digest = Issue checks for { $repo }
# A line of the daily digest. $number is an issue number, $outcome and $post are short descriptions.
bots-verify-digest-line = #{ $number } · { $outcome } · { $post }

# Why the Verifier can't write a test with a tool: it can't be kept from running commands.
bots-verify-held-cant-confine = It can't write a test without running commands.
# Why the Verifier can't write a test with a tool: it has no model, or no account of it may do delegated work.
bots-verify-held-no-model = No model or account is set up to write a test with it.
