### The page of the personal Assistant in the Bots board: its conversation, soul, memory, skills and journal.

## The page

# Title of the page and of its row in the Sidebar.
bots-assistant-title = Assistant
# Shown while the first read of the page has not come back.
bots-assistant-loading = Reading the Assistant…
# Shown when the page could not be read. $reason says why.
bots-assistant-error = The Assistant could not be read: { $reason }
# Shown when no Assistant is set up yet.
bots-assistant-none = No Assistant is set up. Set Up makes one with a default soul you can change.
# Button that sets up the Assistant.
bots-assistant-install = Set Up
# Heading over bots whose home failed its checks.
bots-assistant-broken = Bots that could not be read
# Line of one broken bot. $bot is its name, $reason what failed.
bots-assistant-broken-line = { $bot }: { $reason }
# Button that removes a broken bot.
bots-assistant-remove = Remove
# Heading over problems found while reading the bots.
bots-assistant-problems = Problems

## Status and controls

# Status words beside the dot.
bots-assistant-status-on = On
bots-assistant-status-paused = Paused
# Line under the name. $version is the soul's version number.
bots-assistant-soul-version = Soul version { $version }
# Buttons that pause, resume and stop the Assistant.
bots-assistant-pause = Pause
bots-assistant-resume = Resume
bots-assistant-stop = Stop
# Tooltip of Stop.
bots-assistant-stop-tip = Stops the turn that is running now

## Tabs

bots-assistant-tab-conversation = Conversation
bots-assistant-tab-soul = Soul
bots-assistant-tab-memory = Memory
bots-assistant-tab-skills = Skills
bots-assistant-tab-journal = Journal
# The Assistant page tab that lists the pictures, clips, sounds and files the bot keeps.
bots-assistant-tab-media = Media
# Shown in the Media tab when the bot keeps nothing yet.
bots-assistant-media-empty = No pictures, clips or files yet.
# The storage line in the Media tab. $used and $max are sizes, like 12.0 MB and 5.0 GB.
bots-assistant-media-storage = { $used } of { $max } used
# Button: keep a media item past 30 days and the storage cap.
bots-assistant-media-pin = Pin
# Button: let a pinned media item go again.
bots-assistant-media-unpin = Unpin
# Button: delete a media item.
bots-assistant-media-remove = Delete
# Meta line on a private media item: agents can't read it.
bots-assistant-media-private-label = Private

## Conversation

