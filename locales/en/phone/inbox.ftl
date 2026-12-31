### The phone: the Inbox.

# Shown in the Inbox.
inbox-needs-you = Needs You

# Title of the section with the open items that only tell you something: nothing waits for you.
inbox-info = Info

# Shown in the Inbox.
inbox-done = Done

# Shown in the Inbox.
inbox-empty-title = Nothing Needs You

# Shown in the Inbox.
inbox-empty-body = Requests from your Mac show up here.

# Shown in the Inbox.
inbox-unsupported = Notchling on this Mac has no inbox yet.

# Shown in the Inbox.
inbox-open-on-mac = Open on Mac

# Shown in the Inbox.
# $action is the choice made on the Mac, such as Allow.
inbox-answered-on-mac = Answered on the Mac: { $action }

# Shown in the Inbox.
# $action is the choice you made, such as Allow.
inbox-answered-here = You answered: { $action }

# Shown in the Inbox.
inbox-declined = The Mac didn't take that answer. Try again on the Mac.

# Title of the question before the inbox answer that moves the primary here.
inbox-confirm-move-here-title = Move to this machine now?

# Body of that question.
inbox-confirm-move-here-body = Sessions continue here from the newest copy this machine holds. Work the old machine did after that is kept on it.

# Title of the question before an inbox answer that moves the primary although safety can't be shown.
inbox-confirm-move-anyway-title = Move anyway?

# Title of the question before the inbox answer that takes the primary back.
inbox-confirm-take-back-title = Take Back?

# Body of that question.
inbox-confirm-take-back-body = This machine becomes the primary again. Sessions that moved away come back when their turn ends.

# Title of the question before a waiting session continues from this machine's copy.
# $title is the session's name.
inbox-confirm-continue-title = Continue { $title } here?

# Body of that question.
inbox-confirm-continue-body-unnamed = The newer copy on the other machine is kept beside it.

# Title of the section at the top of the Inbox with the items an agent or a step waits on.
inbox-blocking = Waiting on You

# Shown on an item that waits, when it began less than a minute ago.
inbox-stopped-now = Stopped just now

# Shown on an item that waits.
# $count is how many whole minutes it has waited.
inbox-stopped-minutes = { $count ->
    [one] Stopped { $count } minute ago
   *[other] Stopped { $count } minutes ago
}

# Shown on an answered item while the Mac applies the answer.
inbox-outcome-applying = Applying…

# Shown on an answered item once the Mac applied the answer.
inbox-outcome-applied = Applied

# Shown on an answered item the Mac could not apply, when it gave no reason.
inbox-outcome-failed = Failed

# Shown on an answered item the Mac could not apply.
# $reason is the Mac's own explanation.
inbox-outcome-failed-reason = Failed: { $reason }

# Shown on an item that was taken back before it was answered.
inbox-outcome-withdrawn = Withdrawn

# Shown on an item that was taken back before it was answered.
# $reason is the Mac's own explanation.
inbox-outcome-withdrawn-reason = Withdrawn: { $reason }

# Shown on an item that was answered with a note for the agent.
# $note is what the person wrote.
inbox-sent-back = Sent back: { $note }

## A bot's grant card

# Heading of the lines that say what a bot's grant lets it do.
inbox-grant-heading = What it asks for

# Line of a grant card. $project is a project's name.
inbox-grant-project = In the project { $project }

# Line of a grant card. $bot is a bot's name.
inbox-grant-bot = For the bot { $bot }

# Line of a grant card. $tools is a list of tool names.
inbox-grant-tools = It may use { $tools }

# Line of a grant card.
inbox-grant-no-tools = It uses no tools

# Line of a grant card. $paths is a list of folders.
inbox-grant-paths = It may change files in { $paths }

# Line of a grant card.
inbox-grant-no-paths = It changes no files

# Line of a grant card. $commands is a list of commands.
inbox-grant-commands = It may run { $commands }

# Line of a grant card.
inbox-grant-no-commands = It runs no commands

# Line of a grant card.
inbox-grant-network = It may use the network

# Line of a grant card.
inbox-grant-no-network = It has no network

# Line of a grant card. $actions is a list of what Notchling may do on GitHub.
inbox-grant-publish = Notchling may { $actions } for it on GitHub

