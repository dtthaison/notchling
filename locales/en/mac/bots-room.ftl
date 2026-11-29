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