# Shown when the Assistant has no turns yet.
bots-assistant-turns-empty = No messages yet.
# Placeholder of the box that sends the Assistant a message.
bots-assistant-say-placeholder = Message your Assistant
# Button that sends the message.
bots-assistant-say = Send
# Label on a message an agent sent.
bots-assistant-by-agent = From an agent
# Button that starts a new conversation with the Assistant.
bots-assistant-new-chat = New Chat
# Tooltip of New Chat.
bots-assistant-new-chat-tip = Your next message starts a new conversation
# Line above the first message of the current conversation.
bots-assistant-new-conversation = New conversation
# Line on a message whose session was lost or changed and was started again from this conversation.
bots-assistant-rebuilt = Started a new session. Results of earlier tool calls did not carry over.
# Line on a message whose session was near its context limit and was started again from this conversation.
bots-assistant-renewed = The session was nearly full, so a new one started from this conversation.
# Line on a message another brain answered. $from is the tool and account that hit its limit; $time is when it resets.
bots-assistant-moved = { $from } hit its limit until { $time }. Another brain took over.
# Line on the first message after a limit reset. $brain is the tool and account.
bots-assistant-back = The limit has reset. Back on { $brain }.
# A brain's name in those lines: $tool is the tool, such as Claude Code; $account is the account it runs on.
bots-assistant-brain = { $tool } ({ $account })
# Why a message to a bot was refused: every brain it may use is at its usage limit.
bots-assistant-brain-held = Every brain this bot may use is at its limit.
# Why a message to a bot was refused: this chat read private text, so only Claude Code may answer in it, and Claude Code is at its usage limit. $time is when the limit resets, such as "3:00 PM" or "Tue 3:00 PM". "New Chat" is the name of a button. Claude Code is a product name.
bots-assistant-brain-held-private = This chat read private text, so only Claude Code can answer here, and it's at its limit until { $time }. Try again then, or start a New Chat.
# Why a message to a bot was refused: no tool is turned on for it in the Delegation settings.
bots-assistant-no-brain = This bot has no brain on in Delegation.
# Why a message to a bot was refused: Notchling could not read the bot's brains from Delegation in time.
bots-assistant-brain-unavailable = Couldn't reach the bot's brains. Try again.
# Why a message to a bot was not answered: the chat had read text from outside (a mail, a web page), and Notchling could not write down that fact, which it needs to limit what the bot may do.
bots-assistant-guard-unsaved = Couldn't note that this chat read outside text, so the bot didn't start. Check your free disk space, then try again.
# Why a message to a bot was not answered: Notchling could not write the bot's own Claude Code settings (.claude/settings.json in the bot's folder), which hold the check that limits what web pages the bot may open. Keep the file name as it is.
bots-assistant-guard-unset = Couldn't set up this bot's web check, so it didn't start. Check your free disk space and the bot's .claude/settings.json, then try again.
# Why a message to a bot was not answered: the chat had read private text (a mail, for example), and the only brains left for the bot (Codex or Antigravity) can open web pages without Notchling's check. "New Chat" is the button's name. Claude Code is a product name.
bots-assistant-guard-no-tool = This chat read private text, and the bot's brain can open web pages Notchling can't check. Give the bot a Claude Code brain, or start a New Chat.
# What a bot is told when it asked for text from outside (a mail, a web page) and Notchling could not write down that it read it, so the text was kept back.
bots-assistant-guard-text-withheld = Couldn't note that this run read outside text, so the text was kept back.
# What a bot is told when it calls a Notchling command that isn't open to bots, such as reading the user's other sessions.
bots-assistant-run-op-refused = A bot can't use this command.
# Words for a turn's state, beside its dot.
bots-assistant-turn-running = Running
bots-assistant-turn-answered = Answered
bots-assistant-turn-refused = Refused
bots-assistant-turn-interrupted = Interrupted
bots-assistant-turn-parked = Parked
bots-assistant-turn-failed = Failed

## Soul

# Heading over the soul's text.
bots-assistant-soul = SOUL.md
# Buttons that save the edited soul and put the saved text back.
bots-assistant-soul-save = Save
bots-assistant-soul-reset = Reset
# Fixed line under the soul editor.
bots-assistant-soul-note = This changes how the bot talks. It does not change what it may do.
# Heading over the soul's versions.
bots-assistant-history = History
# Line of one version. $version is its number, $by who allowed it, $at when.
bots-assistant-history-line = Version { $version } · { $by } · { $at }
# Label on the version in use.
bots-assistant-history-current = In use
# Button that goes back to a version.
bots-assistant-revert = Revert
# Shown when no version is kept.
bots-assistant-history-empty = No versions yet.

## Memory

# Headings of the two memory files.
bots-assistant-core-user = USER.md
bots-assistant-core-memory = MEMORY.md
# Line beside a gauge. $percent is how full the file is.
bots-assistant-fill = { $percent }% full
# Heading over facts the bot wants to keep and waits for you to approve.
bots-assistant-staged = Waiting for you
# Buttons on a staged fact.
bots-assistant-approve = Approve
bots-assistant-drop = Drop
# Button that forgets a kept fact.
bots-assistant-forget = Forget
# Button that undoes the last memory change.
bots-assistant-undo = Undo
# Shown after a memory change, beside Undo.
bots-assistant-changed = Memory changed.
# Heading over lines in the memory files that Notchling did not write.
bots-assistant-foreign = Lines Notchling did not write
# Button that clears those lines.
bots-assistant-clear = Clear
# Button under a long fact that shows all of it.
bots-assistant-more = Show More
# Button under an opened fact that folds it again.
bots-assistant-less = Show Less
# Shown when a memory file has nothing in it.
bots-assistant-memory-empty = Nothing kept yet.

## Skills