# Line of a grant card.
inbox-grant-no-publish = Notchling publishes nothing for it

# One thing Notchling may do for the bot on GitHub.
inbox-grant-publish-push = push its branch

# One thing Notchling may do for the bot on GitHub.
inbox-grant-publish-draft-pr = open a draft pull request

# One thing Notchling may do for the bot on GitHub.
inbox-grant-publish-ready = mark the pull request ready

# One thing Notchling may do for the bot on GitHub.
inbox-grant-publish-issue = file issues

# One thing Notchling may do for the bot on GitHub.
inbox-grant-publish-child = file sub-issues

# One thing Notchling may do for the bot on GitHub.
inbox-grant-publish-label = set labels

# One thing Notchling may do for the bot on GitHub.
inbox-grant-publish-unlabel = remove labels

# One thing Notchling may do for the bot on GitHub.
inbox-grant-publish-comment = write a status comment

# Line of a grant card.
inbox-grant-checks = Its checks run on a machine marked for checks, else on the Mac

# Line of a grant card.
inbox-grant-no-checks = No checks run for it

# Line of a grant card. $tool, $model and $effort name the writer.
inbox-grant-writer = It writes with { $model } in { $tool } at { $effort }

# Line of a grant card. $tool, $model and $effort name the stronger model.
inbox-grant-step-up = When that fails, it steps up to { $model } in { $tool } at { $effort }

# Line of a grant card. $date is a date and a time.
inbox-grant-ends = This lasts until { $date }

# The end of a long list on a grant card. $list is the shown part and $count is a number.
inbox-grant-more = { $list } and { $count } more

## A Verifier card: what Send posts on a GitHub issue

# Heading of the lines that say what Send posts on GitHub.
inbox-verdict-heading = What Send posts on GitHub

# Line of a Verifier card. $repo is owner/repository and $number is the issue's number.
inbox-verdict-issue = Issue { $repo } #{ $number }

# Line of a Verifier card. $outcome is one of the inbox-verdict-outcome words below, or the Mac's own word.
inbox-verdict-outcome = Verdict: { $outcome }

# A verdict: the issue repeats an earlier one.
inbox-verdict-outcome-duplicate = duplicate

# A verdict: the bug was reproduced.
inbox-verdict-outcome-reproduced = reproduced

# A verdict: the bug could not be reproduced.
inbox-verdict-outcome-not-reproduced = not reproduced

# A verdict: the issue needs more details from its writer.
inbox-verdict-outcome-needs-details = needs details

# A verdict: the feature fits the project's goals.
inbox-verdict-outcome-fits = fits the goals

# A verdict: the feature does not fit the project's goals.
inbox-verdict-outcome-no-fit = doesn't fit the goals

# Line of a Verifier card: the issue's writer works on the project.
inbox-verdict-trust-collaborator = Written by a collaborator

# Line of a Verifier card: the issue's writer is not a collaborator.
inbox-verdict-trust-stranger = Written by someone outside the project

# Line of a Verifier card: code checked the evidence.
inbox-verdict-confidence-high = Code checked the evidence

# Line of a Verifier card: no code checked the evidence.
inbox-verdict-confidence-low = No code checked the evidence

# Line of a Verifier card. $status is a status name on the project board.
inbox-verdict-status = Moves it to { $status }

# Line of a Verifier card: Send leaves the status as it is.
inbox-verdict-status-same = Its status stays

# Line of a Verifier card. $label is a GitHub label's name.
inbox-verdict-label = Adds the label { $label }

# Line of a Verifier card: Send closes the issue.
inbox-verdict-closes = Closes it as not planned

# Heading above the comment text Send posts.
inbox-verdict-comment = The comment

# Button on a Verifier card that opens the comment for editing.
inbox-verdict-edit = Edit Text

# Title of the sheet where the comment is edited.
inbox-verdict-edit-title = Edit the comment

# Button that saves the edited comment on the card. It does not post it.
inbox-verdict-edit-save = Save

# Button that closes the edit sheet without saving.
inbox-verdict-edit-cancel = Cancel

# Shown when the Mac is too old to take an edit from the phone.
inbox-verdict-edit-unsupported = This Mac can't take edits from the phone. Edit the text on the Mac.
