### The Inbox card that asks you to allow bots for a project. The maintainer reviews every change to this file, in every language.

## What the request does

# What a bot request does: set up the bots of a template. $template is the template's name; $count is how many bots it sets up.
consent-bots-install = { $count ->
    [one] Sets up { $count } bot from the { $template } template
   *[other] Sets up { $count } bots from the { $template } template
}

## What the bots may do

# Names the project the bots would work on. $project is the project's name.
consent-bots-project = For the project { $project }
# What the bots may do for the next days. $tools and $commands are lists of names; $days is how many days it lasts.
consent-bots-grant = They may use { $tools } and run { $commands }. This lasts { $days } days.
# The same, for bots that run no commands. $tools is a list of names; $days is how many days it lasts.
consent-bots-grant-read = They may use { $tools }. This lasts { $days } days.
# The same, for bots that use no tools and run no commands. $days is how many days it lasts.
consent-bots-grant-none = They use no tools and run no commands. This lasts { $days } days.
# The schedule the first bot would run on. $schedule is a cron expression and $zone is the time zone it is read in.
consent-bots-schedule = Runs on the schedule { $schedule } in the time zone { $zone }

## What a repository request does

# What a repository request does: names the GitHub repository the reviewer reads for a project. $repo is owner/name.
consent-bots-repository = Sets the project's GitHub repository to { $repo }
# The folder of the project on this Mac. $root is an absolute path.
consent-bots-root = Its folder on this Mac is { $root }

## What a work item request does

# What a request does: let the bots start a work item. $project is the project's name.
consent-bots-work-approve = Lets the bots start a work item in { $project }
# What a request does: close a work item. $project is the project's name.
consent-bots-work-reject = Closes a work item in { $project }
# What a request does: bring a stopped, parked or blocked work item back. $project is the project's name.
consent-bots-work-retry = Brings a work item in { $project } back to work
# What a request does: raise the priority of a work item. $project is the project's name.
consent-bots-work-priority = Raises the priority of a work item in { $project }
# What a request does: add a note that steers the bots on a work item. $project is the project's name.
consent-bots-work-steer = Adds a note that steers the bots on a work item in { $project }

## What a plan request does

# What a request does: shows the plan the Planner made for a GitHub issue. $project is the project's name; $issue is the issue number.
consent-bots-plan = A plan for issue #{ $issue } in { $project }

## What a Builder request does

