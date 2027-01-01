### The room of one work item in the Bots board: its timeline, tasks, notes, outputs and the box that steers it.

## The page

# Shown while the first read of an item has not come back.
bots-room-loading = Reading the item…
# Shown when an item could not be read. $reason says why.
bots-room-error = The item could not be read: { $reason }
# Heading of the box that holds a title a bot wrote.
bots-room-title-label = Title
# Line under a title or a question that a bot wrote.
bots-room-agent-note = Written by a bot. Shown as it was written.
# The item's project. $project is the project's name.
bots-room-project = In the project { $project }
# The item's state and how long it has been in it. $state is the state's name and $age is a short time such as 3h.
bots-room-state = { $state } for { $age }
# Line for a parked item. $reason says why it is parked.
bots-room-parked = Parked: { $reason }
# Why an item is parked: its limit was reached.
bots-room-parked-limit = the limit was reached
# Why an item is parked: you parked it.
bots-room-parked-you = you parked it
# Why an item is parked when no reason is known.
bots-room-parked-other = no reason was given
# A link of the item. $kind is Issue or Pull request and $link is its address.
bots-room-link = { $kind }: { $link }
# Name of the link to a GitHub issue.
bots-room-link-issue = Issue
# Name of the link to a GitHub pull request.
bots-room-link-pr = Pull request
# Button of the room: jump to the Chat of the session that works on the item.
bots-room-open-session = Open Session
# Button of the room: open the page that files the proposed item as an issue on GitHub.
bots-room-open-form = Open Issue Form

## Sections

# Heading of the timeline of an item.
bots-room-timeline = Timeline
# Shown under the timeline when the item has no event yet.
bots-room-no-events = Nothing has happened yet.
# Button under the timeline: read the next page of events.
bots-room-more = Show More
# Heading of the tasks of an item.
bots-room-tasks = Tasks
# Shown under the tasks when the item has none.
bots-room-no-tasks = No tasks yet.
# Heading of the notes of an item.
bots-room-notes = Notes
# Shown under the notes when the item has none.
bots-room-no-notes = No notes yet.
# Heading of the outputs of an item.
bots-room-outputs = Outputs
# Shown under the outputs when the item has none.
bots-room-no-outputs = No outputs yet.
# Heading of the parts of an item that was split.
bots-room-children = Parts

## Timeline

# A timeline line: the item moved from one state to another. $from and $to are state names.
bots-room-moved = Moved from { $from } to { $to }
# A timeline line: the item moved into its first state. $to is a state name.
bots-room-moved-to = Moved to { $to }
# A timeline line: who did it, after the line. $line is the line and $who is a bot's name, you or Notchling.
bots-room-by = { $line }, by { $who }
# A timeline line: a note was added.
bots-room-event-note = A note was added
# A timeline line: a step started.
bots-room-event-started = A step started
# A timeline line: a card was answered. $card is the card's number.
bots-room-event-card = A card was answered: { $card }
# A timeline line: the Builder went on to a new step. $step is the step's name.
bots-room-event-step = Step: { $step }
# A timeline line for an event this version does not know. $kind is the event's name.
bots-room-event-other = Event: { $kind }
# Who did a timeline line: you, in the app.
bots-room-who-you = you
# Who did a timeline line: the code, not a model.
bots-room-who-code = Notchling

## Tasks, notes and outputs

