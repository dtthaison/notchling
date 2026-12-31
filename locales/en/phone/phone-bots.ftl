### The phone: the maintainer bots' board and an item's room.

# Title of the Bots row in the Sessions tab and of the board's screen.
phone-bots-title = Bots

# Shown on the Bots row when nothing waits for you.
phone-bots-row-idle = Nothing waits for you

# Shown on the Bots row.
# $count is the number of work items that wait for you.
phone-bots-row-waiting = { $count ->
    [one] { NUMBER($count) } item waits for you
   *[other] { NUMBER($count) } items wait for you
}

# Shown on the board when the bots have no work.
phone-bots-empty-title = No work yet

# Shown on the board when the bots have no work.
phone-bots-empty-body = Work the bots propose or take on shows up here.

# Shown on the board when it could not be loaded.
phone-bots-load-failed = Couldn't load the board.

# Heading of a group on the board.
phone-bots-group-waiting-for-you = Waiting for You

# Heading of a group on the board.
phone-bots-group-blocked = Blocked

# Heading of a group on the board.
phone-bots-group-review = Review

# Heading of a group on the board.
phone-bots-group-building = Building

# Heading of a group on the board.
phone-bots-group-planning = Planning

# Heading of a group on the board.
phone-bots-group-queued = Queued

# Heading of a group on the board.
phone-bots-group-parked = Parked

# Heading of a group on the board.
phone-bots-group-proposed = Proposed

# Heading of a group on the board.
phone-bots-group-done = Done

# Heading of a group on the board.
phone-bots-group-closed = Closed

# Beside a work item whose running step you stopped.
phone-bots-held = Held

# On a work item's row. $done and $total are numbers of tasks.
phone-bots-tasks = { $done } of { $total } tasks

# On a work item's row. $number is the issue's number.
phone-bots-issue = Issue #{ $number }

# On a work item's row. $name is the bot that holds the item.
phone-bots-owner = With { $name }

# Heading of an item's tasks in its room.
phone-bots-room-tasks = Tasks

# Heading of an item's log in its room.
phone-bots-room-log = Log

# Heading of an item's notes in its room.
phone-bots-room-notes = Notes

# Heading of an item's outputs in its room.
phone-bots-room-outputs = Outputs

# Shown in a room under a heading that has nothing.
phone-bots-room-none = Nothing yet

# Shown in a room when the item could not be loaded.
phone-bots-room-load-failed = Couldn't load this item.

# Shown under a room's log when the Mac holds more lines.
phone-bots-room-more = More lines are on your Mac.

# A task's status in a room.
phone-bots-task-todo = To do

# A task's status in a room.
phone-bots-task-doing = Doing

# A task's status in a room.
phone-bots-task-done = Done

# A task's status in a room.
phone-bots-task-skipped = Skipped

# A line of an item's log. $from and $to are state names.
phone-bots-log-state = Moved from { $from } to { $to }

# A line of an item's log. $by is who did it.
phone-bots-log-by = by { $by }

# A line of an item's log that the phone has no words for. $kind is the Mac's name for it.
phone-bots-log-other = { $kind }

# Label of the box where you write a note to the bots.
phone-bots-note-hint = Write a note for the bots

# Button that sends the note.
phone-bots-note-send = Send Note

# Shown after a note was sent.
phone-bots-note-sent = The Mac has your note.

# Button on an item.
phone-bots-action-approve = Approve

# Button on an item.
phone-bots-action-reject = Reject

# Button on an item.
phone-bots-action-park = Park

# Button on an item.
phone-bots-action-retry = Retry

# Button on an item.
phone-bots-action-stop = Stop

# Shown on an item that waits for a plan to be read. The plan opens only on the Mac.
phone-bots-plan-open-on-mac = Open on your Mac

# Title of the box that shows an output's text.
phone-bots-output-title = Output

# Shown under an output's text that was cut short.
phone-bots-output-truncated = The text is cut. The rest is on your Mac.

# Shown when an output's text could not be loaded.
phone-bots-output-failed = Couldn't load this output.

# Button on a card in the Inbox that opens the item's room.
phone-bots-open-room = Open Item

# Read aloud for a button that opens an output. $kind is its kind and $bot is the bot that made it.
phone-bots-output-label = { $kind } from { $bot }

