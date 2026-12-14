### The work list of the Bots board: every item by state, its row, its filters and its buttons.

## The list

# Heading of the work list in the Bots board.
bots-work-title = Work
# Shown in the work list when no item matches the filters.
bots-work-none = No work matches.
# Shown in the work list when the bots have no item at all.
bots-work-nothing = No work yet. A bot proposes work, or an issue that carries the queued label becomes an item.

## The top line

# Top line of the work list: how many items wait for you.
bots-work-top-waiting = { $count } waiting for you
# Top line of the work list: how many items are blocked.
bots-work-top-blocked = { $count } blocked
# Top line of the work list: how many items a bot is working on now.
bots-work-top-running = { $count } running
# Top line of the work list: how many items a bot proposed that you have not decided.
bots-work-top-proposed = { $count } proposed

## The states

# The state of an item that needs your answer. Heading of its group.
bots-work-state-waiting = Waiting for You
# The state of an item that cannot go on without help. Heading of its group.
bots-work-state-blocked = Blocked
# The state of an item whose change is being reviewed. Heading of its group.
bots-work-state-review = Review
# The state of an item a bot is building. Heading of its group.
bots-work-state-building = Building
# The state of an item a bot is planning. Heading of its group.
bots-work-state-planning = Planning
# The state of an item that waits for a bot. Heading of its group.
bots-work-state-queued = Queued
# The state of an item that is paused for a while. Heading of its group.
bots-work-state-parked = Parked
# The state of an item a bot proposed that you have not decided. Heading of its group.
bots-work-state-proposed = Proposed
# Heading of the group of items finished or closed in the last 7 days.
bots-work-state-finished = Done and Closed
# The state of an item that is finished.
bots-work-state-done = Done
# The state of an item that was closed without being done.
bots-work-state-closed = Closed

## A row

# A row's issue. $number is the issue's number.
bots-work-issue = #{ $number }
# A row's state and how long it has been in it. $state is the state's name and $age is a short time such as 3h.
bots-work-in-state = { $state } for { $age }
# A row's tasks: how many are done out of how many. $done and $total are numbers.
bots-work-tasks = { $done }/{ $total }
# Beside a row whose running step was stopped by you and will not restart by itself.
bots-work-held = Held
# Heading of the box that holds a title a bot wrote.
bots-work-by-agent = Proposed by an agent

## The filters

# Filter button: show every project.
bots-work-filter-projects = All Projects
# Filter button: show one project. $name is the project's name.
bots-work-filter-project = Project: { $name }
# Filter button: show every state.
bots-work-filter-states = All States
# Filter button: show one state. $name is the state's name.
bots-work-filter-state = State: { $name }
# Filter button: show every bot.
bots-work-filter-bots = All Bots
# Filter button: show one bot. $name is the bot's name.
bots-work-filter-bot = Bot: { $name }

## The buttons

# Button on a row or in a room: say yes to a proposed item.
bots-work-approve = Approve
# Button on a row or in a room: say no to an item and close it.
bots-work-reject = Reject
# Button on a row or in a room: pause an item.
bots-work-park = Park
# Button on a row or in a room: let an item that was stopped, parked or blocked go on.
bots-work-retry = Retry
# Button on a row or in a room: end the step a bot is running now.
bots-work-stop = Stop
# Button on a row of an item that waits for you to approve its plan.
bots-work-open-plan = Open Plan
# Tip of a row: it opens the item's room.
bots-work-open-tip = Open the room of this item

## Sidebar and Details Panel

# Placeholder of the search box at the top of the Bots Sidebar.
bots-work-search = Search bots
# Sidebar line when the search matches no bot.
bots-work-no-match = No matching bots
# Sidebar heading over the user's own bots (the Assistant and others).
bots-work-personal = Personal Bots
# Sidebar heading over the bots that work on a project.
bots-work-projects = Project Bots
# Details Panel heading over the project a selected bot works on.
bots-work-project = Project
# Tip of the header button that reads the bots again.
bots-work-refresh = Refresh Bots
# Shown when the selected bot was removed since the list was read.
bots-work-missing = This bot is no longer installed.
