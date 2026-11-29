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