# Joins two short facts about a work item in a row and for a screen reader. $first and $second are the facts.
phone-bots-join = { $first } · { $second }

# Heading of a group on the board with how many items it holds. $name is the group's name and $count a number.
phone-bots-group-count = { $name } ({ $count })

## Build steps, progress and proof

# The step a build item is at, on its row and in its room.
phone-bots-step-writing = Writing

# The step a build item is at, on its row and in its room.
phone-bots-step-checking-repro = Checking the test

# The step a build item is at, on its row and in its room.
phone-bots-step-checking = Checking

# The step a build item is at, on its row and in its room.
phone-bots-step-preparing = Preparing the Mac

# The step a build item is at, on its row and in its room.
phone-bots-step-fixing = Fixing

# The step a build item is at, on its row and in its room.
phone-bots-step-step-up = Fixing with a stronger model

# The step a build item is at, on its row and in its room.
phone-bots-step-reviewing = Reviewing

# The step a build item is at, on its row and in its room.
phone-bots-step-re-reviewing = Reviewing again

# The step a build item is at, on its row and in its room.
phone-bots-step-publishing = Opening the pull request

# The step a build item is at, on its row and in its room.
phone-bots-step-ci = Waiting for CI

# The step a build item is at, on its row and in its room.
phone-bots-step-ready = Ready to merge

# The step a build item is at, on its row and in its room.
phone-bots-step-budget = Budget used

# The step a build item is at, on its row and in its room.
phone-bots-step-wip = Waiting for a free slot

# The step a build item is at, on its row and in its room.
phone-bots-step-no-machine = No machine free

# The step a build item is at, on its row and in its room.
phone-bots-step-low-disk = The Mac's disk is nearly full

# The step a build item is at, on its row and in its room.
phone-bots-step-low-memory = The Mac is short of memory

# The step a build item is at, on its row and in its room.
phone-bots-step-unsaved = Couldn't save

# The step a build item is at, on its row and in its room.
phone-bots-step-slow-here = The checks take too long on the Mac

# The step a build item is at, on its row and in its room.
phone-bots-step-leftover = An earlier check left files behind on the Mac

# The step a build item is at, on its row and in its room.
phone-bots-step-vault-off = Vault is off

# The step a build item is at, on its row and in its room.
phone-bots-step-needs-network = Needs the network

# The step a build item is at, on its row and in its room.
phone-bots-step-ci-red = CI failed

# The step a build item is at, on its row and in its room.
phone-bots-step-too-big = Change too big

# The step a build item is at, on its row and in its room.
phone-bots-step-protected = Protected files

# The step a build item is at, on its row and in its room.
phone-bots-step-repro-unclear = Test does not show the bug

# The step a build item is at, on its row and in its room.
phone-bots-step-review-split = Reviewers disagree

# The step of an item parked because its limit was reached.
phone-bots-step-limit = Limit reached

# Heading of an item's progress in its room.
phone-bots-room-progress = Progress

# Heading of an item's proof in its room.
phone-bots-room-proof = Proof

# Shown in the proof section while it loads.
phone-bots-proof-loading = Loading the proof

# Shown in the proof section when it could not be loaded.
phone-bots-proof-failed = Couldn't load the proof.

# How many rounds an item went through. $fix, $review and $ci are numbers.
phone-bots-rounds = Fix rounds { $fix } · Review rounds { $review } · CI rounds { $ci }

# How many times the writer ran. $runs and $ups are numbers.
phone-bots-writer-runs = { $runs ->
    [one] 1 writer run · { $ups } with a stronger model
   *[other] { $runs } writer runs · { $ups } with a stronger model
}

# The pull request of an item, as a draft. $number is its number.
phone-bots-pr-draft = Pull request #{ $number }, draft

# The pull request of an item that is ready for review. $number is its number.
phone-bots-pr-ready = Pull request #{ $number }, ready for review

# Button that copies the pull request's link.
phone-bots-pr-copy = Copy Link

# Shown after the link was copied.
phone-bots-pr-copied = Link copied.

# The commit the work is at. $sha is the start of the commit.
phone-bots-head = Commit { $sha }

# How long the checks took in all. $time is a short time such as 4m 10s.
phone-bots-check-time = Checks took { $time }