# Shown when the Assistant has no skills.
bots-assistant-skills-empty = No skills yet. An agent can ask to give your bot a skill, and you answer on a card in the Inbox.
# Buttons that turn a skill on or off and remove it.
bots-assistant-skill-on = Turn On
bots-assistant-skill-off = Turn Off
bots-assistant-skill-remove = Remove
# Line on a skill whose source folder changed after it was copied.
bots-assistant-skill-changed = The original changed. The copy here did not.
# Button that opens a folder picker to give the Assistant a skill.
bots-assistant-skill-add = Add Skill…
# Prompt of the folder picker for a skill.
bots-assistant-skill-pick = Add Skill
# Line under a skill. $source is where it came from.
bots-assistant-skill-source = From { $source }
# Heading over a picked skill before it is added, with its text below.
bots-assistant-skill-confirm-add = Add this skill?
# Heading over a picked skill that has the name of one the bot has. $name is the skill. The changes are listed below.
bots-assistant-skill-confirm-replace = Replace { $name } with this copy?
# A warning about a picked skill. $text is the warning.
bots-assistant-skill-warning = Warning: { $text }
# Buttons under a picked skill: add it as shown, or not.
bots-assistant-skill-install = Add
bots-assistant-skill-cancel = Cancel
# Line when the picked folder could not be shown as a skill.
bots-assistant-skill-preview-failed = That folder could not be shown as a skill.
# Button under a long picked skill that shows all of its text.
bots-assistant-skill-show-all = Show All
# Line beside Add while a long picked skill is cut. $count is how many lines are not shown.
bots-assistant-skill-hidden = { $count ->
    [one] 1 line not shown
   *[other] { $count } lines not shown
}
# Line in the Journal while the steps of a picked day load.
bots-assistant-journal-loading = Loading…

## Journal

# Shown when the journal has nothing for the day shown.
bots-assistant-journal-empty = Nothing in the journal for this day.
# Heading over the journal when it shows today.
bots-assistant-journal-today = Today
# Buttons that show the day before and the day after.
bots-assistant-journal-older = Older
bots-assistant-journal-newer = Newer
# Line beside the day buttons. $day is the day shown, $count how many days are kept.
bots-assistant-journal-days = { $count ->
    [one] { $day } · 1 day kept
   *[other] { $day } · { $count } days kept
}

# Refusals when an agent or the owner adds or cancels a reminder. $count is how many may wait.
bots-assistant-reminder-not-found = No pending reminder has that id.
bots-assistant-reminder-past = A reminder's time must be in the future.
bots-assistant-reminder-too-far = A reminder is at most a year ahead.
bots-assistant-reminder-full = { $count ->
    [one] This bot has 1 reminder waiting. Cancel it first.
   *[other] This bot has { $count } reminders waiting. Cancel one first.
}
# Inbox notice when a reminder is due. $bot is the bot's name.
bots-assistant-reminder-title = Reminder from { $bot }
# Inbox notice when a routine ends. $bot is the bot's name, $routine the routine's id.
bots-assistant-routine-title = { $bot }: { $routine }
# Added under a routine's reply when its checks still failed after the retries.
bots-assistant-routine-issues = This reply still fails its checks:
# Inbox notice when a routine ended without a reply.
bots-assistant-routine-empty = This routine ended without a reply.
# Inbox notice when a routine could not start its brain; it tries again at the next minute. The reason follows on the next line.
bots-assistant-routine-retry = This routine could not start and tries again in a minute.
# Inbox notice when a routine's brain hit its usage limit; it runs again on another brain or after the reset.
bots-assistant-routine-limit = This routine hit a usage limit and runs again on another brain or after the reset.
# Inbox notice when a routine's brain ran past its deadline and was stopped; nothing is kept from it.
bots-assistant-routine-timed-out = This routine took too long and was stopped. Nothing from it was kept.
# Added under a routine's reply when its brain's record could not be read, so Notchling could not check which pages it read.
bots-assistant-routine-unchecked = Notchling could not check which pages this run read, so its links were not checked and it is remembered as possibly from the web.
# Lines under a routine's reply that still fails its checks. $words and $items are counts, $max the most allowed, $text a placeholder, $url a link.
bots-assistant-check-empty = The brief is empty.
bots-assistant-check-too-long = The brief has { $words } words; the most is { $max }.
bots-assistant-check-too-many = The brief has { $items } items; the most is { $max }.
bots-assistant-check-placeholder = A placeholder is left in: { $text }
bots-assistant-check-unread = This link was not read in the run: { $url }
bots-assistant-check-bad-link = This link is not https: { $url }
# Once-a-day Inbox notice. $bot is the bot's name.
bots-assistant-digest-title = { $bot } today
# Lines of the day's notice. $count is how many.
bots-assistant-digest-routines = { $count ->
    [one] 1 routine ran
   *[other] { $count } routines ran
}
bots-assistant-digest-dropped = { $count ->
    [one] 1 routine was skipped while the Mac slept
   *[other] { $count } routines were skipped while the Mac slept
}
bots-assistant-digest-reminders = { $count ->
    [one] 1 reminder
   *[other] { $count } reminders
}
bots-assistant-digest-remembered = { $count ->
    [one] Remembered 1 thing
   *[other] Remembered { $count } things
}