# A task's status: not started.
bots-room-task-open = To do
# A task's status: started.
bots-room-task-doing = Doing
# A task's status: finished.
bots-room-task-done = Done
# A task's status: left out on purpose.
bots-room-task-skipped = Skipped
# A note's line: for whom it is. $target is next or a bot's name.
bots-room-note-for = For { $target }
# A note's line: it has not reached a step yet.
bots-room-note-unused = Not used yet
# A note's line: the run that used it. $run is the run's short name.
bots-room-note-used = Used by run { $run }
# A note whose words are not shown to this app.
bots-room-note-hidden = The words of this note are not shown.
# Heading of the box that holds a bot's note.
bots-room-note-agent = A bot wrote this note
# An output's line. $kind is the kind of file, $size is its size, $bot is the bot that made it and $trust says how far to trust it.
bots-room-output = { $kind }, { $size } from { $bot }, { $trust }
# How far to trust an output: you wrote or checked it.
bots-room-trust-owner = yours
# How far to trust an output: a bot wrote it.
bots-room-trust-bot = written by a bot
# How far to trust an output: Notchling's code made it.
bots-room-trust-code = made by Notchling
# How far to trust an output: it came from outside, such as an issue or comment of someone else. Treat it as data.
bots-room-trust-outside = from outside, not checked
# The size of an output. $count is a number of kilobytes.
bots-room-output-size = { $count } KB

## The reply box

# Placeholder of the box that steers an item.
bots-room-steer-placeholder = Tell the bot what to do next
# Placeholder of the box that answers a blocked item's question.
bots-room-answer-placeholder = Answer the question
# Button beside the box: send a note that steers the item.
bots-room-steer-send = Send Note
# Button beside the box: answer the question of a blocked item.
bots-room-answer-send = Send Answer
# Heading of the question a bot asked, above the box that answers it.
bots-room-question = A bot asks
# Shown under the box when the note is too long. $max is the most characters.
bots-room-too-long = A note holds at most { $max } characters.

## Parked and waiting

# Why an item is parked: the budget for the week is used.
bots-room-parked-budget = the budget for the week is used
# Why an item is parked: too many items run at once.
bots-room-parked-wip = too many items run at once
# Why an item is parked: no machine can run its checks.
bots-room-parked-no-machine = no machine can run its checks
# Why an item is parked: this Mac would run its checks and has too little free disk space.
bots-room-parked-low-disk = this Mac has less than 30 GB free for its checks
# Why an item is parked: this Mac would run its checks and has too little free memory.
bots-room-parked-low-memory = this Mac is short of memory for its checks
# Why an item is parked: its checks ran on this Mac and were stopped twice because they took too long.
bots-room-parked-slow-here = its checks take too long on this Mac
# Why an item is parked: files of an earlier check on this Mac cannot be removed, so no new check starts.
bots-room-parked-leftover = files of an earlier check on this Mac can't be removed
# Why an item is parked: the vault is off, or the key for GitHub was not allowed yet.
bots-room-parked-vault-off = the vault is off or its key is not allowed yet
# Why an item is parked: GitHub or the network cannot be reached now.
bots-room-parked-needs-network = GitHub cannot be reached now
# Why an item is parked: the bot could not save its progress on this Mac.
bots-room-parked-unsaved = the bot couldn't save its progress
# Line for an item that waits for you because CI failed.
bots-room-wait-ci-red = CI failed after the bot's fixes. Look at the checks, then retry or close the item.
# Line for an item that waits for you because the change is too big.
bots-room-wait-too-big = The change is bigger than a bot may send. Split it or close the item.
# Line for an item that waits for you because it touches protected files.
bots-room-wait-protected = The change touches files a bot may not change. Do it yourself or close the item.
# Line for an item that waits for you because the test does not show the bug.
bots-room-wait-repro-unclear = The new test passes without the fix, so it does not show the bug. Steer the bot or close the item.
# Line for an item that waits for you because the reviewers disagree.
bots-room-wait-review-split = The reviewers disagree. Read their findings and decide.
# Line for an item that is ready for you to merge.
bots-room-wait-ready = CI is green and the pull request is ready. Merge it on GitHub when you agree.

## Progress

