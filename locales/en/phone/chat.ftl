### The phone: the Chat screen.

# Shown in the Chat screen.
chat-view-only-reason = Opened outside Console, view only

# Shown in the Chat screen.
chat-control-console = Console

# Shown in the Chat screen.
chat-control-job = Background job

# Shown in the Chat screen.
chat-select-session = Select a session to see its chat.

# Shown in the Chat screen.
chat-empty = No messages yet.

# Shown in the Chat screen.
chat-load-older = Load older messages

# Shown in the Chat screen.
chat-new-messages = New messages

# Shown in the Chat screen.
chat-composer-hint = Message this session
# Button at the end of the reply box while Claude Code's suggested next prompt is the grey text in it.
chat-suggestion-use = Use

# Shown in the Chat screen.
chat-send = Send

# Shown in the Chat screen.
chat-send-busy = Sending

# Shown in the Chat screen.
chat-send-error = Couldn't send the message. Please try again.

# Shown in the Chat screen.
# $tool is the tool Claude wants to use.
chat-pending-permission = Permission needed: { $tool }

# Shown in the Chat screen.
chat-pending-question = Question from Claude

# Not shown yet.
chat-answer-on-mac = Answer on the Mac

# Shown in the Chat screen.
chat-multi-select-on-mac = This question allows several answers. Answer it on the Mac.

# Shown in the Chat screen.
chat-answer-failed = Couldn't send the answer. Please try again.

# Not shown yet.
chat-tools-expand = Expand

# Not shown yet.
chat-tools-collapse = Collapse

# Shown in the Chat screen.
chat-takeover-hint = Opened outside Console, view only. Take it over to message it from your phone.

# Shown in the Chat screen.
chat-takeover-title = Take over this session?

# Shown in the Chat screen.
chat-takeover-body = The Mac will reopen this session in Console's Terminal (claude --resume). The original must be closed. If Claude asks anything, answer on the Mac.

# Shown in the Chat screen.
chat-takeover-running = Taking over…

# Shown in the Chat screen.
chat-mute-session = Mute notifications for this session

# Shown in the Chat screen.
chat-unmute-session = Unmute this session

# Shown in the Chat screen.
chat-takeover-stop-body = Stop the session on the Mac (Claude desktop / VS Code) and reopen it in Console so you can message it from the phone?

# Shown in the Chat screen.
chat-takeover-busy-title = Session is running

# Shown in the Chat screen.
chat-takeover-busy-body = The session is running; the current turn will be cut off.

# Shown in the Chat screen.
chat-queued = waiting

# Shown in the Chat screen.
chat-send-now = Send now

# Shown in the Chat screen.
chat-send-now-title = Interrupt the running turn to send now?

# Shown in the Chat screen.
chat-send-now-body = Claude stops the current turn and runs this waiting message right away.

# Shown in the Chat screen.
chat-send-now-failed = Could not interrupt

# Shown in the Chat screen.
chat-sending = sending

# Shown in the Chat screen.
chat-sent = sent

# Shown in the Chat screen.
chat-send-failed = Not sent

# Shown in the Chat screen.
chat-updating = Updating

# Shown in the Chat screen.
chat-picture-failed = Could not load the picture

# Shown in the Chat screen.
chat-picture-close = Close picture

# Shown in the Chat screen.
chat-picture-open = Open picture

# Shown in the Chat screen.
chat-context = Context

# Not shown yet.
chat-limit-five-hours = 5h

# Shown in the Chat screen.
chat-limit-week = Week

# Shown in the Chat screen.
chat-shell-header = Shell command

# Shown in the Chat screen.
# $folder is the folder path.
chat-shell-runs-in = runs in { $folder } · Claude sees the output

# Shown in the Chat screen.
chat-shell-hint = Send runs it like ! in the terminal · delete the ! to send a message instead

# Shown in the Chat screen.
chat-shell-will-run = Will run

# Shown in the Chat screen.
chat-slash-header = Commands

# Shown in the Chat screen.
# $count is the number of tool steps.
chat-tool-steps-count = { $count ->
    [one] { NUMBER($count) } tool step
   *[other] { NUMBER($count) } tool steps
}

# Shown in the Chat screen.
chat-tool-step-one = 1 tool step

# Shown in the Chat screen.
chat-compaction-title = Conversation compacted

# Shown in the Chat screen.
chat-show-output = Show output

# Shown in the Chat screen.
chat-copy-code = Copy