# A label on a picture, clip or sound a generator made. Shown on media tiles, pages and action cards.
bots-assistant-media-ai-generated = AI-generated
# The kind of a media item, shown on its tile and in the Media tab.
bots-assistant-media-kind-image = Picture
# The kind of a media item: a sound or voice clip.
bots-assistant-media-kind-audio = Sound
# The kind of a media item: a video clip.
bots-assistant-media-kind-video = Video
# The kind of a media item: any other file, like a PDF.
bots-assistant-media-kind-file = File
# Refused when a message names more media items than it may carry. $count is the most it takes.
bots-assistant-media-too-many = A message takes at most { $count } media items.
# Usage error when the media list is not a list of media ids.
bots-assistant-media-ids = media is a list of media ids
# Usage error when the kind filter is unknown.
bots-assistant-media-kind-usage = kind is image, audio, video or file
# Refused when a bot already keeps as many pages as it may. $count is the most it keeps.
bots-assistant-pages-full = This bot keeps { $count } pages already. Remove one first.

# Refused when the bot's pages already hold as much media as they may. $mb is that amount in megabytes, like 256.
bots-assistant-pages-hold-full = Pages may hold at most { $mb } MB of media. Remove a page first.

# Names a page on the card that asks to delete it. $title is the page's title.
bots-assistant-page-named = Page: { $title }
# The line under a local page's title. $bot is the bot's title, like Assistant.
bots-assistant-page-made-by = Made by { $bot }
# The bot refused to give an agent a private media item; the owner can fetch it.
bots-assistant-media-private = This item is private. Open it in Notchling.
# Error when a personal bot's recall index has no room left.
bots-assistant-recall-full = This bot's recall index is full.
# Error when one bot run used all the memory searches it may make.
bots-assistant-recall-cap = This run used all its memory searches.

## Actions