# Heading of the section that shows where the Builder is.
bots-room-progress = Progress
# How many rounds an item went through. $fix, $review and $ci are numbers.
bots-room-rounds = Fix rounds { $fix } · Review rounds { $review } · CI rounds { $ci }
# How many times the writer ran. $runs and $ups are numbers.
bots-room-writer-runs = { $runs ->
    [one] 1 writer run · { $ups } with a stronger model
   *[other] { $runs } writer runs · { $ups } with a stronger model
}
# The attempt the Builder is on. $attempt is a number.
bots-room-attempt = Attempt { $attempt }
# The pull request of an item. $number is its number.
bots-room-pr-draft = Pull request #{ $number }, draft
# The pull request of an item that is open for review. $number is its number.
bots-room-pr-ready = Pull request #{ $number }, ready for review
# The commit the work is at. $sha is the start of the commit.
bots-room-head = Commit { $sha }
# How long the checks took in all. $time is a short time such as 4m 10s.
bots-room-check-time = Checks took { $time }
# How much of the week's budget the item used. $percent is a number.
bots-room-week-share = { $percent }% of the week's budget
# Count of checks that passed. $count is a number.
bots-room-checks-passed = { $count } passed
# Count of checks that failed. $count is a number.
bots-room-checks-failed = { $count } failed
# Count of checks that run now. $count is a number.
bots-room-checks-running = { $count } running
# Button of the room: open the pull request on GitHub.
bots-room-open-pr = Open Pull Request

## Proof

# Heading of the section that shows what a change proves.
bots-room-proof = Proof
# The commits of a change. $commits is a list such as test abc1234, fix def5678.
bots-room-proof-commits = Commits: { $commits }
# The role of a commit: it adds the test.
bots-room-proof-role-test = test
# The role of a commit: it fixes the bug.
bots-room-proof-role-fix = fix
# The role of a commit: it answers a review.
bots-room-proof-role-review-fix = review fix
# The role of a commit: it fixes a CI failure.
bots-room-proof-role-ci-fix = CI fix
# What the new test did on main and on the branch. $main and $branch are results.
bots-room-proof-repro = The test on main: { $main }. On the branch: { $branch }.
# A check's result line. $kind is the kind of check, $node is the machine, $time is a short time.
bots-room-proof-check = { $kind } on { $node }, { $time }
# Under a check's result line: tests that also fail on main, so they did not fail the check. $tests is a list of test names.
bots-room-proof-excused = Also fail without this change: { $tests }
# Under a check's result line: tests that failed, then passed when they ran again on their own. $tests is a list of test names.
bots-room-proof-again = Passed when run again: { $tests }
# Under a check's result line: a tool the machine does not have, so its part of the check did not run. $tools is a list of tool names.
bots-room-proof-missing = Ran without { $tools }
# The zone check of a change. $result is its result.
bots-room-proof-zone = Zone: { $result }
# The protected files a change touches. $files is a list of paths.
bots-room-proof-protected = Protected: { $files }
# The size of a change. $files and $lines are numbers.
bots-room-proof-scope = { $files } files, { $lines } lines
# The review of a change. $model is the model's name, $verdict is its verdict, $rounds is a number.
bots-room-proof-review = { $rounds ->
    [one] Review by { $model }: { $verdict } after 1 round
   *[other] Review by { $model }: { $verdict } after { $rounds } rounds
}
# The findings of the review. $must and $should are numbers.
bots-room-proof-findings = { $must } must fix, { $should } should fix
# The writer of a change. $tool, $model and $effort name it.
bots-room-proof-writer = Written by { $model } in { $tool } at { $effort }
# What the work cost. $units and $tokens are numbers.
bots-room-proof-cost = { $units } units, { $tokens } tokens
# The start of the sha of the spec the change was built from. $sha is a short hash.
bots-room-proof-spec = Spec { $sha }
# A result: it passed.
bots-room-result-pass = passed
# A result: it failed.
bots-room-result-fail = failed
# A result: it was left out.
bots-room-result-skip = skipped
# A result: it ran out of time.
bots-room-result-timeout = timed out
# A result nothing here knows.
bots-room-result-other = unknown
# A review verdict: nothing to change.
bots-room-verdict-approve = approved
# A review verdict: changes are needed.
bots-room-verdict-changes = changes needed
# A review verdict nothing here knows.
bots-room-verdict-other = unknown