# How much of the week's budget the item used. $percent is a number.
phone-bots-week-share = { $percent }% of the week's budget

# When a parked item comes back. $time is a date and a time.
phone-bots-parked-until = Comes back { $time }

# Count of checks that passed. $count is a number.
phone-bots-checks-passed = { $count } passed

# Count of checks that failed. $count is a number.
phone-bots-checks-failed = { $count } failed

# Count of checks that run now. $count is a number.
phone-bots-checks-running = { $count } running

# A short time of minutes and seconds. $minutes and $seconds are numbers.
phone-bots-duration-minutes = { $minutes }m { $seconds }s

# A short time of seconds. $seconds is a number.
phone-bots-duration-seconds = { $seconds }s

# The commits of a change. $commits is a list such as test abc1234, fix def5678.
phone-bots-proof-commits = Commits: { $commits }

# The role of a commit: it adds the test.
phone-bots-proof-role-test = test

# The role of a commit: it fixes the bug.
phone-bots-proof-role-fix = fix

# The role of a commit: it answers a review.
phone-bots-proof-role-review-fix = review fix

# The role of a commit: it fixes a CI failure.
phone-bots-proof-role-ci-fix = CI fix

# What the new test did on main and on the branch. $main and $branch are results.
phone-bots-proof-repro = The test on main: { $main }. On the branch: { $branch }.

# A check's result line. $kind is the kind of check, $node is the machine, $result is its result, $time is a short time.
phone-bots-proof-check = { $kind } on { $node }: { $result }, { $time }

# The kind of a check.
phone-bots-check-repro-main = Test on main

# The kind of a check.
phone-bots-check-repro-branch = Test on the branch

# The kind of a check.
phone-bots-check-full = Full checks

# The kind of a check.
phone-bots-check-docs = Docs checks

# The kind of a check.
phone-bots-check-flutter = Phone checks

# The kind of a check.
phone-bots-check-self-test = Self test

# The zone check of a change. $result is its result.
phone-bots-proof-zone = Zone: { $result }

# The protected files a change touches. $files is a list of paths.
phone-bots-proof-protected = Protected: { $files }

# The size of a change. $files and $lines are numbers.
phone-bots-proof-scope = { $files } files, { $lines } lines

# The review of a change. $model is the model's name, $verdict is its verdict, $rounds is a number.
phone-bots-proof-review = { $rounds ->
    [one] Review by { $model }: { $verdict } after 1 round
   *[other] Review by { $model }: { $verdict } after { $rounds } rounds
}

# The findings of the review. $must and $should are numbers.
phone-bots-proof-findings = { $must } must fix, { $should } should fix

# The writer of a change. $tool, $model and $effort name it.
phone-bots-proof-writer = Written by { $model } in { $tool } at { $effort }

# What the work cost. $units and $tokens are numbers.
phone-bots-proof-cost = { $units } units, { $tokens } tokens

# The start of the sha of the spec the change was built from. $sha is a short hash.
phone-bots-proof-spec = Spec { $sha }

# A result: it passed.
phone-bots-result-pass = passed

# A result: it failed.
phone-bots-result-fail = failed

# A result: it was left out.
phone-bots-result-skip = skipped

# A result: it ran out of time.
phone-bots-result-timeout = timed out

# A result nothing here knows.
phone-bots-result-other = unknown

# A review verdict: nothing to change.
phone-bots-verdict-merge = approved

# A review verdict: changes are needed.
phone-bots-verdict-changes = changes needed

# A review verdict nothing here knows.
phone-bots-verdict-other = no verdict

# Button in the bots board's top bar that opens the personal bots screen.
phone-bots-personal-open = Personal Bots

# Title of the personal bots screen.
phone-bots-personal-title = Personal Bots

# Shown when the Mac is too old for personal bots or has none.
phone-bots-personal-failed = This Mac can't show its personal bots.

# Button that stops every personal bot's running answer.
phone-bots-stop-all = Stop All

# Question before Stop All.
phone-bots-stop-all-confirm = Stop every personal bot that is answering now?

# Button that leaves the question without stopping.
phone-bots-stop-all-cancel = Cancel

# Line after Stop All. $count is how many answers were stopped.
phone-bots-stop-all-done = { $count ->
    [one] Stopped { NUMBER($count) } answer
   *[other] Stopped { NUMBER($count) } answers
}

