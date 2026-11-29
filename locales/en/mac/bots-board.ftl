### The Bots board in Chat: the maintainer bots of each project, their last runs and the work that is parked.

## Window

# Name of the Bots board and of the Chat footer button's tip.
bots-board-title = Bots
# Tip of the Chat footer button that opens the Bots board.
bots-board-tip = Maintainer bots
# Shown while the first read of the bots has not come back.
bots-board-loading = Reading the bots…
# Shown when the bots could not be read. $reason says why.
bots-board-error = The bots could not be read: { $reason }
# Shown when no bot is installed for any project.
bots-board-empty = No bots are installed. An agent can ask to set up the bots of a template for a project, and you answer on a card in the Inbox.
# Shown at the top while the bots switch is off.
bots-board-off = Bots are off. No bot runs until you turn them on in Settings.

## Stopping

# Button that pauses every bot and turns the bots switch off.
bots-board-stop-all = Stop All
# Tip of Stop All.
bots-board-stop-all-tip = Pause every bot and turn bots off
# Button that pauses the bots of one project.
bots-board-stop = Stop
# Tip of Stop on a project.
bots-board-stop-tip = Pause the bots of this project
# Button that lets the paused bots of one project run again.
bots-board-resume = Resume
# Tip of Resume on a project.
bots-board-resume-tip = Let the bots of this project run again
# Marks a project or a bot that is paused.
bots-board-paused = Paused

## Projects

# What a project's organization is, in small text beside its name. $organization is the organization's name.
bots-board-organization = in { $organization }
# How many items of a project wait for you.
bots-board-waiting = { $count ->
    [one] 1 item waits for you
   *[other] { $count } items wait for you
}
# The fold that holds the projects with nothing new. $count is how many.
bots-board-quiet = { $count ->
    [one] 1 quiet project
   *[other] { $count } quiet projects
}

## Bots

# How active a bot is: it works on its own.
bots-board-level-active = Active
# How active a bot is: it reviews and does not change anything.
bots-board-level-review-only = Review only
# How active a bot is: it only watches.
bots-board-level-watch = Watch
# How active a bot is: it does nothing.
bots-board-level-off = Off

# What a bot row says about the end of its permission. $date is the day it ends, such as Dec 12.
bots-board-grant-ends = Ends { $date }

## Runs

# Heading of a project's last runs.
bots-board-runs = Last Runs
# Said under Last Runs when the bots have not run yet.
bots-board-no-runs = No runs yet
# What a run says about itself. $when is how long ago it started; $machine is the machine it ran on; $tool is the tool.
bots-board-run-line = { $when } ago on { $machine } with { $tool }
# What a run that began a moment ago says.
bots-board-run-line-now = Just now on { $machine } with { $tool }
# Outcome of a run: it finished and found nothing wrong.
bots-board-outcome-pass = Passed
# Outcome of a run: it finished and found problems.
bots-board-outcome-issues = Found issues
# Outcome of a run: it could not go on.
bots-board-outcome-blocked = Blocked
# Outcome of a run: someone stopped it.
bots-board-outcome-interrupted = Interrupted
# Outcome of a run: it stopped at a limit and waits.
bots-board-outcome-parked = Parked
# Outcome of a run: it broke.
bots-board-outcome-failed = Failed
# Outcome of a run that has not ended.
bots-board-outcome-running = Running

## Parked work

# Heading of the work that stopped at a limit.
bots-board-parked = Parked
# When a parked item goes on. $in is how long from now, such as 2h 5m.
bots-board-parked-resumes = Resumes in { $in }
# A parked item whose limit has already reset.
bots-board-parked-due = Resumes now
# A parked item with no known reset time.
bots-board-parked-unknown = Waits for a limit to reset

## Repository

# Button on a project that opens the form to set its GitHub repository and folder.
bots-board-set-repo = Set Repository
# Tip of Set Repository.
bots-board-set-repo-tip = Tell the bots which GitHub repository and which folder on this Mac belong to this project
# Heading of the form that sets the repository of a project.
bots-board-repo-title = Set Repository
# Line under the heading of that form. $project is the project.
bots-board-repo-for = For the project { $project }
# Label of the field for the GitHub repository.
bots-board-repo-label = Repository
# Placeholder of that field.
bots-board-repo-placeholder = owner/name
# Label of the field for the project's folder on this Mac.
bots-board-root-label = Folder
# Placeholder of that field.
bots-board-root-placeholder = /Users/you/code/project
# Button that saves the repository form.
bots-board-repo-save = Save
# Button that closes the repository form without saving.
bots-board-repo-cancel = Cancel
# Shown when the repository is not owner/name.
bots-board-repo-bad-repo = The repository is owner/name, like acme/widgets.
# Shown when the folder is not an absolute path.
bots-board-repo-bad-root = The folder is a full path, like /Users/you/code/widgets.
# Shown when a field of the repository form is empty.
bots-board-repo-missing = Fill in both the repository and the folder.

## Reviews

# Heading of the latest pull request reviews of a project.
bots-board-reviews = Reviews
# Shown when the project has no reviewed pull request.
bots-board-no-reviews = No pull request is reviewed yet
# Shown with the reviews: how many findings the user rated useful. $useful and $rated are counts of findings.
bots-board-precision = { $useful } of { $rated } rated findings were useful
# Shown with the reviews while nothing is rated.
bots-board-precision-none = Nothing is rated yet
# A reviewed pull request. $pull is its number, $head is the start of the commit.
bots-board-review-head = Pull request #{ $pull } at { $head }
# A pull request the reviewer could not review.
bots-board-review-skipped = Not reviewed
# A reviewed pull request with no finding.
bots-board-review-clean = No findings
# Count of findings of one review.
bots-board-review-found = { $count ->
    [one] 1 finding
   *[other] { $count } findings
}
# Note that the finding text is written by a model, not by Notchling.
bots-board-review-model = Written by the model
# One finding. $severity is high, medium or low; $claim is the model's text; $file and $line say where.
bots-board-review-finding = { $severity }: { $claim } ({ $file }:{ $line })
# Shown when a review has more findings than the board lists.
bots-board-review-more = More findings are in notchling bot reviews.
# Button that rates the findings of a review as right.
bots-board-review-useful = Useful
# Button that rates the findings of a review as wrong.
bots-board-review-not-useful = Not Useful
# Shown in place of the buttons once a review is rated as useful.
bots-board-review-rated-useful = Rated useful
# Shown in place of the buttons once a review is rated as not useful.
bots-board-review-rated-not-useful = Rated not useful