# Tab of the Assistant page that lists what the Assistant wants to send, delete or spend, and its drafts.
bots-assistant-tab-actions = Actions
# Shown on the Actions tab when nothing waits for an answer.
bots-assistant-actions-empty = Nothing waits for you.
# Section title above the standing grants on the Actions tab.
bots-assistant-actions-grants = Standing Grants
# Button: send this one action now.
bots-assistant-action-allow-once = Allow Once
# Button: allow this kind of action to this target for the rest of this chat (one day).
bots-assistant-action-allow-chat = Allow in This Chat
# Button: allow this kind of action to targets like this one for 7 days, without asking.
bots-assistant-action-always = Always for This Target
# Button: put the action's text in the box below to change it.
bots-assistant-action-edit = Change Text
# Button: save the changed text of an action.
bots-assistant-action-save = Save Text
# Button: refuse this action.
bots-assistant-action-deny = Deny
# Button: end a standing grant now.
bots-assistant-action-revoke = Revoke
# Inbox row title when the Assistant asks before it sends, deletes or spends. $bot is its name, $tool the tool it wants to use.
bots-assistant-action-notice-title = { $bot } asks before { $tool }
# Inbox row detail for a waiting action card.
bots-assistant-action-notice-detail = Open the Actions tab of the Assistant to allow, change or deny it.
# Inbox button that opens the Actions tab of the Assistant page.
bots-assistant-action-notice-open = Open Actions
# Headline of a card that sends something (a mail, a post).
bots-assistant-action-class-send = Send
# Headline of a card that deletes something.
bots-assistant-action-class-destroy = Delete
# Headline of a card that costs money.
bots-assistant-action-class-spend = Spend
# Headline of a card that makes a draft.
bots-assistant-action-class-draft = Draft
# Headline of any other card.
bots-assistant-action-class-other = Action
# State of a card: the owner hasn't answered yet.
bots-assistant-action-waiting = Waits for you
# State of a draft made in the bot's first week, when it only drafts.
bots-assistant-action-draft-shadow = Draft: first week, drafts only
# State of a draft whose card nobody answered in a day.
bots-assistant-action-draft-timed-out = Draft: the card timed out
# State of a draft from a routine or an agent, when nobody was watching.
bots-assistant-action-draft-unwatched = Draft: nobody was watching
# Pill: the run read outside text, such as a web page or a mail.
bots-assistant-action-tainted = Read outside text
# Pill: the run read private data.
bots-assistant-action-private = Read private data
# Field label of a mail on a card: who it goes to.
bots-assistant-action-mail-to = To
# Field label of a mail on a card: who gets a copy.
bots-assistant-action-mail-cc = Cc
# Field label of a mail on a card: its subject.
bots-assistant-action-mail-subject = Subject
# Label above the short plan the bot wrote before a send.
bots-assistant-action-plan = Plan
# Line on a routine draft: another model checked it. $count is how many issues it found.
bots-assistant-action-judged = { $count ->
    [one] Judge: 1 issue
   *[other] Judge: { $count } issues
}
# Line on a routine draft that no other model checked.
bots-assistant-action-not-judged = Not judged
# Error when an action id names nothing.
bots-assistant-action-error-unknown = There is no such action.
# Error when a card was already answered or sent.
bots-assistant-action-error-not-open = This action was already answered or sent.
# Error when a send, delete or spend comes without a plan.
bots-assistant-action-error-plan = Write a short plan before a send, a delete or a spend.
# Error when Notchling cannot show the payload, so it denies it.
bots-assistant-action-error-unreadable = Notchling can't read this payload, so it is denied.
# Error when the card changed after the owner read it.
bots-assistant-action-error-stale = This card changed since you read it. Read it again.
# Error when an answer comes after the card timed out.
bots-assistant-action-error-expired = This card timed out and stays a draft.
# Error for any other refusal. $code is a short machine code.
bots-assistant-action-error-other = That is not possible: { $code }.
# Error when anyone but the owner in Notchling answers a card.
bots-assistant-action-error-owner = Only the owner answers an action card, in Notchling.
# Inbox row title when a send stopped halfway and nobody knows if it went out. $bot is the bot's name, $tool the tool.
bots-assistant-action-unknown-title = { $bot } may not have sent with { $tool }
# Inbox row detail for a send that stopped halfway.
bots-assistant-action-unknown-detail = Check whether it went out, then retry or leave it in the Actions tab.
# Button on a failed card that tries the send again.
bots-assistant-action-retry = Retry
# A personal bot's row: the bot is pinned to another machine of the cluster and runs there. $machine is the machine's name.
bots-assistant-runs-on = Runs on { $machine }
# A personal bot's row: the bot is pinned to a machine that is offline, so it runs on this Mac for now. $machine is the machine's name.
bots-assistant-runs-here-offline = { $machine } is offline: runs on this Mac
# A personal bot's row: the bot is pinned to a machine that can't take it now (it left the cluster or is no longer marked to run models), so it runs on this Mac. $machine is the machine's name.
bots-assistant-runs-here = Can't run on { $machine }: runs on this Mac
# A personal bot's row: the bot's pinned machine could not start its last turn or routine, so that one ran on this Mac. $machine is the machine's name.
bots-assistant-reach-fell-back = { $machine } couldn't start the last run: it ran on this Mac
# A personal bot's row: files the bot made on another machine could not be saved on this Mac (too large, storage full or not allowed). Files too large or not allowed are deleted on that machine; files that didn't fit stay there for up to a day and are tried again. $machine is the machine's name.
bots-assistant-reach-failed = { $count ->
    [one] 1 file from { $machine } couldn't be saved
   *[other] { $count } files from { $machine } couldn't be saved
}
# A personal bot's row: files the bot made on another machine never came to this Mac and were deleted there after a day. $machine is the machine's name.
bots-assistant-reach-dropped = { $count ->
    [one] 1 file from { $machine } was dropped after a day
   *[other] { $count } files from { $machine } were dropped after a day
}
# A personal bot's row: files the bot made on another machine are still waiting there and will come to this Mac when it answers. $machine is the machine's name.
bots-assistant-reach-owed = Files from { $machine } are still on the way
# Inbox notice title: a personal bot is pinned to another machine of the cluster, that machine refused to run it, so it ran on this Mac instead. $bot is the bot's name, $machine is the machine's name.
bots-assistant-reach-refused-title = { $bot } ran on this Mac: { $machine } refused it
# Inbox notice detail: the pinned machine has Bots turned off.
bots-assistant-reach-refused-bots-off = Bots are off on that machine. Turn Bots on there, or unpin the bot to run it on this Mac.
# Inbox notice detail: the pinned machine doesn't see this Mac as a member of its cluster in the bot's organization.
bots-assistant-reach-refused-not-member = That machine doesn't see this Mac in its cluster for this organization. Check the cluster, or unpin the bot.
# Inbox notice detail: the bot's folder holds a symbolic link, which is never sent to another machine.
bots-assistant-reach-refused-symlink = The bot's folder has a symbolic link, which isn't sent to other machines. Remove the link, or unpin the bot.
# Inbox notice detail: the bot's folder is larger than what is sent to another machine.
bots-assistant-reach-refused-too-big = The bot's folder is too large to send to another machine. Make it smaller, or unpin the bot.
# Inbox notice detail: the chat read private or outside text (a mail, a web page), and the pinned machine runs an older Notchling that can't limit what a bot does after that.
bots-assistant-reach-refused-marks = This chat read private or outside text, and that machine's Notchling is too old to guard it. Update Notchling there, or unpin the bot.