# Shown in the Chat screen.
chat-copied = Copied

# Not shown yet.
chat-activity-idle = Idle

# Not shown yet.
chat-view-only-chip = View only

# Not shown yet.
chat-new-messages-below = New messages

# Shown in the Chat screen.
chat-attach-photo = Attach a photo

# Shown in the Chat screen.
chat-photo-camera = Take a photo

# Shown in the Chat screen.
chat-photo-gallery = Choose from library

# Shown in the Chat screen.
chat-photo-pick-failed = Could not open the camera or library.

# Shown in the Chat screen.
chat-photo-sent = Photo sent

# Shown in the Chat screen.
chat-photo-title = Send a photo

# Shown in the Chat screen.
chat-photo-caption-hint = Add a caption (optional)

# What the /clear command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-clear = Clear the conversation and start fresh

# What the /compact command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-compact = Summarise the conversation to free up context

# What the /context command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-context = Show how much context is used

# What the /cost command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-cost = Show the cost of this session

# What the /usage command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-usage = Show plan usage limits

# What the /model command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-model = Change the model

# What the /effort command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-effort = Change the effort level

# What the /review command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-review = Review a pull request

# What the /security-review command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-security-review = Security review of pending changes

# What the /init command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-init = Write a CLAUDE.md for this project

# What the /memory command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-memory = Edit memory files

# What the /rewind command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-rewind = Go back to an earlier point

# What the /rename command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-rename = Rename this session

# What the /status command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-status = Show version, model and account

# What the /todos command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-todos = Show the current task list

# What the /help command does, in the list of commands the Chat screen shows while the Mac has not sent its own. Don't translate the command or file names.
chat-slash-help = Show help

# Shown in the Chat screen under a permission or question card while the phone checks whether an earlier answer was already delivered, before it sends a different one. The answer buttons wait until it is done.
chat-answer-checking = Checking your earlier answer…

# Shown in the Chat screen under a permission or question card when the phone is asked to send a different answer while the first one may still be delivered. $answer is the earlier answer, such as Allow. Tapping an answer again sends it anyway.
chat-answer-may-deliver = Your earlier answer ({ $answer }) may still be delivered. Tap again to send this one instead.

# Shown in the Chat screen under a permission or question card when the phone is asked to send a different answer but the first one was already delivered to the Mac, so nothing more is sent. $answer is the earlier answer, such as Allow.
chat-answer-delivered = Your earlier answer ({ $answer }) was already delivered. Nothing more was sent.

# The Model button in the Chat composer, before a model is known.
chat-model-chip = Model

# The Effort button in the Chat composer, before a level is known.
chat-effort-chip = Effort

# Tooltip of the Compact button in the Chat composer and the confirm button of its dialog.
chat-compact-tooltip = Compact

# Title of the dialog that asks before compacting a session.
chat-compact-title = Compact context

# Body of the dialog that asks before compacting a session.
chat-compact-confirm = Compact this session's context? Claude summarises the conversation so far to free room. This cannot be undone.

# Title of the sheet that lists models in the Chat composer.
chat-model-sheet-title = Choose a model

# Title of the sheet that lists effort levels in the Chat composer.
chat-effort-sheet-title = Choose an effort level

# Heading of the older models in the model sheet.
chat-model-older = More models

# Beside the model or effort the user just picked in the Chat composer, until the session reports it back.
chat-pick-pending = Applying

# An effort level in the Chat composer.
chat-effort-low = Low

# An effort level in the Chat composer.
chat-effort-medium = Medium

# An effort level in the Chat composer.
chat-effort-high = High

# An effort level in the Chat composer.
chat-effort-xhigh = Extra High

# An effort level in the Chat composer.
chat-effort-max = Max

# Title of the picture editor and the button that opens it in the picture viewer.
chat-picture-markup = Mark up

# Button in the picture viewer that sends the picture as it is, with a caption.
chat-picture-reply = Reply

# A drawing tool in the picture editor.
chat-mark-pen = Pen

# A drawing tool in the picture editor.
chat-mark-circle = Circle

# A drawing tool in the picture editor.
chat-mark-box = Box

# A drawing tool in the picture editor.
chat-mark-arrow = Arrow

# Tooltip of the button that removes the last mark in the picture editor.
chat-mark-undo = Undo

# Tooltip of the button that removes every mark in the picture editor.
chat-mark-clear = Clear

# Button of the picture editor that goes on to the caption and Send.
chat-mark-next = Next

