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

# In place of how active a bot is: the bot is installed, but this version of Notchling has no work for it yet and never starts it.
bots-board-level-cannot-run = Doesn't run in this version
# What an agent reads when it asks for, or looks at, a bot that this version of Notchling never starts. $bot is the bot's name, such as scout.
bots-board-cannot-run = This version of Notchling doesn't run the bot { $bot } yet.

# What a bot row says about the end of its permission. $date is the day it ends, such as Dec 12.
bots-board-grant-ends = Ends { $date }

## Schedule

# Heading above the triggers of a bot.
bots-board-schedule = Schedule
# Shown when the trigger list could not be read.
bots-board-schedule-unavailable = Schedule unavailable
# Shown when the bot has no triggers.
bots-board-schedule-empty = No triggers
# What the review heads recipe does.
bots-board-schedule-recipe-heads = Reviews new commits on open pull requests
# What the review digest recipe does.
bots-board-schedule-recipe-digest = Sends the findings to the Inbox
# What the planning recipe does for one item.
bots-board-schedule-recipe-plan = Plans work on an item
# What the planning recipe does for the queue.
bots-board-schedule-recipe-plan-queue = Looks for queued work to plan
# What the bug build recipe does.
bots-board-schedule-recipe-build-bug = Fixes bugs
# What the feature build recipe does.
bots-board-schedule-recipe-build-feature = Builds features
# What the documentation build recipe does.
bots-board-schedule-recipe-build-docs = Updates documentation
# An hourly schedule. $minute is a two-digit minute within the local hour, such as 00.
bots-board-schedule-hourly = Every hour at :{ $minute }
# A schedule that runs every few minutes. $minutes is how many minutes, such as 5.
bots-board-schedule-minutes = Every { $minutes } min
# A schedule that runs on weekdays. $time is the local 24-hour time, such as 16:00.
bots-board-schedule-weekdays = Weekdays at { $time }
# A schedule shown as cron syntax. $cron is the expression; $zone is its time zone.
bots-board-schedule-cron = { $cron } ({ $zone })
# A one-time schedule. $when is an absolute date and time, such as on Dec 12 at 09:00.
bots-board-schedule-once = Once { $when }
# A schedule that runs in response to an event. $event is the event name.
bots-board-schedule-event = On event { $event }
# A schedule that runs by hand.
bots-board-schedule-manual = Manual
# A trigger that is switched off.
bots-board-schedule-off = Off
# A scheduled time that has just arrived.
bots-board-schedule-due = Due now
# A run less than an hour away. $minutes is the number of whole minutes until the run, rounded up.
bots-board-schedule-in-minutes = In { $minutes } min
# A run later today. $time is the local 24-hour time.
bots-board-schedule-today = Today at { $time }
# A run tomorrow. $time is the local 24-hour time.
bots-board-schedule-tomorrow = Tomorrow at { $time }
# A future run farther away. $date and $time are the local date and 24-hour time.
bots-board-schedule-on-date = On { $date } at { $time }
# A date and time inside a sentence. $date and $time are local.
bots-board-schedule-on-time = on { $date } at { $time }
# A time today inside a sentence. $time is the local 24-hour time.
bots-board-schedule-at-time = at { $time }
# The last run of a trigger. $outcome is a word such as Passed; $when is a local time phrase.
bots-board-schedule-last-run = { $outcome } { $when }
# The last skip of a trigger. $when is a local time phrase; $reason is why the run was skipped.
bots-board-schedule-last-skip = Skipped { $when }: { $reason }
# Why a run was skipped at the five-hour limit.
bots-board-schedule-why-five-hour = the 5-hour limit is at or over 60%
# Why a run was skipped at the weekly limit.
bots-board-schedule-why-weekly = the weekly limit is at or over 70%
# Why a run was skipped while the trigger was held.
bots-board-schedule-why-held = the trigger is on hold
# Why a run was skipped when an earlier run was still going.
bots-board-schedule-why-overlap = a previous run is still running
# Why a run was skipped without a limit reading.
bots-board-schedule-why-no-reading = no limit reading is available
# Why a run was skipped when no account may take delegated work.
bots-board-schedule-why-no-account = no account is switched on for delegated work
# Why a run was skipped with an unusable limit reading.
bots-board-schedule-why-unusable = the limit reading is unusable
# Why a run was skipped without a current grant.
bots-board-schedule-why-no-grant = the bot has no current grant
# Why a run was skipped at the overall session cap.
bots-board-schedule-why-sessions = too many bot sessions are open
# Why a run was skipped at the project's session cap.
bots-board-schedule-why-sessions-in-project = too many bot sessions are open in this project
# Why a run was skipped at the open-card cap.
bots-board-schedule-why-cards = too many cards are waiting for an answer
# Why a run was skipped while another run held its item.
bots-board-schedule-why-lease = another run holds the item
# Why a run was skipped when the bot store could not be read or written.
bots-board-schedule-why-store = the bot store could not be accessed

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
# Shown beside Set Repository when the project has no repository.
bots-board-no-repo = No repository set: runs stop until you set one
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
# A review that asks for changes but has no finding to show. It must not read as a clean review.
bots-board-review-no-place = Changes asked for, with no named place
# Count of findings of one review.
bots-board-review-found = { $count ->
    [one] 1 finding
   *[other] { $count } findings
}
# A pull request of which only a part was read, with no finding in that part. It must not read as a clean review.
bots-board-review-partial = Reviewed in part: no problems in what was read
# The same with findings. $count is the count of findings in the part that was read.
bots-board-review-partial-found = { $count ->
    [one] Reviewed in part: 1 finding
   *[other] Reviewed in part: { $count } findings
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

## Build steps

# The step a Builder is on: it writes the change.
bots-board-step-writing = Writing
# The step a Builder is on: it checks that the new test fails without the fix.
bots-board-step-checking-repro = Checking the test
# The step a Builder is on: the checks run on a machine.
bots-board-step-checking = Checking
# The step a Builder is on: this Mac first builds the project without the change, so its checks are fast.
bots-board-step-preparing = Preparing this Mac
# The step a Builder is on: it fixes what the checks, the review or CI found.
bots-board-step-fixing = Fixing
# The step a Builder is on: a stronger model fixes what the first one could not.
bots-board-step-step-up = Fixing with a stronger model
# The step a Reviewer is on: it reviews the change.
bots-board-step-reviewing = Reviewing
# The step a Reviewer is on: it reviews the change again after a fix.
bots-board-step-re-reviewing = Reviewing again
# The step Notchling is on: it pushes the branch and opens the draft pull request.
bots-board-step-publishing = Opening the pull request
# The step Notchling is on: it waits for the checks on GitHub.
bots-board-step-ci = Waiting for CI
# The step of a change that is ready for you to merge.
bots-board-step-ready = Ready to merge
# Why an item is parked: its limit was reached.
bots-board-step-limit = Limit reached
# Why an item is parked: the budget for the week is used.
bots-board-step-budget = Budget used
# Why an item is parked: too many items run at once.
bots-board-step-wip = Waiting for a free slot
# Why an item is parked: no machine can run its checks.
bots-board-step-no-machine = No machine free
# Why an item is parked: this Mac would run its checks and has too little free disk space.
bots-board-step-low-disk = This Mac's disk is nearly full
# Why an item is parked: this Mac would run its checks and has too little free memory.
bots-board-step-low-memory = This Mac is short of memory
# Why an item is parked: its checks ran on this Mac and were stopped twice because they took too long.
bots-board-step-slow-here = The checks take too long on this Mac
# Why an item is parked: files of an earlier check on this Mac cannot be removed, so no new check starts.
bots-board-step-leftover = An earlier check left files behind
# Why an item is parked: the vault is off, so the bots cannot use their key.
bots-board-step-vault-off = Vault is off
# Why an item is parked: the checks need a network that is not there.
bots-board-step-needs-network = Needs the network
# Why an item is parked: the bot could not save its progress on this Mac.
bots-board-step-unsaved = Couldn't save
# Why an item waits for you: CI failed.
bots-board-step-ci-red = CI failed
# Why an item waits for you: the change grew past the size a bot may send.
bots-board-step-too-big = Change too big
# Why an item waits for you: the change touches files a bot may not change.
bots-board-step-protected = Protected files
# Why an item waits for you: the new test does not show the bug.
bots-board-step-repro-unclear = Test does not show the bug
# Why an item waits for you: the reviewers disagree.
bots-board-step-review-split = Reviewers disagree

## Machine marks

# Heading of the line in a machine's card that lists the work it is marked for.
bots-board-marks = Bot work
# A machine's mark: it runs the Builder's checks.
bots-board-mark-checks = Runs checks
# A machine's mark: it runs the models of the bots.
bots-board-mark-model = Runs models
# A machine's mark: it is the machine that publishes to GitHub.
bots-board-mark-publish = Publishes
# How many jobs a marked machine takes at once. $count is a number.
bots-board-mark-at-once = { $count } at once
# The tools a marked machine has. $tools is a list of names.
bots-board-mark-tools = with { $tools }
# Shown in a machine's card when no mark is set.
bots-board-mark-none = No bot work
# Button on a reviewed pull request that opens the review the Reviewer posted on GitHub in the browser.
bots-board-review-open = Open Review