# Heading over what the bot asks before it sends, deletes or spends.
phone-bots-actions = Actions

# Shown when no action waits for an answer.
phone-bots-actions-empty = Nothing waits for you.

# Button: send this one action now.
phone-bots-action-allow-once = Allow Once

# Button: change the text of the action before it goes.
phone-bots-action-edit = Change Text

# Button in the text box: save the changed text.
phone-bots-action-save = Save Text

# Button: refuse this action.
phone-bots-action-deny = Deny

# State of a card: the owner hasn't answered yet.
phone-bots-action-waiting = Waits for you

# State of a draft: it did not go out.
phone-bots-action-draft = Draft

# Label before the people a mail goes to.
phone-bots-action-to = To

# Label before the people who get a copy of a mail.
phone-bots-action-cc = Cc

# Label before the subject of a mail.
phone-bots-action-subject = Subject

# Label before the bot's plan for this action.
phone-bots-action-plan = Plan

# Line on a routine draft: how many problems a model from another family found. $count is the number.
phone-bots-action-judged = { $count ->
    [one] Judge: { NUMBER($count) } issue
   *[other] Judge: { NUMBER($count) } issues
}

# Shown under the cards: standing grants are set only on the Mac.
phone-bots-action-grants-on-mac = Standing grants are set on the Mac.

# Shown when an answer to a card did not reach the Mac.
phone-bots-action-failed = The answer did not reach the Mac.

# Heading over what the bot remembers.
phone-bots-memory = Memory

# Shown when the bot remembers nothing yet.
phone-bots-memory-empty = Nothing remembered yet.

# Heading over the bot's ended conversations and routine runs.
phone-bots-episodes = Episodes

# Under an episode. $count is how many turns it had.
phone-bots-episode-turns = { $count ->
    [one] { NUMBER($count) } turn
   *[other] { NUMBER($count) } turns
}

# Heading over one day of the bot's journal.
phone-bots-journal = Journal

# Shown when the journal day is empty.
phone-bots-journal-empty = Nothing happened this day.

# Journal lines: what happened at that time. A routine's name may follow after a dot.
phone-bots-step-routine-started = Routine started
phone-bots-step-routine-ended = Routine ended
phone-bots-step-routine-dropped = Routine skipped while the Mac slept
phone-bots-step-routine-timed-out = Routine took too long and was stopped
phone-bots-step-routine-retry = Routine will try again
phone-bots-step-reminder = Reminder shown
phone-bots-step-chat-started = Chat reply started
phone-bots-step-chat-ended = Chat reply ended
phone-bots-step-chat-refused = Chat message refused
phone-bots-step-chat-stopped = Chat reply stopped
phone-bots-step-chat-held = Chat reply held by a usage limit
phone-bots-step-chat-failed = Chat reply failed
# A journal line of a kind this phone does not know yet.
phone-bots-step-other = Something else happened

# Heading of the list of Vault secrets a personal bot may use.
phone-bots-secrets = Secrets

# Under Secrets when the bot may use none.
phone-bots-secrets-empty = This bot uses no secrets.

# When the bot's use of a secret ends.
# $date is a short date.
phone-bots-secret-until = Until { $date }

# A secret the bot owns: its use never ends by itself.
phone-bots-secret-forever = Until you revoke it

# How often the bot used a secret in the last 7 days.
# $count is the number of uses.
phone-bots-secret-uses = { $count ->
    [one] Used once this week
   *[other] Used { NUMBER($count) } times this week
}

# Tag: the bot may use this secret only in turns you start.
phone-bots-secret-owner-only = Your turns only

# Tag: a run that had read outside text used this secret.
phone-bots-secret-tainted = Used after outside text

# Button that ends the bot's use of one secret.
phone-bots-secret-revoke = Revoke

# Question before Revoke.
# $entry is the Vault entry's name.
phone-bots-secret-revoke-confirm = Stop the bot using { $entry }? Sharing it again needs the Mac.

# Shown after a Revoke.
# $entry is the Vault entry's name.
phone-bots-secret-revoked = Revoked { $entry }
# Shown when revoking a secret fails. $entry is the Vault entry's name.
phone-bots-secret-revoke-failed = Couldn't revoke { $entry }. Try again.