# Shown in the picture editor while the marks are drawn into the picture.
chat-mark-rendering = Preparing the picture

# Shown in the picture editor when the marked picture could not be made.
chat-mark-failed = Could not prepare the picture

# Name of a mark colour in the picture editor.
chat-mark-red = Red

# Name of a mark colour in the picture editor.
chat-mark-yellow = Yellow

# Name of a mark colour in the picture editor.
chat-mark-white = White

# Shown in the Chat screen above the conversation when the session's folder no longer exists on the Mac.
# $path is the folder's path.
chat-folder-gone-notice = This session's folder is gone: { $path }

# Shown in the Chat screen above the message box when the session's last turn failed. $why is the
# reason, a sentence from the tool.
chat-turn-failed-notice = This turn failed. { $why }

# Shown in place of the message box when the session's folder no longer exists on the Mac, so it can't be replied to or resumed.
chat-folder-gone-reason = Can't reply or resume: this session's folder is gone

# A label on a picture, clip or sound a generator made, on its tile in the chat.
chat-media-ai = AI-generated

# Asked before a large download on mobile data. $size is the file size, like 24.0 MB.
chat-media-mobile-ask = This file is { $size }. Download it on mobile data?

# Shown when a downloaded file did not match the Mac's copy.
chat-media-hash-failed = The download did not match. Try again.

# Read aloud for a media tile; tapping downloads the file and opens it.
chat-media-open = Open { $name }

# The button that agrees to a large download on mobile data.
chat-media-download = Download

# The button that turns down a large download on mobile data.
chat-media-not-now = Not Now

# Shown after a file that can't be shown on the phone is saved. $name is the file name.
chat-media-saved = Saved { $name } to the app's files

# Shown when a download stopped. Tapping the tile again goes on from where it stopped.
chat-media-failed = The download stopped. Tap to go on.

# The kind of a media item on its tile in the chat: a picture.
chat-media-kind-image = Picture

# The kind of a media item on its tile in the chat: a sound or voice clip.
chat-media-kind-audio = Sound

# The kind of a media item on its tile in the chat: a video clip.
chat-media-kind-video = Video

# The kind of a media item on its tile in the chat: any other file.
chat-media-kind-file = File

# Read aloud while a media file downloads. $percent is how much has arrived, like 40.
chat-media-progress = Downloading, { $percent }%

# Short label on a slash command row when that command only opens in the terminal on the Mac.
chat-slash-badge-terminal = Terminal

# Short label on a slash command row when that command runs in the app on the Mac instead of being sent from the phone.
chat-slash-badge-mac = Mac app

# Short label on a dimmed slash command row when the command cannot run in this session right now.
chat-slash-badge-unavailable = Unavailable

# Shown in the Chat composer when the user tries to pick or send a slash command that only opens in the terminal on the Mac. $command is the command name with a leading slash, such as /review.
chat-slash-held-terminal = { $command } opens in the terminal on your Mac, so it wasn't sent.

# Shown in the Chat composer when the user tries to pick or send a slash command that the app on the Mac handles. $command is the command name with a leading slash, such as /model.
chat-slash-held-mac = { $command } runs in the app on your Mac, so it wasn't sent.

# Shown in the Chat composer when the user tries to pick or send a slash command marked unavailable. $command is the command name with a leading slash, such as /compact.
chat-slash-held-unavailable = { $command } isn't available in this session.

# Shown in the Chat composer when the user tries to pick or send /compact for a session whose /compact can't run through phone messages yet. $command is the command name with a leading slash, such as /compact.
chat-slash-held-compact = { $command } can't compact this session from the phone yet. Run it on your Mac.

# Shown in the Chat composer when the user tries to pick or send an option slash command that can't be sent as a plain message. $command is the command name with a leading slash, such as /mode.
chat-slash-held-option = { $command } changes a setting on your Mac. Change it there instead.

# Shown in the Chat composer when the user tries to send a slash word that isn't in a complete command list from the Mac. $command is the command name with a leading slash, such as /nope.
chat-slash-held-unknown = { $command } isn't a command of this session, so it wasn't sent.

# Shown in the Chat slash command popup when the Mac hasn't loaded the session's commands yet (for example before an Antigravity session is open).
chat-slash-list-not-loaded = Commands appear once this session is open.

# Shown in the Chat slash command popup when commands can't be listed from this Mac (for example a remote session or one open in another app).
chat-slash-list-not-here = Commands of this session can't be listed from this Mac.
