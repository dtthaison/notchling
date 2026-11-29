### The Inbox cards of the maintainer bots: a plan to approve, and the changes an agent asks to make to work items and outputs. The maintainer reviews every change to this file, in every language.

## Buttons

# Button of a plan card: approve the plan.
consent-work-approve-plan = Approve
# Button of a plan card: send the plan back with a note to change.
consent-work-edit-plan = Edit…
# Button of a plan card: reject the plan and close the item.
consent-work-reject-plan = Reject

## The plan card

# First line of a plan card when it touches files outside the zone. $count is how many files and $paths is a list.
consent-work-plan-protected = { $count ->
    [one] It touches 1 protected file: { $paths }
   *[other] It touches { $count } protected files: { $paths }
}
# First line of a plan card when it touches protected files and the files are not listed.
consent-work-plan-protected-unknown = It touches protected files
# Line of a plan card: the files the plan changes. $count is how many and $paths is a list.
consent-work-plan-changes = { $count ->
    [one] Changes 1 file: { $paths }
   *[other] Changes { $count } files: { $paths }
}
# Line of a plan card: the files the plan adds. $count is how many and $paths is a list.
consent-work-plan-adds = { $count ->
    [one] Adds 1 file: { $paths }
   *[other] Adds { $count } files: { $paths }
}
# Line of a plan card: the size and kind of the work. $size is S, M or L and $kind is bug, feature, docs or chore.
consent-work-plan-size = Size { $size }, kind { $kind }
# Line of a plan card: the issue the plan answers. $number is the issue's number.
consent-work-plan-issue = For issue #{ $number }
# Line of a plan card: the plan splits the work. $count is how many parts.
consent-work-plan-split = The plan splits the work into { $count } parts
# Line of a plan card: the issue was written by someone who is not the maintainer.
consent-work-plan-outside = The issue was written by someone else
# After a list of files that is cut. $count is how many are not listed.
consent-work-plan-more = and { $count } more
# Heading of the lines that hold the plan's goal.
consent-work-plan-goal = Goal
# Heading of the lines that say when the plan is done.
consent-work-plan-done-when = Done when
# Heading of the line that says how to check the work.
consent-work-plan-agent-path = How it is checked
# Heading of the lines that say what the plan leaves out.
consent-work-plan-out-of-scope = Left out
# Heading of the parts of a split plan.
consent-work-plan-parts = Parts

## Changes an agent asks for

# What a card asks: approve a proposed item. $project is the project's name.
consent-work-approve = Approves a proposed item in the project { $project }
# What a card asks: reject an item. $project is the project's name.
consent-work-reject = Rejects an item in the project { $project } and closes it
# What a card asks: let an item go on. $project is the project's name.
consent-work-retry = Lets an item in the project { $project } go on
# What a card asks: change an item's priority. $project is the project's name, $from and $to are priorities.
consent-work-priority = Changes the priority of an item in the project { $project } from { $from } to { $to }
# What a card asks: change an item's priority, with no old value. $project is the project's name and $to is the priority.
consent-work-priority-to = Sets the priority of an item in the project { $project } to { $to }
# What a card asks: add a note that steers a bot. $project is the project's name and $target is next or a bot's name.
consent-work-steer = Adds a note for { $target } to an item in the project { $project }
# What a card asks: remove an output. $project is the project's name.
consent-work-output-remove = Removes an output of the project { $project }
# The kind and size of the output a card removes. $kind is the kind and $count is the size in kilobytes.
consent-work-output-detail = A { $kind } file of { $count } KB
# Heading of the box that holds an item's title.
consent-work-title-label = The item
# Heading of the box that holds the note an agent wants to add.
consent-work-note-label = The note
# Heading of the box that holds the name of an output.
consent-work-output-label = The output