## Replay cases of built-in skills (notchling bot eval)

# Refused when bot eval names a bot with no replay set. $bot is the name given, $known the bots that have one, comma-separated.
bots-assistant-eval-unknown-bot = No replay set for { $bot }. Bots with one: { $known }
# Refused when bot eval names a skill with no replay set. $skill is the name given.
bots-assistant-eval-unknown-skill = No replay set for the skill { $skill }.
# Refused when an agent asks for a live eval run, which would spend real model turns.
bots-assistant-eval-live-user-only = Live runs aren't available yet, and an agent can't start one: they spend model turns.
# Refused when anyone asks for a live eval run: only replays over recorded replies work so far.
bots-assistant-eval-no-live-brain = Live runs aren't available yet. Run without --live to replay the recorded replies.

## Publishing a bot's page

# What the publish card shows, where the page goes first. $place is where it goes, $who who can see it there, $title the page's title, $preview its first words.
bots-assistant-page-publish-card = Goes to { $place }. { $who } { $title }: { $preview }
# The same card when a copy of the page is already in that folder: publishing writes over it.
bots-assistant-page-publish-card-replace = Goes to { $place } and replaces the earlier copy there. { $who } { $title }: { $preview }
# Who can see a page published to a folder on this Mac.
bots-assistant-page-publish-who-local = Anyone who can open that folder on this Mac can read it.
# Refused when a publish names no folder and none was picked before.
bots-assistant-page-publish-no-target = Pick a folder for published pages first, with --to <folder>.
# Refused when the folder for published pages is not a folder on this Mac.
bots-assistant-page-publish-bad-folder = That is not a folder on this Mac. Give its full path.
# Refused when the page changed after the card was raised.
bots-assistant-page-publish-changed = The page changed after the card was raised. Ask again.
# Refused when bots.page.publish is called without an approved card.
bots-assistant-page-publish-needs-card = A page is published only from its card.