# What a request does: grant or renew permission for a Builder to work. $project is the project's name; $days is how many days the permission lasts.
consent-bots-build-grant = Allow the Builder to work in { $project } for { $days } days
# What a request does: give a bot its permissions again after they ran out or before they do, with the same tools as when it was added. $bot is the bot's short name, like verifier; $project is the project's name. The permission lasts 14 days.
consent-bots-renew = Renew the bot { $bot } in { $project } for 14 days
# What a request does: change the work a node is marked to take.
consent-bots-mark = Change what work this machine can take
# What a request does: change whether small plans can skip approval. $project is the project's name.
consent-bots-shortcut = Change whether small plans in { $project } need approval
# What a request does: let small plans of the maintainer's own issues in the merge zone skip approval. $project is the project's name.
consent-bots-shortcut-on = Let small plans in { $project } skip approval when they stay in the merge zone
# What a request does: ask for approval of every plan again. $project is the project's name.
consent-bots-shortcut-off = Ask for approval of every plan in { $project }
# What a request does: run the Builder on past issues in shadow mode.
consent-bots-replay = Replay the Builder on past issues without publishing
# What a request does: an agent sends a message to your personal bot, which answers it as one of its turns. $bot is the bot's name, $text the start of the message.
consent-bots-say = Send { $bot } this message: { $text }
# What a request does: an agent asks your personal bot to remember a note. $bot is the bot's name, $text the note.
consent-bots-remember = Let { $bot } remember: { $text }
# What a request does: an agent asks to remove the record of a personal bot whose state can no longer be read; its folder is kept. $bot is the bot's name.
consent-bots-remove = Remove the broken record of { $bot }
# What a request does: an agent asks to add a skill (a text that says how to do one kind of task) to your personal bot. $bot is the bot's name, $text the skill's full text.
consent-bots-skill = Give { $bot } this skill. A skill says how, never what it may do: { $text }
# What a request does: an agent asks to change your personal bot's soul (its name, voice and manner; never what it may do). $bot is the bot's name, $text the changed fields and the line saying it grants nothing.
consent-bots-soul = Change how { $bot } talks: { $text }
# Heading of a skill card on the Mac, drawn above the skill's text, which sits inside a rule. $bot is the bot's name.
consent-bots-skill-head = Give { $bot } this skill. A skill says how, never what it may do:
# Heading of a soul card on the Mac, drawn above the changes, which sit inside a rule. $bot is the bot's name.
consent-bots-soul-head = Change how { $bot } talks:
# Line under a long skill or soul text on a card while it is cut. $count is how many lines are not shown.
consent-bots-hidden = { $count ->
    [one] 1 line not shown
   *[other] { $count } lines not shown
}
# Button beside that line that shows the whole text. Allow stays off until it is clicked.
consent-bots-show-all = Show All
# Line on a skill or soul card this version of Notchling cannot draw; Allow stays off.
consent-bots-unreadable = This card can't be shown here. Update Notchling to answer it.
# What a request does: an agent asks to set up the built-in Assistant, with no grants and no triggers. $bot is the bot's name, $text what is set up.
consent-bots-personal = Set up { $bot }: { $text }
# On a skill card, first: the files of the skill folder that are not copied (scripts, links, other files). $names is the list of file names.
consent-bots-skill-left-out = Left out, not copied: { $names }
# On a skill card: the fingerprint of the exact text that Allow installs. $sha is a SHA-256 in hex.
consent-bots-skill-sha = SHA-256 of what Allow installs: { $sha }
# On a skill card: a file of the skill, followed by its text indented. $name is the file name.
consent-bots-skill-file = File { $name }:
# On a skill card when the bot already has a skill of that name: what follows is the change, line by line. $name is the skill's name, $bot the bot's name.
consent-bots-skill-replaces = This replaces the skill { $name } that { $bot } has now. The changes:
# On a soul card, after the changed fields: the line saying a soul change grants nothing.
consent-bots-soul-grants-nothing = This changes how the bot talks. It does not change what it may do.
# On a soul card: one changed field of the soul. $field is the field's name (like voice or tone), $old the value now, $new the proposed one.
consent-bots-soul-field = { $field }: { $old } → { $new }
# On a soul card: the soul's text (its rules and manner) changes; the line-by-line changes follow.
consent-bots-soul-body = The text changes:
# On a soul card that goes back to an older version. $version is the version number.
consent-bots-soul-back = Go back to version { $version }.
# On a soul card: the version the change was made from; Allow is refused if the soul changed since. $version is the version number.
consent-bots-soul-base = Made from version { $version }.
# On a setup card: what is set up.
consent-bots-personal-what = the built-in Assistant, with no grants and no triggers
# What a request does: an agent asks to delete one skill of your personal bot. $bot is the bot's name, $text the skill's name.
consent-bots-skill-remove = Remove this skill from { $bot }: { $text }
# What a request does: an agent asks to turn on a routine of your personal bot. $bot is the bot's name, $text the routine's id.
consent-bots-routine-on = Turn on this routine of { $bot }: { $text }
# What a request does: an agent asks your personal bot to forget an episode and the chat it came from. $bot is the bot's name, $text the episode's title.
consent-bots-forget-episode = Make { $bot } forget this: { $text }
# What a request does: an agent asks to let your personal bot use one Vault entry through one connector. Allow is on the Mac only. $bot is the bot's name, $text the entry, connector and end date.
consent-bots-secret-share = Let { $bot } use this secret: { $text }
# A tick on a secret share card. Ticked, the bot may use the secret only in chats you start, not in routines or reminders.
consent-bots-secret-owner-only = Only in my own chats
# What a request does: an agent asks your personal bot to forget every memory, episode and note that mentions a topic. $bot is the bot's name, $text the topic.
consent-bots-forget-about = Make { $bot } forget everything about: { $text }
# What a request does: an agent asks your personal bot to forget all its memories, episodes and notes. Its soul and grants stay. $bot is the bot's name.
consent-bots-forget-all = Make { $bot } forget everything. Its soul and grants stay.
# What a request does: a bot run that read outside text asks to keep a note for the conversation. $bot is the bot's name, $text the note.
consent-bots-notes = Keep this note for { $bot }'s conversation. It came from a run that read outside text: { $text }
# What a request does: an agent asks to delete a picture, clip, sound or file your personal bot keeps. $bot is the bot's name, $text the item's name.
consent-bots-media-remove = Delete this item from { $bot }: { $text }
# What a request does: an agent asks to publish a page your personal bot made. $bot is the bot's name, $text shows the page's title and first words, where it goes and who can see it there.
consent-bots-page-publish = Publish a page of { $bot }: { $text }
# What a request does: an agent asks to pin or unpin an item your personal bot keeps. A pinned item is never cleared out to make room; an unpinned one can be. $bot is the bot's name, $text says pin or unpin and the item's name.
consent-bots-media-pin = Change what { $bot } keeps: { $text }
# What a request does: an agent asks to run a personal bot on another machine of the cluster, in the same organization. Its runs happen there and what it makes comes back to this Mac. $bot is the bot's name, $text names the machine.
consent-bots-machine-pin = Run { $bot } on: { $text }
# What a request does: an agent asks to change how the Verifier works in a project: whether it posts on GitHub, where it reproduces bugs, auto-queue, its daily caps and trusted reporters. $project is the project, $text lists each changed setting as name=value.
consent-bots-verify-settings = Change the Verifier of { $project }: { $text }
# What a request does: an agent asks to change how the Reviewer works in a project: whether it posts its reviews on GitHub, how often it looks for new pull request heads, and which file holds the project's rules. $project is the project, $text lists each changed setting as name=value.
consent-bots-review-settings = Change the Reviewer of { $project }: { $text }
# What a request does: an agent asks to turn on Work Status in a project. The bot then moves an issue to In progress when a branch for it appears and to In review when a pull request that closes it opens, with no comment. $project is the project.
consent-bots-work-status = Turn on Work Status for { $project }: move issues to In progress and In review on GitHub.
# What a request does: an agent asks to turn on a bot for a GitHub repository. $bot is the bot's name (Reviewer or Verifier), $project is the project and $repo is the repository as owner/name.
consent-bots-enable = Turn on the { $bot } of { $project } for { $repo }.
# What a request does: an agent asks to turn off a bot for a GitHub repository. $bot is the bot's name (Reviewer or Verifier), $project is the project and $repo is the repository as owner/name.
consent-bots-disable = Turn off the { $bot } of { $project } for { $repo }.
# What a request does: an agent asks to change when or how far the bots of a project run: add, turn on, turn off or remove a trigger, change a bot's level, or post as the GitHub App in a live publish probe. More runs cost tokens and GitHub actions. $project is the project, $text lists each change as bot: old → new.
consent-bots-bot-settings = Change the bots of { $project }: { $text }
# What a request does: an agent asks to run the live publish probe. As the Notchling GitHub App it labels the issue and removes the label, writes and edits a comment on it, creates a child issue, pushes a branch, opens a draft pull request and marks it ready. $issue is the issue number, $project the project and $repo the repository as owner/name.
consent-bots-publish-probe-live = Post as the GitHub App on issue #{ $issue } of { $project } in { $repo }: label it and remove the label, write and edit a comment, create a child issue, push a branch, open a draft pull request and mark it ready.
# Inbox title of a request to forget a topic. $who is the agent asking.
consent-bots-title-forget-about = { $who } asks your bot to forget a topic
# Inbox title of a request to forget everything. $who is the agent asking.
consent-bots-title-forget-all = { $who } asks your bot to forget everything
# Inbox title of a request to keep a conversation note from a run that read outside text. $who is the agent asking.
consent-bots-title-notes = { $who } asks your bot to keep a note from outside text
# Inbox title of a request to delete a picture, clip, sound or file a personal bot keeps. $who is the agent asking.
consent-bots-title-media-remove = { $who } asks to delete an item your bot keeps
# Inbox title of a request to pin or unpin an item a personal bot keeps. $who is the agent asking.
consent-bots-title-media-pin = { $who } asks to pin or unpin an item your bot keeps
# Inbox title of a request to run a personal bot on another machine of the cluster. $who is the agent asking.
consent-bots-title-machine-pin = { $who } asks to run your bot on another machine
# Inbox title of a request to change when or how far the bots of a project run. $who is the agent asking.
consent-bots-title-bot-settings = { $who } asks to change your bots
