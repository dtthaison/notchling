### Chat on the Mac: the Sidebar, the conversation, the reply box, the Details Panel and the window with its sheets.

## Sidebar

# The Sidebar's section titles: the sessions that wait for an answer, the ones at work and the finished ones.
chat-needs-input = Needs input
chat-working = Working
chat-done = Done
# A Sidebar row's status line when its session finished its turn but subagents, delegated jobs or background shells it started still run; the row stays under Working.
chat-background-running = Background work running
# The Sidebar's section of conversations with your bots, such as the personal assistant; each row is one conversation.
chat-bots = Bots
# A bot conversation's row when it is the one new messages go to.
chat-bot-current = Current conversation
# The reply box's placeholder in a conversation with a bot.
chat-message-bot-placeholder = Message your bot
# Why the reply box is off in an older bot conversation: new messages always go to the current one.
chat-bot-older = This conversation has ended. New messages go to the current one, or choose New Chat.
# The reply box's menu in a bot conversation, its tip and its one row, which starts a new conversation with the bot.
chat-bot-conversation = Conversation
chat-bot-conversation-tip = Start a new conversation with this bot
chat-bot-new-chat = New Chat
chat-bot-new-chat-detail = The bot starts fresh, without this conversation's session
chat-no-sessions = No sessions in the last day

# The link at the foot of the Sidebar list that opens or closes the section of ended and older sessions, the section's title and the row that loads more of them.
chat-show-completed = Show Completed
chat-hide-completed = Hide Completed
chat-completed = Completed
chat-load-more = Load More
chat-completed-none = Nothing completed yet

## Sidebar footer

# Tooltips of the footer buttons at the foot of the Sidebar.
chat-inbox-tip = Notifications that need you

# Tooltip of the bell when a shortcut opens the Inbox from any app. { $shortcut } is the keys, such as ⌃⌥I.
chat-inbox-tip-shortcut = Notifications that need you ({ $shortcut })
chat-settings-tip = Settings: accounts, token cost and the app (⌘,)
chat-accounts-tip = Accounts: add, switch and sign out
chat-vault-tip = Secret Vault: passwords and tokens agents can use without seeing them
chat-show-sidebar = Show Sidebar
chat-hide-sidebar = Hide Sidebar
chat-new-session = New Session
chat-phone-tip-on = Phone: the bridge is on. Pair or manage phones
chat-phone-tip-off = Phone: pair a phone with this Mac

## Session menu

chat-copy-session-id = Copy Session ID
chat-session-not-started = This session hasn't started yet, so it has no id.
chat-close-session = Close Session
chat-close-all-claude = Close All { -brand-claude-code } Sessions
chat-close-all-notchling = Close All { -brand-notchling } Agent Sessions
chat-close-all-codex = Close All { -brand-codex } Sessions
chat-close-all-antigravity = Close All { -brand-antigravity } Sessions
chat-open-session-folder = Open Folder
chat-reveal-session-folder = Reveal in Finder
chat-rename-session = Rename Session…
chat-fork-session = Fork Session
chat-interrupt-turn = Interrupt Turn
chat-session-action-not-started = This session hasn’t started yet.
chat-session-action-busy = Wait for the current action to finish.
chat-session-folder-missing = This session’s folder isn’t available on this Mac.
chat-session-job-required = This action needs a Claude Code background session.
chat-session-reload-inactive = This session must be open to reload it.
chat-session-reload-unavailable = Only Claude Code sessions support Reload Session.
chat-session-chrome-unavailable = Only Claude Code background sessions support Use Chrome.
chat-session-rename-unavailable = This provider doesn’t offer session renaming in Chat.
chat-session-fork-unavailable = This provider doesn’t offer session forking in Chat.
chat-session-already-open = This session is already open.
chat-session-already-stopped = This session is already stopped.
chat-session-no-turn = This session has no turn to interrupt.
chat-session-resume-ended = Only an ended session with a saved conversation can resume.
# Tooltip on the greyed-out Resume of a background session that still runs.
chat-session-resume-running = This session is still running.
# Tooltip on the greyed-out Resume of a background session, and the answer to a resume: its files name no running process but don't say it ended either, or one of them can't be read.
chat-session-resume-unsure = Notchling can't tell whether this session is still running.
# Answer to a resume when Claude Code didn't finish restarting the session in time. It may still be starting, so Notchling doesn't restart it again for a minute.
chat-session-resume-slow = Claude Code hasn't started this session yet. Try again in a minute.
# Answer to a resume of a background session whose conversation goes on in another session. $name is the name of that session.
chat-session-resume-continued = This conversation continued in { $name }.
# Tooltip on the greyed-out Resume of a background session whose conversation goes on in another session. Its row already names that session.
chat-session-resume-elsewhere = This conversation continued in another session.
# Tooltip on the greyed-out Resume of a background session that Claude Code marked as failed.
chat-session-resume-failed = A failed session can’t resume.
# Menu item that opens the sheet to continue a session on another account, model or tool.
chat-continue-menu = Continue On…
# Title of the sheet that continues a session on another account, model or tool.
chat-continue-title = Continue On
# Label of the account choice in the Continue On sheet.
chat-continue-account = Account
# The account choice that keeps the session's own account.
chat-continue-same-account = Same account
# The account choice for Claude Code's main login.
chat-continue-main-login = Main login
# Label of the model choice in the Continue On sheet.
chat-continue-model = Model
# The model choice that keeps the session's own model.
chat-continue-same-model = Same model
# Label of the tool choice in the Continue On sheet.
chat-continue-tool = Tool
# The tool choice that keeps the session's own tool and resumes its conversation.
chat-continue-same-tool = Same tool
# Explains the Continue On sheet when the tool stays the same.
chat-continue-same-hint = The conversation resumes where it stopped.
# Explains the Continue On sheet when the tool changes.
chat-continue-other-hint = A new session starts in the same folder with a handoff: the first prompt, the last reply, and a note to check what is done.
# Button that continues the session.
chat-continue-go = Continue
# Shown in the Continue On sheet while the request runs.
chat-continue-working = Continuing…
# Shown after a session continues. { $name } is the session's name.
chat-continue-done = Continued { $name }.
# Shown on the banner of a session that hit a usage limit.
chat-continue-limit = This session hit a limit. Continue it on another account or model.
# Shown when a session can't be continued because it is not a Claude Code or Codex session.
chat-continue-unavailable = Only Claude Code and Codex sessions can continue elsewhere.
# A tool choice in the Continue On sheet that can't be used yet. { $tool } is the tool's name.
chat-continue-tool-not-yet = { $tool } (not yet)
# Tooltip of a tool choice in the Continue On sheet that can't be used yet.
chat-continue-tool-not-yet-tip = Continuing on this tool isn't built yet.
# Detail of a stopped session row whose conversation went on as another session. { $name } is the new session's name.
chat-continued-in = Continued in { $name }
# Shown in the Continue On sheet when no model list is known for the chosen tool.
chat-continue-no-models = No model list for this tool yet.
chat-session-remove-running = Stop this session before removing it.
chat-session-agy-desktop-stop = Stop this session in the Antigravity app.
chat-session-agy-desktop-resume = Resume this session in the Antigravity app.
chat-session-action-outside = This session is open in another process.
chat-session-shell-action = Shell jobs don’t support this session action.
chat-session-remove-failed = The provider couldn’t remove this session.
chat-resume = Resume
chat-remove-session = Remove Session…
# The title of the confirmation; $title is the session's name.
chat-remove-title = Remove “{ $title }”?
chat-remove-note = { -brand-claude-code } removes the background job from its list. This can't be undone.
chat-remove-codex-note = { -brand-codex } permanently deletes this session.
chat-remove-agy-note = { -brand-notchling } takes it off its list. { -brand-antigravity } keeps the conversation, and new activity brings it back.
chat-remove-notchling-note = { -brand-notchling } moves this session to the Trash.
# The error line when { -brand-claude-code } keeps a Background session instead of removing it. $worktree is the path of the session's worktree and $why is { -brand-claude-code }'s own reason, in its words.
chat-remove-kept = { -brand-claude-code } kept this session. Its worktree is still at { $worktree }. { $why }
# The same line when { -brand-claude-code } names no worktree; $why is its reason, in its words.
chat-remove-kept-no-worktree = { -brand-claude-code } kept this session. { $why }
# The error line when a lane's { -brand-claude-code } background service can't start sessions because it lost its control key.
chat-lane-service-lost = This lane's { -brand-claude-code } background service lost its key. Restart it to start sessions here.
# The note before a lane's background service is restarted; the lane's running sessions end.
chat-lane-service-restart-note = Restarting the lane service ends the sessions running in this lane.
# The button that restarts a lane's { -brand-claude-code } background service.
chat-lane-service-restart = Restart Lane Service
# The line while a lane's background service restarts.
chat-lane-service-restarting = Restarting the lane service…
chat-remove = Remove
chat-cancel = Cancel
# Shown in the Chat window's error line; $error is the reason.
chat-save-used-failed = Couldn't save the sessions used in Chat: { $error }
chat-save-closed-failed = Couldn't save the closed sessions: { $error }

## Account menu

chat-move-all-to = Move All Sessions To
chat-add-account = Add Account…
# Shown in the error line; $error is the reason.
chat-move-failed = Couldn't move it: { $error }

## Usage limits

# The ring's tooltip card. The 5-hour limit is the Claude window that resets every five hours.
chat-limit-five-hour = 5-hour limit
chat-limit-weekly = Weekly · all models
chat-limit-weekly-short = weekly limit
# Short labels inside the usage ring.
chat-limit-ring-session = 5h
chat-limit-ring-week = W
chat-limit-ring-other = …
# $hours is the number of whole hours since the last reading.
chat-limit-updated-hours = Updated { NUMBER($hours) } h ago
# $name is a limit's own name, such as Opus.
chat-limit-named = { $name } limit
# $name is the provider, $window the kind of limit.
chat-limit-window = { $name } · { $window }
# $plan is the account's plan, such as Team.
chat-limits-title-plan = Your usage limits · { $plan }
chat-limits-title = Your usage limits
chat-limit-resetting = Resetting
# $clock is the time of the reset, such as Fri 9:00 AM.
chat-limit-resets = Resets { $clock }
chat-limit-see-all = See all →

## Delegated jobs

# The names of the tools a session hands a job to, shown as a subagent's title.
chat-delegated-codex = { -brand-codex }
chat-delegated-antigravity = { -brand-antigravity } CLI
# $account is the email of the Claude account the job runs on.
chat-delegated-claude = { -brand-claude-code } · { $account }
chat-delegated-claude-bare = { -brand-claude-code }

## Notchling Agent sessions

# The tool's name in the Details Panel and the Sidebar, and the empty reply box's hint.
chat-tool-notchling-agent = Notchling Agent
chat-message-notchling-placeholder = Message { -brand-notchling } Agent…
# The card that asks before a Notchling Agent session acts. $title is what it would do, such as "Edit notes.txt".
chat-agent-wants-to = Notchling Agent wants to { $title }
# Under the Allow for Session choice of that card: the answer holds until the session ends.
chat-agent-allow-session-note = Until this session ends
# Under the Deny choice of that card.
chat-agent-deny-note = Notchling Agent tries something else
# The Details Panel's lines for what a Notchling Agent session runs on: the model, the service it talks to and how it asks before acting. $name is that model, service or mode.
chat-fact-model = Model: { $name }
chat-fact-endpoint = Endpoint: { $name }
chat-fact-mode = Mode: { $name }
# How hard the model thinks on a Notchling Agent session. $name is the level, such as high.
chat-fact-effort = Effort: { $name }
# The Details Panel's count of the calls Auto mode decided in a Notchling Agent session. $allowed is how many the reviewer allowed, $asked how many it sent to the user, $denied how many it refused.
chat-fact-auto = Auto: { $allowed } allowed, { $asked } asked, { $denied } refused
# One call Auto mode decided, listed under that count. $call is the tool and what it did, $why is the reviewer's reason.
chat-fact-auto-allowed = Allowed: { $call } ({ $why })
chat-fact-auto-refused = Refused: { $call } ({ $why })
chat-fact-auto-asked = Asked you: { $call } ({ $why })
# Where a Notchling Agent session runs. $place is Notchling or a terminal.
chat-fact-runs-in = Runs in: { $place }
chat-runs-in-notchling = { -brand-notchling }
chat-runs-in-terminal = A terminal
# The reply box refuses a message while a terminal holds the session.
chat-notchling-in-terminal = This session runs in a terminal. Reply there.
# The model picker's tip when the session is closed: a model is picked once the session is open.
chat-notchling-model-after-open = Send a message to open the session, then pick its model here.
# The pickers' tip when Notchling can't tell what the session is doing right now.
chat-notchling-unavailable = { -brand-notchling } Agent isn't answering, so this session's state is unknown.
# Shown when Steer is pressed while a queued message is open for editing.
chat-steer-while-editing = Finish or cancel your edit first, then steer.
chat-notchling-opening = { -brand-notchling } Agent is still opening this session.
chat-notchling-option-note = Applies from the next model call.
chat-notchling-saved-note = Saved for the next time the session opens.
# The mode picker's Full row: Full can only be chosen when a session starts.
chat-notchling-full-start-only = Full is chosen when a session starts, not here.
# The mode and effort pickers' names, and the modes a Notchling Agent session asks in.
chat-notchling-option-mode = Mode
chat-notchling-option-effort = Effort
chat-notchling-mode-plan = Plan
chat-notchling-mode-ask = Ask
chat-notchling-mode-edits = Edits
chat-notchling-mode-full = Full
chat-notchling-mode-auto = Auto
# The effort levels, from the least thinking to none at all.
chat-notchling-effort-low = low
chat-notchling-effort-medium = medium
chat-notchling-effort-high = high
chat-notchling-effort-off = off
# The effort a closed session shows when none was ever saved.
chat-notchling-effort-default = The model's own
# The row menu item that closes a Notchling Agent session the daemon hosts; its transcript stays.
chat-stop-session = Stop Session

## Conversation

# Shown beside a stalled turn's activity line.
chat-retry = Retry
chat-retry-tip = Nothing came back: stop this turn and send the message again
chat-show-output-button = Show Output
# The dot is part of the message: it separates the line's facts.
chat-no-reply-yet = · No reply yet
# The button that jumps the conversation to its newest message.
chat-latest = Latest
chat-sending-note = Sending…
chat-queued-note = Queued
# The caption under your message when Claude Code took it together with another one as a single prompt.
chat-merged = Sent together with another message
# $count is the number of pictures sent with a message.
chat-images = { $count ->
    [one] { $count } image
   *[other] { $count } images
}
chat-output = Output
# The title of the live text under a shell command that has not finished; its output is read off the session's terminal.
chat-output-running = Running…
chat-error = Error
chat-loading = Loading…
chat-no-sessions-yet = No sessions yet
chat-no-transcript = No transcript yet for this session
chat-no-transcript-subagent = No transcript yet for this subagent
chat-agy-loading = Loading from { -brand-antigravity }…
chat-agy-through-daemon = { -brand-antigravity } sessions load through the daemon while acting is on.
chat-show-in-finder = Show in Finder
chat-open = Open
chat-back = Back
# The title of a code block that names no language.
chat-code = code
chat-copy = Copy
chat-copy-link = Copy Link
chat-copy-path = Copy Path
chat-copy-done = Copied
chat-select-first = Select some text first.
chat-run = Run
chat-run-tip = Runs in a terminal (it asks for input)
chat-delivered = Delivered

## Conversation steps

# $duration is how long the model thought, such as 12s.
chat-thought-for = Thought for { $duration }
chat-thought-briefly = Thought briefly
# $duration is how long a turn took and $model the model's name, such as Opus 5.5.
chat-worked-for = Worked for { $duration }
chat-worked-for-model = Worked for { $duration } · { $model }
# $count is how many steps of a group failed.
chat-steps-failed = { NUMBER($count) } failed
# The title of a step's input box: a shell command, or any other input.
chat-step-command = Command
chat-step-input = Input
chat-step-script = Script
# Under a cut output; the text above it stays on its own line. $more is how many lines were cut.
chat-output-more = … +{ $more } lines

## Tool summaries

# What a group of tool steps did, such as "Ran 3 commands". The first letter is capitalised by the app.
chat-steps-ran-commands = { $count ->
    [one] ran { $count } command
   *[other] ran { $count } commands
}
chat-steps-read-files = { $count ->
    [one] read { $count } file
   *[other] read { $count } files
}
chat-steps-edited-files = { $count ->
    [one] edited { $count } file
   *[other] edited { $count } files
}
chat-steps-wrote-files = { $count ->
    [one] wrote { $count } file
   *[other] wrote { $count } files
}
chat-steps-searched-times = { $count ->
    [one] searched { $count } time
   *[other] searched { $count } times
}
chat-steps-browsed-pages = { $count ->
    [one] browsed { $count } page
   *[other] browsed { $count } pages
}
chat-steps-ran-agents = { $count ->
    [one] ran { $count } agent
   *[other] ran { $count } agents
}
chat-steps-updated-tasks = { $count ->
    [one] updated { $count } task
   *[other] updated { $count } tasks
}
chat-steps-asked-questions = { $count ->
    [one] asked { $count } question
   *[other] asked { $count } questions
}
chat-steps-used-skills = { $count ->
    [one] used { $count } skill
   *[other] used { $count } skills
}
chat-steps-used-tools = { $count ->
    [one] used { $count } tool
   *[other] used { $count } tools
}
chat-steps-ran-scripts = { $count ->
    [one] ran { $count } script
   *[other] ran { $count } scripts
}
chat-steps-used-chrome = { $count ->
    [one] used { -brand-chrome } { $count } time
   *[other] used { -brand-chrome } { $count } times
}

## Chrome steps

# Rows for what a Claude Code session did in the user's Chrome through the Claude in Chrome extension.
# $site is a web address such as example.com.
chat-browser-open = Opened { $site }
chat-browser-open-page = Opened a page
chat-browser-new-tab = New tab
# $site is a web address such as example.com.
chat-browser-new-tab-site = New tab: { $site }
chat-browser-close-tab = Closed tab
chat-browser-tabs = Checked open tabs
chat-browser-click = Clicked
# $what is the session's own short description of the click.
chat-browser-click-what = Clicked: { $what }
chat-browser-type = Typed text
# $what is the session's own short description of what it typed and where.
chat-browser-type-what = Typed text: { $what }
# $key is the name of a key such as Enter.
chat-browser-key = Pressed { $key }
chat-browser-key-none = Pressed a key
chat-browser-scroll = Scrolled the page
chat-browser-scroll-up = Scrolled up
chat-browser-scroll-down = Scrolled down
chat-browser-scroll-left = Scrolled left
chat-browser-scroll-right = Scrolled right
chat-browser-hover = Moved the pointer
chat-browser-drag = Dragged
chat-browser-screenshot = Took a screenshot
chat-browser-zoom = Zoomed in on the page
chat-browser-wait = Waited
chat-browser-read-page = Read the page layout
chat-browser-read-text = Read the page
# $what is what the session looked for.
chat-browser-find = Looked for “{ $what }”
chat-browser-find-none = Looked for an element
chat-browser-console = Read console
# $count is how many errors the console held.
chat-browser-console-errors = { $count ->
    [one] Read console (1 error)
   *[other] Read console ({ $count } errors)
}
chat-browser-network = Read network requests
chat-browser-script = Ran a script
chat-browser-fill = Filled in a form field
chat-browser-upload = Uploaded a file
chat-browser-resize = Resized the window
chat-browser-switch = Switched browser
chat-browser-shortcut = Used a shortcut
chat-browser-recording = Made a recording
chat-browser-other = Used { -brand-chrome }
# A batch of steps run in one call. $count is how many.
chat-browser-batch = { $count ->
    [one] 1 browser step
   *[other] { $count } browser steps
}
chat-browser-not-connected = { -brand-chrome } isn't connected
chat-browser-not-connected-hint = Open { -brand-chrome } and check that the Claude in Chrome extension is on and signed in to the same account.
chat-browser-needs-permission = Waiting for permission in the { -brand-chrome } extension
chat-browser-needs-permission-hint = Allow the site in the Claude in Chrome extension, then ask again.
chat-browser-denied = Permission was refused in { -brand-chrome }
chat-browser-denied-hint = The site was not allowed in the Claude in Chrome extension.
# Under a step that took a screenshot Chat does not hold: an older one, or one too large to read.
chat-browser-shot-missing = Screenshot not kept

## Tools

chat-reply-placeholder = Reply…
# Under the reply box while Claude Code's suggested next prompt is the grey text in it.
chat-suggestion-hint = Tab uses the suggestion
chat-message-codex-placeholder = Message { -brand-codex }…
chat-message-antigravity-placeholder = Message { -brand-antigravity }…
chat-antigravity-draft-placeholder = Write a draft for { -brand-antigravity }…
chat-antigravity-send-tip = Open this in { -brand-antigravity } as a draft
chat-antigravity-draft-note = Opened in { -brand-antigravity } as a draft. Press Send there.
chat-antigravity-missing = { -brand-antigravity } isn't installed on this Mac.
chat-antigravity-remote-placeholder = Write a message to paste into { -brand-antigravity } Remote Control…
chat-antigravity-remote-send-tip = Copy this and open the conversation in { -brand-antigravity } Remote Control
chat-antigravity-remote-note = Opened in { -brand-antigravity } Remote Control. Your message is copied: paste it there and press Send.
chat-panel-antigravity = { -brand-antigravity } Remote Control
chat-panel-antigravity-subtitle = Remote Control on antigravity.google.com
chat-panel-opening-antigravity = Opening Remote Control…
chat-panel-antigravity-hint = Use password or phone sign-in; passkeys don't work here.
chat-antigravity-remote-missing = Turn on Remote Control in { -brand-antigravity } Settings > Application.
chat-codex-account-tip = The { -brand-codex } account. Click to switch or add one.
chat-antigravity-account-tip = The { -brand-antigravity } account. Click to switch or add one.
# $word is the word the user typed after the slash, such as approve. $tool is the tool's name, such as Claude Code.
chat-slash-unknown = /{ $word } is not a command of { $tool }.
chat-slash-send-text = Send as Text
chat-slash-send-anyway = Send Anyway
# Goes in front of a message that starts with a slash, so the tool takes it as text.
chat-slash-text-lead = Not a command:
chat-slash-unknown-agent = Send it as plain text with --as-text, or as a command with --as-command.
# $text and $command are the two flags, --as-text and --as-command: keep them as they are.
chat-slash-flags-conflict = { $text } and { $command } can't go together.
# $command is the slash command the user typed, such as /model.
chat-menu-opens = { $command } opens a menu: run it in this session's own terminal
# Stands in for $command when the user typed no command.
chat-this-command = This command
# $label is the account's name; the session runs in a lane.
chat-account-lane = { $label } · lane

# A line after the activity text, such as the running shells. The dot is part of the message.
chat-activity-shells = · { $shells }

## Reply box

chat-first-message-placeholder = Your first message starts the session
# $count is how many messages wait to be sent when the turn ends.
chat-messages-wait = { $count ->
    [one] { $count } message waits for this turn to end.
   *[other] { $count } messages wait for this turn to end.
}
# Under the reply box. The user pressed Enter while the session was busy or still starting. The message stays in the box and is sent by itself when that ends, unless the user changes it.
chat-reply-held = Sends when the last action is done.
# Under the reply box. A message was waiting to be sent, but the user had opened another session and Notchling can't tell whether this one can take it. The message stays in the box.
chat-reply-not-sent = Not sent. Press Return to send it.
# The status lines under a message Notchling keeps until the session takes it.
chat-outbox-queued = Queued
chat-codex-open-elsewhere = This session is open in another { -brand-codex } app.
# Under a session in the list: Notchling restarted, and the turn it had started still runs in its own process.
chat-session-left-running = Still working in a process from before Notchling restarted
# Under a session in the list: Notchling already sent two messages to continue this turn, and each time it stopped again before the turn ended. Notchling sends no third one.
chat-session-not-continued = Not continued: Notchling kept restarting during this turn
# Detail of a shell job in the list and in the cluster's jobs: Notchling's helper ended without stopping it, and the next one closed it.
chat-shell-job-cut-off = Cut off when Notchling stopped
# Detail of a shell job in the list and in the cluster's jobs: its command ended after Notchling's helper stopped and before the next one started, so nobody read its exit code. It may have worked or failed.
chat-shell-job-ended-unseen = Ended while Notchling wasn't running, result unknown
chat-codex-turn-not-started = { -brand-codex } didn't start the turn.
chat-codex-account-busy = This { -brand-codex } account is busy in another job. Try again when it finishes.
chat-codex-account-signed-out = This { -brand-codex } account is signed out. Sign in again in Logins and Lanes.
chat-codex-account-removed = This { -brand-codex } account was removed.
# Stands where an account's name goes on the card that asks to move a Codex session: the account the session uses now was removed from Notchling. The card's line reads like "… from a removed account to a***@b***.com".
chat-codex-removed-account = a removed account
chat-codex-account-unsupported = Running this { -brand-codex } account separately isn't supported on this system.
chat-codex-account-unavailable = This { -brand-codex } account can't be used right now.
# Shown when moving a Codex session to another account is refused because a turn of that session is currently running.
chat-codex-move-running = This { -brand-codex } session is running a turn. Wait until it finishes before moving it.
# Shown when moving a Codex session to another account is refused on a system that cannot run separate Codex account lanes (such as Windows).
chat-codex-move-unsupported = Moving a { -brand-codex } session to another account isn't possible here.
# Shown when moving a Codex session to an account id that is not saved or was removed.
chat-codex-move-unknown-account = No saved { -brand-codex } account has that id.
# Shown when moving a Codex session to an account that belongs to a different organization than the session's current one.
chat-codex-move-other-organization = That { -brand-codex } account is in another organization than this session.
# Shown when Notchling cannot determine which organization the Codex session or target account belongs to.
chat-codex-move-unknown-organization = { -brand-notchling } can't tell which organization this session or account belongs to.
# Shown when the Codex session-account record has reached its maximum number of saved entries.
chat-codex-move-record-full = Too many { -brand-codex } sessions already have saved accounts. Remove an old session and try again.
# Shown when moving a Codex session id that has no rollout file.
chat-codex-move-no-session = No { -brand-codex } session has that id.
# Error when moving a Codex session, if Notchling's list of which account each session uses is damaged.
chat-codex-move-record-damaged = { -brand-notchling }'s list of which account each { -brand-codex } session uses is damaged.
# Section header above the account choices in Chat's Codex account menu.
chat-codex-menu-header = This Session's Account
# Section header above the account choices in Chat's Codex account menu for a draft before its first message is sent.
chat-codex-draft-menu-header = Start This Session On
# Short note under the account rows in Chat's Codex account menu for a draft before its first message is sent.
chat-codex-draft-menu-note = Picking one changes which account this session starts on.
# Error when starting a new Codex session on a chosen account fails because Notchling could not record which account owns the session, so the turn was stopped.
chat-codex-start-record-failed = Couldn't save which account this { -brand-codex } session uses, so the turn was stopped.
# Error when a later turn is refused because a Codex session started on a chosen account without finishing recording that account.
chat-codex-start-unrecorded = This { -brand-codex } session started without saving its account. Remove it and start a new session.
# Error when a second start request arrives for a Codex draft whose first message is still starting.
chat-codex-draft-starting = This { -brand-codex } draft is already starting.
# Error when starting a new Codex session in a folder assigned to a different organization than the chosen account.
chat-codex-start-other-organization = That { -brand-codex } account is in another organization than this folder.
# Error when Notchling cannot determine the organization of the folder or account for a new Codex session.
chat-codex-start-unknown-organization = { -brand-notchling } can't tell which organization this folder or account belongs to.
# Menu row in Chat's Codex account menu: clears the session's pinned account so future turns use whichever Codex account is active.
chat-codex-follow-active = Follow the Active Account
# Detail line on a disabled Codex account row in Chat's account menu when that saved account is signed out.
chat-codex-menu-signed-out = Signed out
# Detail line on a disabled Codex account row in Chat's account menu when that saved account has no id that can be moved to.
chat-codex-menu-unavailable = Unavailable
# Short note under the account rows in Chat's Codex account menu.
chat-codex-move-note = Picking one moves this session for its next turn.
# Short note under the disabled account rows in Chat's Codex account menu while a turn is running.
chat-codex-move-wait-turn = Wait for this turn to finish before moving.
# One usage bar in a Codex account row's detail line in Chat's account menu. $label is a short window label such as 5h or Week; $left is the rounded whole-number percentage remaining.
chat-codex-limit-summary = { $label } { $left }% left
# Tooltip on Chat's Codex account button while a session move is in flight.
chat-codex-account-tip-moving = Moving this session to another account…
# Error when the daemon answered a Codex session move without saying which account the session now uses.
chat-codex-move-bad-reply = The daemon didn't say which account the session uses now.
# Error when deleting a Codex session that still runs a turn or is being moved to another account.
chat-codex-delete-running = This { -brand-codex } session is still busy. Try deleting it again when it has finished.
chat-codex-history-conflict = This session changed in both places, so both copies were kept.
chat-codex-history-pending = This turn's reply couldn't be copied to the session history yet. It will be tried again before the next turn.
chat-codex-history-unchanged = This turn finished, but no session history file grew, so its reply may be missing.
chat-outbox-retry = Couldn't reach the session, trying again
# The session said it can't wake, because its conversation is open in another terminal or in Claude Desktop. Claude Code only lets one place hold a conversation. The message stays here and goes in once it is closed there.
chat-outbox-wake-elsewhere = Open somewhere else, so it can't wake. Close it there, trying again
# $why is what Claude Code said when the session couldn't wake, on one line and cut when long.
chat-outbox-wake = Couldn't wake the session: { $why }. Trying again
# Claude Code refused to wake the session because it has not trusted the session's folder. $folder is that folder. The message stays here and goes in once the folder is trusted.
chat-outbox-untrusted = Trust { $folder } so { -brand-claude-code } can wake the session
# The button on that message: it accepts Claude Code's "Do you trust this folder?" prompt for the folder, as running claude there would.
chat-outbox-trust-folder = Trust Folder
# The session couldn't wake and gave no reason.
chat-outbox-wake-unknown = Couldn't wake the session. Trying again
# The session's process ended (the Mac restarted, it crashed) and a message waits for it: Notchling first gives Claude Code half a minute to start the session again by itself, then starts it, then the message goes in.
chat-outbox-waking = Waking the session…
# Shown as $why in chat-outbox-wake when Claude Code gave no reason that can be shown: a background session had ended, and Claude Code refused to start it again so it could take the message.
chat-outbox-ended-unresumable = it had ended and Claude Code didn't start it again
# The session's status could not be read yet (the Mac may be busy). Notchling keeps looking; nothing is wrong yet.
chat-outbox-checking = Checking the session…
# The session's status could not be read for a long while. The message stays queued and goes on when it can be read; the terminal shows the session itself.
chat-outbox-unreadable = Can't read the session's status
chat-outbox-dialog = Waiting for a dialog
# The background session stopped on a question Claude Code asks when it starts, such as approving a new MCP server. It cannot take messages until you answer it in its terminal. The message stays here and goes in once it is answered. $what is the question in a few words, such as "new MCP server lingeva-content".
chat-outbox-startup = Waiting for you to answer a startup question: { $what }
# The session's Claude login expired, so a message to it cannot go in until you sign in with /login in its terminal. The message stays here.
chat-outbox-login-needed = Sign in needed
# The banner above the message box when the session's Claude login expired.
chat-login-needed-title = Sign in needed
chat-login-needed-body = This session's Claude login expired. Sign in with /login in its terminal. Your message is kept.
# The message was typed and the session asked you something because of it, such as /model asking before it switches.
chat-outbox-answer = Needs your answer
# The session asked something because of the message, and after a long wait Notchling still could not see it answered or closed.
chat-outbox-answer-unseen = No answer seen in time
chat-outbox-turn = Waiting for the turn to end
# $count is how many background tasks the session has running; the message goes in when they end.
chat-outbox-busy-tasks = { $count ->
    [one] Waiting: { $count } background task running
   *[other] Waiting: { $count } background tasks running
}
# $count is how many background shell commands the session has running.
chat-outbox-busy-commands = { $count ->
    [one] Waiting: { $count } background command running
   *[other] Waiting: { $count } background commands running
}
chat-outbox-busy-replying = Waiting: the session is replying
# The session is summarizing its earlier messages (/compact), so the message waits.
chat-outbox-busy-compacting = Waiting: the session is compacting
# On a ! command that was sent and still runs, before how long it has run.
chat-outbox-running = Running in the session
# A command the user typed with ! still runs in the session, so the message waits.
chat-outbox-busy-command = Waiting: your ! command is still running
# The waiting message is the very command that already runs.
chat-outbox-busy-same-command = Waiting: this command is already running
chat-outbox-busy-unconfirmed = Waiting: an earlier message is unconfirmed
# $tool is the tool's name (Claude Code, Codex or Antigravity).
chat-outbox-wait-queue = Waiting for { $tool } to read the message before
# A message behind one that is unsure, in the box, held by Edit, or in the tool's queue.
chat-outbox-wait-unsure = Waiting for the message before
# The message is open in the reply box and the postman will not take it.
chat-outbox-editing-row = Editing
chat-outbox-sending = Sending…
# $tool is the tool's name.
chat-outbox-in-queue = In { $tool }'s queue
# $tool is the tool's name. The tool holds the message while it summarizes its earlier messages (/compact).
chat-outbox-in-queue-compacting = In { $tool }'s queue: the session is compacting
chat-outbox-sent = Sent
# In place of "Thinking…" while the message is out and the tool is still starting its turn, which can take a minute on a busy Mac. $tool is the tool's name.
chat-starting-tool = Starting { $tool }…
# Shown once above the reply box, with the message put back in it: Notchling restarted while a new session was starting, so nobody knows if the message went in.
chat-start-lost = Lost track of this session while it started. If it isn't in the Sidebar, send your message again.
chat-outbox-maybe = May already be in the session
# Stop caught this message before it reached the session. It stays here until the person sends it again or removes it.
chat-outbox-not-sent = Not sent
# The message waited in the session's own queue and the session's process ended (the Mac restarted, it crashed) before the model read it. It never ran. Retry and Remove are beside it.
chat-outbox-never-read = Not sent: the session ended before reading it
# $time is minutes and seconds, such as 1:42: when the messages behind one that may not have arrived, or was not sent, go on.
chat-outbox-hold-left = Next messages go in { $time }
# $count is how many messages Notchling joined into one before sending.
chat-outbox-joined = { $count ->
    [one] { $count } message
   *[other] { $count } messages
}
chat-outbox-tool-claude = { -brand-claude-code }
chat-outbox-tool-codex = { -brand-codex }
chat-outbox-tool-antigravity = { -brand-antigravity }
chat-outbox-tool-notchling = { -brand-notchling } Agent
# $text is what the session's terminal box holds, on one line and cut when long.
chat-outbox-box = Box has other text: { $text }
# The session's terminal box already holds this very message, typed earlier and not sent.
chat-outbox-box-same = This message is already in the box
chat-outbox-stopped = Session stopped
chat-outbox-gone = Session not found
# The buttons on those messages.
chat-outbox-edit = Edit
chat-outbox-remove = Remove
# On a ! command that runs in the session: stops it.
chat-outbox-stop-command = Stop Command
# The buttons on a message waiting in a Notchling Agent's queue: Steer puts it into the turn that runs, Take Back removes it and puts its text back in the reply box.
chat-outbox-steer = Steer
chat-outbox-take-back = Take Back
chat-outbox-retry-send = Retry
chat-outbox-mark-sent = Mark as Sent
# The button that deletes the text in the session's terminal box, then sends the message.
chat-outbox-clear-send = Clear Box and Send
chat-outbox-resume-send = Resume and Send
# The answer to Resume and Send when an earlier message to the same stopped session still waits: messages go in order, so that one has to be sent or removed before this one can go.
chat-outbox-earlier-stopped = Send or remove the earlier message first.
# The answer to Edit, Remove or Take Back once the turn has started on a waiting message, the same for every tool: it can't come back, and the Stop button ends the turn.
chat-outbox-started = It has already started on this message. Press Stop instead.
# Opens the session's own terminal, where its dialog is drawn.
chat-outbox-show-terminal = Show Terminal
# Copies the command that opens the session in a terminal, so you can answer its startup question there.
chat-outbox-copy-attach = Copy Attach Command
# The line above the reply box while a queued message is being edited.
chat-outbox-editing = Editing a queued message
# The note when a queued message was taken before its edit went in.
chat-outbox-already-sent = Already sent
# The note when a queued message left the queue without being sent, for example removed on the phone, while it was being edited.
chat-outbox-not-queued = It's no longer in the queue
# The note when a queued message left while a save of the edit had no answer: the typed change may have gone out with it. A Copy button beside it gives the words back.
chat-outbox-maybe-sent = Your change may have been sent. Check the conversation.
# The note when a queued message got more text (another message joined it) while it was being edited. The box then shows its current text.
chat-outbox-changed = It changed while you edited it. Check the text, then press Return again.
# The same note when the box was reset to the message's current text, so the typed edit is gone.
chat-outbox-changed-shown = It changed while you edited it. Your edit was not saved; the box shows its current text.
# The same note when the box keeps both: what the user typed first, then the message's current text.
chat-outbox-changed-both = It changed while you edited it. The box has your text first, then its current text. Check it, then press Return again.
# Shown when the daemon did not answer in time because the Mac is busy. Nothing was lost; asking again works.
chat-daemon-busy = Notchling is busy. Try again.
# Shown under the Sidebar while the app keeps trying to reach its daemon, which takes every connection and closes it at once.
chat-daemon-reconnecting = Reconnecting to { -brand-notchling }…
# Shown under the reply box and under the Sidebar for the few seconds in which Notchling's background service (its daemon) stopped answering and is started again by itself. Nothing typed is lost.
chat-daemon-restarting = { -brand-notchling } is restarting its background service…
# Shown under the reply box and under the Sidebar while Notchling's background service (its daemon) runs but takes long to answer, for example on a busy Mac. Nothing is lost, and the reply box stays usable.
chat-daemon-slow = { -brand-notchling } is slow to answer…
# Shown under the Sidebar when a program Notchling does not trust holds its daemon's socket, so sessions can't be reached. $program is that program's full path; $pid is its process id.
chat-daemon-held-program = { $program } (process { $pid }) is running as { -brand-notchling }'s daemon and isn't trusted. Quit that process, then open { -brand-notchling } again.
# The same, when the program can't be named. $pid is its process id.
chat-daemon-held-unnamed = A process that can't be identified (process { $pid }) holds { -brand-notchling }'s daemon socket. Quit that process, then open { -brand-notchling } again.
# The same, when the process belongs to another macOS user. $pid is its process id.
chat-daemon-held-other-user = Another user's process (process { $pid }) holds { -brand-notchling }'s daemon socket. Log that user out or restart this Mac, then open { -brand-notchling } again.
# The daemon of a deleted copy of Notchling was asked to quit and did not. $pid is its process id.
chat-daemon-held-stuck = The daemon of a deleted copy of { -brand-notchling } (process { $pid }) didn't quit. Quit it in Activity Monitor, then open { -brand-notchling } again.
chat-add-files = Add files or photos
chat-add-folder = Add folder
chat-slash-commands = Slash commands
# The next five say what a Notchling Agent command does, beside its name in the list that opens when a message starts with a slash.
chat-slash-agent-compact = Summarize earlier messages
chat-slash-agent-model = Show or change the model
chat-slash-agent-mode = Show or change the mode
chat-slash-agent-effort = Show or change the effort
chat-slash-agent-todos = The plan the model is following
# $command is the slash command, such as /diff. $tool is the tool's name, such as Codex.
chat-slash-terminal = { $command } opens in { $tool }'s terminal.
# Said when a session's commands are asked for before the session is open.
chat-slash-not-loaded = Commands appear once this session is open.
# Said when the session's commands live on another machine or in another account's folder.
chat-slash-not-here = Commands of this session can't be listed from this Mac.
# Said when a session is open in the tool's own app. $tool is the tool's name, such as Antigravity.
chat-slash-in-app = Commands of a session open in the { $tool } app can't be listed here.
chat-slash-compact-unavailable = Compact isn't available in this session.
chat-slash-compact-busy = Can't compact during a turn. Try again when it ends.
# Shown in a chat whose conversation couldn't be compacted (/compact). $why is the error, a sentence from the tool.
chat-compact-failed = Conversation not compacted. { $why }
# Shown in a chat whose last turn failed. $why is the reason, a sentence from the tool.
chat-turn-failed = This turn failed. { $why }
# Said when Notchling Agent was asked to compact, changed nothing and gave no reason.
chat-slash-compact-nothing = There's nothing to compact.
# $command is the slash command, such as /model.
chat-slash-needs-value = { $command } needs a value.
# $command is the slash command, such as /model. The model picker is in Chat.
chat-slash-model-picker = { $command } opens the model picker in Chat.
# $command is the slash command, such as /new.
chat-slash-new-session = { $command } starts a new session: start one from New Session.
# $command is the slash command, such as /delete.
chat-slash-delete = { $command } deletes the session: remove it from the list of sessions.
# $command is the slash command, such as /quit.
chat-slash-nothing = { $command } does nothing here.
# Said when a command is sent as a message. $command is the slash command, such as /mode. Keep "notchling session command" as it is.
chat-slash-use-command = { $command } is a command, not a message: run it with notchling session command.
# Said in a chat when the command is typed. $command is the slash command, such as /model. The Model Picker is under the reply box.
chat-slash-pick-model = { $command }: use the model picker below.
# Said in a chat when the command is typed. $command is the slash command, such as /effort. The Effort Picker is under the reply box.
chat-slash-pick-effort = { $command }: use the effort picker below.
# Said in a chat when the command is typed. $command is the slash command, such as /mode. The Mode Picker is under the reply box.
chat-slash-pick-mode = { $command }: use the mode picker below.
chat-read-only = Read only here. Reply where the session runs.
# Why the reply box is off for a conversation that lives in the Antigravity app while Notchling has no channel into the app. The quoted words are a choice under Settings > Agents.
chat-agy-reply-in-app = This conversation is in the { -brand-antigravity } app. Choose "{ -brand-antigravity } app (full)" in Settings > Agents to reply.
chat-session-exited = This session has exited.
# $message is the reason, given by the tool.
chat-change-failed = Couldn't change it: { $message }
chat-drop-hint = Drop to add to your reply

## Pickers

chat-model-placeholder = Model
chat-effort-placeholder = Effort
chat-more-models = More Models
chat-model-tip = The model this session uses. Pick another to switch it (like /model in the terminal).
chat-effort-tip = How hard the model thinks. Pick another to switch it (like /effort in the terminal, which also makes it the default for new sessions).
chat-no-efforts = This model has no effort levels
chat-effort-extra-high = Extra High
# $model is the name of the model whose price is used.
chat-priced-as = Priced as { $model } until { -brand-notchling } knows this model
chat-codex-model-tip = The model this { -brand-codex } session's next turns use. { -brand-codex } Default follows { -brand-codex }'s own setting.
chat-codex-effort-tip = How hard the model reasons on this session's next turns.
chat-default-model = Default Model
chat-pick-model-first = Pick a model first.
chat-agy-not-started = Your first message starts the session; then this can be picked here.
chat-agy-opening = { -brand-antigravity } is still opening this session.
chat-agy-in-app = This conversation is in the { -brand-antigravity } app: change its model and effort there.
# $name is the option's name, such as Model.
chat-agy-option-tip = { $name } for this session's next turns.

## Activity line

# $count is how many background commands run.
chat-shells-running = { $count ->
    [one] { $count } background command running
   *[other] { $count } background commands running
}
# $minutes and $seconds are whole numbers.
chat-stats-minutes = { NUMBER($minutes) }m { NUMBER($seconds) }s
# $time is how long the turn has run, such as 12s, and $count the tokens received, such as 1.2k.
chat-stats-tokens = { $time } · ↓ { $count } tokens
# What a step is doing now. $rest is the rest of the step's title, such as a file name.
chat-doing-ran = Running { $rest }
chat-doing-read = Reading { $rest }
chat-doing-edited = Editing { $rest }
chat-doing-wrote = Writing { $rest }
chat-doing-searched-web = Searching the web for { $rest }
chat-doing-searched = Searching for { $rest }
chat-doing-found = Finding files matching { $rest }
chat-doing-used = Using { $rest }
chat-doing-command = Running a command
chat-thinking = Thinking…
chat-writing = Writing…

## Questions and permissions

chat-allowing = Allowing…
chat-allowing-always = Allowing, and not asking again…
chat-denying = Denying…
chat-allowing-typing = Allowing… typing it into the session, a few seconds
chat-allowing-always-typing = Allowing, and not asking again… a few seconds
chat-denying-typing = Denying… typing it into the session, a few seconds
chat-allowed = Allowed
chat-allowed-always = Always allowed
chat-denied = Denied
# $verb is Allowed or Denied and $tool the tool's name, such as Bash.
chat-decision-tool = { $verb }: { $tool }
# $subject is the file or command the decision was about.
chat-decision-tool-subject = { $verb }: { $tool } { $subject }
chat-already-answered = Already answered in the terminal: { $tool }
chat-already-answered-subject = Already answered in the terminal: { $tool } { $subject }
# $said is the reason, without its final full stop.
chat-may-have-reached = { $said }. It may still have reached the session: look before sending again.
# Shown when an answer to a question or permission got no reply because the Mac is busy.
chat-busy-may-have-reached = Notchling is busy. Your answer may still have reached the session: look before answering again.
# Replaces "Answer it in the terminal" when the question card is already on screen.
chat-answer-above = Answer it above
chat-not-answered = Not answered
# Shown when the session's question closed before the picked answer reached it; the pick is shown below it.
chat-question-closed = The question closed before your answer reached it
# Button that sends the answer that could not be picked as a normal message to the session.
chat-send-as-message = Send as Message
# One line of an answer sent as a message, for a card with several questions. $question is the question, $answer what was picked; keep a separator between them.
chat-picked-for = { $question }: { $answer }
# An answer sent as a message whose text starts with / or !, so the session reads it as text and not as a command. $answer is the answer.
chat-answer-said = Answer: { $answer }
# $step is the question's number and $total how many questions there are.
chat-step-of = { NUMBER($step) } of { NUMBER($total) }
chat-pick-any = Pick any that apply
chat-claude-asks = { -brand-claude } asks
# $label is the option of the session's dialog that was picked.
chat-dialog-chose = Answered: { $label }
# $label is the option that was picked in a dialog the session no longer shows.
chat-dialog-chose-gone = Already answered in the terminal
chat-dialog-dismiss = Dismiss
chat-dialog-dismissed = Dismissed in the terminal
chat-type-something-else = Type something else…
chat-next = Next
chat-submit = Submit
chat-allow = Allow
chat-allow-this-time = This time only
chat-allow-always = Always allow this
chat-allow-always-note = Don't ask again for this
chat-deny = Deny
chat-deny-note = { -brand-claude } tries something else
chat-permission-needed = Permission needed
# $tool is the tool's name, such as Bash.
chat-wants-to-use = { -brand-claude } wants to use { $tool }
# $description is what the command does, in Claude's words.
chat-wants-to-run = { -brand-claude } wants to run: { $description }
# $tool is the tool's name and $description what it does, in Claude's words.
chat-wants-to-use-for = { -brand-claude } wants to use { $tool }: { $description }
chat-show-all = Show all
chat-show-less = Show less

## Second opinions

chat-second-opinion-tip = Second Opinion: ask { -brand-codex } or { -brand-antigravity } to review this
chat-no-store = Second opinions need the app's own data folder, not a fixture
chat-second-opinion = Second Opinion
# $name is the file the opinion is about.
chat-second-opinion-of = Second Opinion: { $name }
# $tool is the reviewing tool and $subject what it reviews.
chat-opinion-running = { $tool } is reviewing { $subject }
chat-opinion-done = { $tool } on { $subject }
chat-opinion-failed = { $tool } couldn't review { $subject }
chat-opinion-cancelled = { $tool } on { $subject }, cancelled
chat-opinion-cancelled-early = Cancelled before it answered.

## Tasks

chat-tasks-hide = Hide the tasks until the list changes
# $subject is the task being worked on.
chat-tasks-now = Now: { $subject }
chat-tasks-all-done = All done

## Details Panel

# The Details Panel's section titles.
chat-details-tasks = Tasks
chat-details-session = Session
chat-details-subagents = Subagents
chat-details-shells = Shells
chat-details-git = Git
chat-details-checks = Checks

# The Details Panel section listing the permissions for one session to message another without asking each time.
chat-access-title = Message Access
# Under another session's name in that section: the open session may send messages to it.
chat-access-sends = This session can message it
# Under another session's name in that section: it may send messages to the open session.
chat-access-receives = It can message this session
# When that permission ends, under an hour away. $count is whole minutes.
chat-access-ends-minutes = { $count ->
    [one] Ends in { $count } minute
   *[other] Ends in { $count } minutes
}
# When that permission ends, under two days away. $count is whole hours.
chat-access-ends-hours = { $count ->
    [one] Ends in { $count } hour
   *[other] Ends in { $count } hours
}
# When that permission ends, two days or more away. $count is whole days.
chat-access-ends-days = { $count ->
    [one] Ends in { $count } day
   *[other] Ends in { $count } days
}
# Button beside one permission in that section: stop it now, so the next message asks again.
chat-access-end = End
# The last answer of Gate on Stop for this session: the project's fast checks run when the agent ends its turn.
chat-gate-passed = Checks passed
chat-gate-unchanged = No files changed, checks not run
chat-gate-running = Checks still running
chat-gate-skipped = Checks not run
# $attempt is how many times in a row the checks failed in this turn.
chat-gate-failed = Checks failed · Attempt { NUMBER($attempt) }
# $attempts is how many times the agent tried before the gate let it stop.
chat-gate-gave-up = Checks failed · Gave up after { NUMBER($attempts) }
# $done is how many tasks are finished and $total how many there are.
chat-details-tasks-progress = Tasks { NUMBER($done) }/{ NUMBER($total) }
chat-details-tasks-counted = Tasks · { NUMBER($done) }/{ NUMBER($total) }
# A section title with a count. $name is the section's title and $count a whole number written already.
chat-details-running = { $name } · { $count } running
chat-details-total = { $name } · { $count }
chat-details-no-tasks = No tasks
chat-details-nothing-read = Nothing read yet
chat-details-none-started = None started
chat-details-none-running = None running
# $count is how many more rows the button loads.
chat-details-load-more = Load { $count } More
# $input and $output are token counts such as 15.4k.
chat-details-tokens = { $input } in · { $output } out
# $tokens is a token count such as 3.1k and $share the percent of the input that was cached.
chat-details-cached = { $tokens } cached ({ $share }%)
# $count picks the form; $text is the same number written plainly.
chat-details-turns = { $count ->
    [one] { $text } turn
   *[other] { $text } turns
}
chat-details-commands = { $count ->
    [one] { $text } command
   *[other] { $text } commands
}
chat-status-running = Running
chat-status-failed = Failed
chat-status-stopped = Stopped
chat-status-not-running = Not running
# Status of a delegated job in the Details Panel that finished with a reply, but the project's checks failed after it, so the caller still has to run and fix them.
chat-status-done-needs-checks = Done · needs checks
# A running background shell command, with how long it has run. $n is whole minutes, $hours and $days are whole hours and days.
chat-shell-running-minutes = Running { NUMBER($n) } min
chat-shell-running-hours = Running { NUMBER($hours) } h { NUMBER($minutes) } min
chat-shell-running-days = Running { NUMBER($days) } d { NUMBER($hours) } h
# The button under a running shell command that ends the processes writing its output.
chat-shell-stop = Stop
# The hint under a running shell command after Stop could not end every process writing its output.
chat-shell-left = Couldn't stop everything. Ask the agent, or end it in Terminal.
# The hint under a running shell command that is probably waiting for nothing.
chat-shell-stuck-itself = Looks stuck: it waits for a process that is itself
chat-shell-stuck-loop = Looks stuck: a wait loop that has run over 30 min
# The hint under a running shell command that has used no CPU and written no output for a while. $n is whole minutes.
chat-shell-no-progress = No progress for { NUMBER($n) } min

## Details Panel, Git

chat-git-detached-at = Detached at { $head }
chat-git-detached = Detached HEAD
chat-git-no-branch = No branch
chat-git-more-not-shown = More files not shown
# $count is the number of files cut off, with a plus when git cut its own list.
chat-git-hidden = { $count } more files not shown
# $upstream is the branch being followed.
chat-git-up-to-date = { $upstream } · up to date
# $ahead and $behind are commit counts written already.
chat-git-ahead = { $upstream } · { $ahead } ahead
chat-git-behind = { $upstream } · { $behind } behind
chat-git-ahead-behind = { $upstream } · { $ahead } ahead, { $behind } behind
chat-git-no-uncommitted = No uncommitted changes
chat-git-no-changes = No changes
# $base is the branch the changes are measured against.
chat-git-vs-base = vs { $base }

## Details Panel, Changes

chat-changes-title = Changes
chat-changes-untracked = Untracked
# $folder is the file's folder and $what says Changes or Untracked.
chat-changes-subtitle = { $folder } · { $what }
chat-changes-large = Large diff
chat-changes-close = Close
chat-changes-open-in-panel = Open in File Panel
chat-changes-filter-placeholder = Filter files
chat-changes-compare-against = Compare Against
chat-changes-reading-branches = Reading the branches…
chat-changes-no-branches = There are no other branches.
chat-changes-nothing = Nothing to compare.
chat-changes-no-changes-base = No changes against the base.
chat-changes-no-match = No files match.
chat-changes-reading = Reading the changes…
chat-changes-none-to-show = There are no changes to show.
chat-changes-truncated = Only the first part of this diff is shown.
chat-changes-unreadable = The diff came back unreadable.
# $count picks the form; $text is the same number written plainly.
chat-changes-file-count = { $count ->
    [one] { $text } file
   *[other] { $text } files
}
# $files is the file count line and $count the files not yet committed.
chat-changes-uncommitted = { $files } · { $count } uncommitted

## Details Panel, Branches

# $files is the file count line; a branch without a folder has no uncommitted files to count.
chat-changes-committed-only = { $files } · Committed work only
chat-git-this-session = this session
# $count is the number of uncommitted files, with a plus when git cut its own list.
chat-git-uncommitted = { $count } uncommitted
# $age is how long ago, already written.
chat-git-last-ago = last { $age } ago
chat-git-last-now = last just now
# $upstream is the branch being followed, or its remote when the names match.
chat-git-even-with = even with { $upstream }
# $count is a commit count written already.
chat-git-to-push = { $count } to push
chat-git-only-behind = { $count } behind
chat-git-push-and-behind = { $ahead } to push, { $behind } behind
chat-git-no-upstream = no upstream
chat-git-upstream-gone = upstream gone
chat-git-base-ahead = { $count } ahead
chat-git-base-ahead-behind = { $ahead } ahead, { $behind } behind
# $age is how long it has been running, already written.
chat-git-running-for = running { $age }
# $count is how many more sessions or agents work in the same folder.
chat-git-more-matches = +{ $count }
chat-git-needs-input = needs input
chat-git-folder-missing = folder missing
chat-git-no-common = no common history
# $default is the main branch's name; $count picks the form; $text is the same number written plainly.
chat-git-default-and = { $count ->
    [one] { $default } and { $text } branch
   *[other] { $default } and { $text } branches
}
chat-git-other-branches = { $count ->
    [one] { $text } other branch
   *[other] { $text } other branches
}
# $rest is the other branches line that follows.
chat-git-more-worktrees = { $count ->
    [one] { $text } more worktree · { $rest }
   *[other] { $text } more worktrees · { $rest }
}
# Alone when no other branch is left to count.
chat-git-more-worktrees-only = { $count ->
    [one] { $text } more worktree
   *[other] { $text } more worktrees
}
chat-branches-title = Branches
chat-branches-tab-working = Working
chat-branches-tab-not-merged = Not Merged
chat-branches-tab-merged = Merged
# $tab is the tab's name and $count the number of branches in it.
chat-branches-tab-count = { $tab } ({ $count })
chat-branches-filter = Filter Branches
chat-branches-worktrees = Worktrees
chat-branches-no-worktree = No Worktree
chat-branches-main-checkout = main checkout
chat-branches-local = local
chat-branches-github-only = GitHub only
# $remote is the remote's name.
chat-branches-remote-only = { $remote } only
# $name is the session's title and $state says running, needs input or idle.
chat-branches-session = “{ $name }” { $state }
chat-branches-state-running = running
chat-branches-state-idle = idle
# $age is how long ago, already written; $subject is the commit's first line.
chat-branches-last-commit = last commit { $age } ago
chat-branches-last-commit-subject = last commit { $age } ago “{ $subject }”
chat-branches-last-commit-now = last commit just now
chat-branches-last-commit-now-subject = last commit just now “{ $subject }”
# $base is the branch it is merged into.
chat-branches-merged-into = merged into { $base }
chat-branches-not-merged = not merged
chat-branches-detached = detached
# $age is how long ago the remotes were fetched, already written.
chat-branches-fetched = Remote branches as of { $age } ago
chat-branches-fetched-now = Remote branches as of just now
chat-branches-never-fetched = Never fetched
chat-branches-reading = Reading the branches…
chat-branches-cant-read = Can't read the branches.
chat-branches-no-other-worktrees = No other worktrees.
chat-branches-empty = No branches here.
chat-branches-no-match = No branches match.
chat-branches-truncated = Not all branches are shown.
chat-branches-changes = Changes
chat-branches-open-session = Open Session

## Window

chat-window-hide-details = Hide the session details
chat-window-show-details = Show the session details: branch, model, tokens, tasks, files changed
chat-window-no-session = No session selected
# The tools' names as the header and the sheets write them.
chat-tool-claude-code = { -brand-claude-code }
chat-tool-codex = { -brand-codex }
chat-tool-antigravity = { -brand-antigravity }
# $tool is the tool's name and $host the machine the session runs on.
chat-header-host = { $tool } · { $host }
# $model is the name of the model whose context window is used.
chat-window-model-note = Window as { $model } until { -brand-notchling } knows this model

## File and page panels

chat-panel-file-gone = This file is gone.
# Said when a link in Chat is clicked. $file is the path the link names.
chat-link-file-missing = There’s no file at { $file }.
chat-panel-file-unreadable = This file can't be read.
# $folder is the folder the file is in.
chat-panel-file-cut-subtitle = { $folder } · first 1 MB shown
chat-panel-saved-copy = Saved copy
# $date is the day the page was saved, such as Nov 9.
chat-panel-saved-copy-date = Saved copy · { $date }
chat-panel-live = Live on claude.ai
chat-panel-artifact = Artifact
chat-panel-no-pages-folder = There is no pages folder here.
chat-panel-not-a-page = Not a page.
chat-panel-opening-live = Opening the page on claude.ai…
chat-panel-opening-page = Opening the page…
chat-panel-opening-saved = Opening the saved copy…
chat-panel-file-empty = This file is empty.
chat-panel-picture-unshown = Can't show this picture.
chat-panel-file-unshown = Can't show this file here.
chat-panel-open-default = Open in Default App
chat-panel-file-cut = Only the first 1 MB is shown. Open it in its app to read the rest.
chat-panel-reload = Reload the page
chat-panel-open-browser = Open in Browser
chat-panel-show-in-finder = Show in Finder
chat-panel-show-folder = Show this page's folder in Finder
chat-panel-close = Close
chat-panel-copy-path = Copy Path
chat-panel-edit = Edit File
chat-panel-save = Save (⌘S)
chat-panel-revert = Revert
chat-panel-show-values = Show Values
chat-panel-hide-values = Hide Values
chat-panel-edit-saved = Saved.
chat-panel-edit-unsaved = Edited, not saved.
chat-panel-edit-changed = This file changed on disk since you opened it.
chat-panel-edit-overwrite = Save Anyway
chat-panel-edit-reload = Reload
chat-panel-edit-too-big = Only text files up to 1 MB can be edited here.
chat-panel-edit-binary = This isn't a text file, so it can't be edited here.
chat-panel-edit-gone = This file is gone.
chat-panel-edit-no-folder = Couldn't save: this file has no folder.
chat-panel-edit-no-permission = Couldn't save: you don't have permission to change this file.
chat-panel-edit-write-failed = Couldn't save the file.
chat-panel-edit-done = Done
chat-panel-edit-show-to-edit = Press the eye to show the values and edit them.
chat-panel-edit-leave = This file has changes you haven't saved.
chat-panel-edit-leave-save = Save
chat-panel-edit-leave-discard = Discard
chat-panel-edit-leave-keep = Keep Editing
chat-panel-edit-draft = You have changes to this file from when Chat was closed.
chat-panel-edit-draft-restore = Restore
chat-panel-drop-open = Drop to Open
chat-panel-drop-folder = Folders can't be opened here. Drop a file.
# $line and $column say where the JSON stops making sense.
chat-panel-json-invalid = Not valid JSON (line { $line }, column { $column }). Showing the text as it is.
# $count is how many of the file's last lines are shown.
chat-panel-jsonl-shown = Showing the last { $count } lines
chat-panel-load-more = Load More
chat-panel-loading = Loading…
chat-panel-line-cut = This line is cut at 256 KB.
chat-panel-back-to-details = Back to Details

## Terminal panel

# $n is the terminal's number.
chat-terminal-tab = Terminal { $n }
chat-terminal-new = New Terminal
chat-terminal-minimize = Minimize: back beside the conversation
chat-terminal-expand = Expand: over the conversation too
chat-terminal-close = Close the terminal (its shells keep running)
chat-terminal-ended = Process ended
chat-terminal-button-tip = Terminal: a shell in this session's folder
# $program is the shell that did not start and $error the reason.
chat-terminal-start-failed = Couldn't start { $program }: { $error }

# Shown under the composer and returned by the session commands when a session's folder was deleted or moved. $path is the folder.
chat-folder-gone = This session's folder is gone: { $path }

# The session row's second line when its folder is gone.
chat-folder-missing-row = Folder missing

# One line above the reply box while a picture is in it: Notchling Agent sends pictures only to models it knows can read them, and the chosen one isn't one of them. It doesn't block sending.
chat-pictures-not-sent = Pictures aren't sent to this model.

# The first line of a terminal that opened in the home folder because the session's folder is gone. $path is the folder.
chat-terminal-folder-gone = This session's folder is gone: { $path }. This terminal opened in your home folder.

## Simulator panel

chat-sim-name = Simulator
chat-sim-zoom-out = Zoom Out
chat-sim-zoom-fit = Fit to the Panel
chat-sim-zoom-actual = Actual Size
chat-sim-zoom-in = Zoom In
chat-sim-booted = Booted
chat-sim-none = None
chat-sim-available = Available (will boot)
chat-sim-shut-down = Shut Down
# $device is the simulator's name.
chat-sim-shut-down-device = Shut Down { $device }
chat-sim-add = Add Simulator…
chat-sim-add-media = Add Photos or Videos…
chat-sim-open = Open in Simulator
chat-sim-detach = Detach Simulator
chat-sim-new = New Simulator
chat-sim-cancel = Cancel
chat-sim-create = Create and Boot
chat-sim-looking = Looking for a simulator…
chat-sim-waiting = Waiting for the screen…
chat-sim-none-running = No simulator is running
chat-sim-choose = Choose a Simulator
chat-sim-clear = Clear
chat-sim-add-to-reply = Add to Reply
chat-sim-home = Home
chat-sim-rotate = Rotate
chat-sim-shot-tip = Save a screenshot to the Desktop
chat-sim-stop-recording-tip = Stop recording and save the video to the Desktop
chat-sim-record-tip = Record the screen to a video on the Desktop
chat-sim-annotate-tip = Annotate: draw on the screen and add it to the reply
chat-sim-button-tip = iOS Simulator: its screen, live
# $error is the reason, given by the system.
chat-sim-list-failed = Couldn't list simulators: { $error }
# $device is the simulator's name.
chat-sim-booting = Booting { $device }…
chat-sim-boot-failed = Couldn't boot it: { $error }
chat-sim-shutting-down = Shutting down { $device }…
chat-sim-shut-down-failed = Couldn't shut it down: { $error }
chat-sim-reading-runtimes = Reading the runtimes…
chat-sim-no-runtime = No iOS runtime is installed (Xcode > Settings > Components)
# $name is the name given to the new simulator.
chat-sim-making = Making { $name }…
chat-sim-make-failed = Couldn't make it: { $error }
chat-sim-adding-photos = Adding to { $device }'s Photos…
chat-sim-added-one = Added to Photos
# $count is how many files were added.
chat-sim-added-many = Added { $count } to Photos
chat-sim-add-failed = Couldn't add them: { $error }
# $file is the name of the file that was saved.
chat-sim-saved = Saved { $file }
chat-sim-screenshot-failed = Couldn't take the screenshot: { $error }
chat-sim-recording = Recording…
chat-sim-record-failed = Couldn't record: { $error }
chat-sim-saving-recording = Saving the recording…
chat-sim-recording-unfinished = The recording didn't finish
chat-sim-annotate-note = Draw on the screen, then Add to Reply
chat-sim-annotation-added = Added to the reply
chat-sim-save-failed = Couldn't save it: { $error }

## Sheets: New Session

chat-sheet-new-session = New Session
chat-sheet-account = Account
chat-sheet-folder = Folder
chat-sheet-choose-folder = Choose Folder…
chat-sheet-choose = Choose
chat-sheet-start = Start Session
chat-sheet-trust-start = Trust Folder and Start
chat-sheet-no-accounts-lane = No accounts to make a lane with
chat-sheet-no-accounts-switch = No accounts to switch
chat-sheet-main-login = Main login
chat-sheet-lane = Lane
chat-sheet-opens-lane = Opens a lane
chat-sheet-in-use = In use
# A switch in New Session for a Claude Code session: start it with Claude in Chrome turned on.
chat-sheet-use-chrome = Use { -brand-chrome }
# $tool is the tool whose account it switches.
chat-sheet-switches = Switches { $tool }
# $host is the tool's name.
chat-sheet-draft-name = New { $host } Session
chat-sheet-draft-label = New
# The Sidebar row of a New Session draft whose first message hasn't been sent yet.
chat-sheet-draft-not-started = Not started
chat-sheet-untrusted = { -brand-claude-code } hasn't trusted this folder yet.
chat-sheet-starting = Starting…
chat-sheet-trusting = Trusting the folder…
# $account is the account's name, $detail what it does and $folder the folder's name.
chat-sheet-chosen = { $account } ({ $detail }) in { $folder }
chat-sheet-pick = Pick an account and a folder.
chat-sheet-trust-title = Trust This Folder?
# $folder is the folder that is not trusted yet.
chat-sheet-trust-text = { -brand-claude-code } hasn't trusted { $folder } yet. Trust Folder and Start accepts { -brand-claude-code }'s “Do you trust this folder?” prompt for it, as running claude there would, then starts the session.

## Sheets: New Session, Notchling Agent

# Section title and row names in New Session for a Notchling Agent session. An endpoint is a model server's address saved in Accounts.
chat-sheet-agent-add-endpoint = Add Endpoint…
chat-sheet-agent-add-detail = Opens Accounts
chat-sheet-agent-default = Default endpoint
chat-sheet-agent-model = Model
chat-sheet-agent-mode = Mode
chat-sheet-agent-network = Network
chat-sheet-agent-network-detail = Let commands the agent runs reach the network
chat-sheet-agent-mode-full = Full
chat-sheet-agent-mode-plan-detail = Reads and plans, changes nothing
chat-sheet-agent-mode-ask-detail = Asks before it edits or runs a command
chat-sheet-agent-mode-edits-detail = Edits files freely, asks before commands
chat-sheet-agent-mode-full-detail = Never asks
# The Auto mode in the New Session sheet: a reviewer model answers what would ask, and risky calls still ask the user.
chat-sheet-agent-mode-auto = Auto
chat-sheet-agent-mode-auto-detail = A reviewer model decides, risky calls ask you
# Shown under the mode list while Full is picked.
chat-sheet-agent-full-warning = Full mode edits files and runs commands without asking.
# The message and the button of the second press that starts a session in Full mode.
chat-sheet-agent-full-confirm = Full mode never asks before it edits files or runs commands. Start anyway?
chat-sheet-agent-full-start = Start in Full Mode
# Shown when the endpoint has listed no models yet, above the field that takes a model's name.
chat-sheet-agent-no-models = This endpoint lists no models. Type the name of one.
# The field above the model list. It finds a model in the list, or takes the name of a model that the list leaves out.
chat-sheet-agent-model-find = Find a model or type its name
# Under the model list when the endpoint has more models than the sheet shows. $count is how many more.
chat-sheet-agent-model-more = { $count ->
    [one] { $count } more model. Type to find it.
   *[other] { $count } more models. Type to find one.
}
# The row that takes the typed name. $model is that name.
chat-sheet-agent-model-use = Use “{ $model }”
chat-sheet-agent-model-use-detail = Not in the endpoint's list. Notchling asks the endpoint first.
# In that row while Notchling asks. $endpoint is the endpoint's name.
chat-sheet-agent-model-checking = Asking { $endpoint }…
# The endpoint doesn't take the typed model. $endpoint is its name and $text its own answer.
chat-sheet-agent-model-said = { $endpoint } answered: { $text }
# The endpoint can't run the typed model now, for example because it is busy or wants payment. $endpoint is its name and $text its own answer.
chat-sheet-agent-model-busy = { $endpoint } can't run this model now: { $text }
# The endpoint doesn't take the typed model and gave no reason. $endpoint is its name and $model the model.
chat-sheet-agent-model-refused = { $endpoint } didn't take { $model }.
# Under the model box in New Session. $endpoint is the endpoint's name, $model the model's name the user typed. The endpoint's address was edited while the model was being tried.
chat-sheet-agent-model-changed = { $endpoint } changed while { $model } was being checked. Check it again.
chat-sheet-agent-no-endpoints = No endpoints yet. Add one to start a session.
chat-sheet-agent-untrusted = Notchling Agent hasn't trusted this folder yet.
# $folder is the folder that is not trusted yet.
chat-sheet-agent-trust-text = Notchling Agent hasn't trusted { $folder } yet. Trust Folder and Start lets it load the folder's instructions, skills, MCP servers and saved rules, then starts the session.
# $endpoint is the endpoint's name, $model the model and $folder the folder's name.
chat-sheet-agent-chosen = { $endpoint } · { $model } in { $folder }
chat-sheet-agent-pick = Pick an endpoint, a model and a folder.

## Sheets: Second Opinion

chat-sheet-default = Default
chat-sheet-run = Run
chat-sheet-close = Close
chat-sheet-prompt = Prompt

## Sheets: Rename Session

chat-rename-sheet-title = Rename Session
chat-rename-sheet-hint = Chat, the notch, search and the phone show this name. Leave it empty to use the tool's own title.
chat-rename-placeholder = Session name
chat-rename-save = Save
chat-rename-failed = Couldn't rename the session: { $error }

## Ask cards

# The line above an Ask card: who asks. A session's own question and one of its subagents' read differently.
chat-ask-main = This session asks
chat-ask-unknown = This session or one of its subagents
chat-ask-subagent = A subagent
chat-ask-codex = { -brand-codex } job
chat-ask-antigravity = { -brand-antigravity } job
# $head and $tail are two parts of the card's header line.
chat-ask-join = { $head } · { $tail }
# How long a question has waited. $n is whole minutes or whole hours; min stands for minutes and h for hours.
chat-ask-waited-now = just now
chat-ask-waited-minutes = waited { NUMBER($n) } min
chat-ask-waited-hours = waited { NUMBER($n) } h
# Who answered a question.
chat-ask-by-mac = Mac
chat-ask-by-phone = Phone
chat-ask-by-main = main session
# The one line a closed Ask card keeps. $by is who answered and $answer is the answer, cut when long.
chat-ask-answered = Answered
chat-ask-answered-by = Answered · { $by }
chat-ask-answered-with = Answered · { $by }: { $answer }
chat-ask-dismissed = Dismissed
chat-ask-expired = No answer in time
chat-ask-gone = Stopped waiting
# The note when another answer was taken first. $by is who answered.
chat-ask-already = Already answered
chat-ask-already-by = Already answered · { $by }
# The box and buttons on an open Ask card.
chat-ask-type-answer = Type an answer…
chat-ask-send = Send
chat-ask-dismiss = Dismiss

# The /chrome command and the Use Chrome menu item: what Chat shows while it turns Chrome on or off for a session.
chat-chrome-use = Use { -brand-chrome }
chat-chrome-suggest-on = Turn on { -brand-chrome } for this session
chat-chrome-suggest-off = Turn off { -brand-chrome } for this session
chat-chrome-title = { -brand-chrome } for This Session
chat-chrome-turning-on = Turning on { -brand-chrome }… the session restarts if it has to, and the conversation is kept
chat-chrome-turning-off = Turning off { -brand-chrome }… the session restarts if it has to, and the conversation is kept
chat-chrome-restarting-on = Turning on { -brand-chrome }… restarting the session, the conversation is kept
chat-chrome-restarting-off = Turning off { -brand-chrome }… restarting the session, the conversation is kept
chat-chrome-connecting = Connecting to { -brand-chrome }…
chat-chrome-next-turn-on = { -brand-chrome } will be on from the next turn
chat-chrome-next-turn-off = { -brand-chrome } will be off from the next turn
chat-chrome-wait-turn = Waiting for the turn to end
chat-chrome-wait-box = Waiting for the message box to empty
chat-chrome-wait-question = Waiting for the open question to be answered
chat-chrome-already-on = { -brand-chrome } is on for this session
chat-chrome-is-on = { -brand-chrome } is on
chat-chrome-is-off = { -brand-chrome } is off
chat-chrome-already-off = { -brand-chrome } is already off for this session
chat-chrome-needs-you = { -brand-chrome } needs a hand
chat-chrome-status = Status
chat-chrome-status-on = On for this session
chat-chrome-status-off = Off for this session
chat-chrome-status-unknown = Not known yet
chat-chrome-tasks = { $count ->
    [one] A background task is running. Restarting the session stops it.
   *[other] { $count } background tasks are running. Restarting the session stops them.
}
chat-chrome-tasks-unknown = Notchling can't tell whether this session has background work. Restarting the session stops any.
chat-chrome-restartable = { -brand-chrome } can only be changed for sessions Notchling can restart.
chat-chrome-no-extension = The Claude in { -brand-chrome } extension isn't installed. Install it from the { -brand-chrome } Web Store, then sign in with the Claude account this session uses.
chat-chrome-not-connected = The extension isn't connected. Open { -brand-chrome }, check that the Claude in { -brand-chrome } extension is on and signed in to the same Claude account as this session, then try again.
chat-chrome-mcp-off = Claude in { -brand-chrome } is turned off in this session's tools. Open the terminal and use /chrome there to turn it on.
chat-chrome-unavailable = This version of Claude Code has no /chrome command. Update Claude Code, then try again.
chat-chrome-busy-turn = The turn didn't end in time. Try again when it has.
chat-chrome-busy-box = The message box still holds text. Send or clear it, then try again.
chat-chrome-busy-question = A question is still open in the session. Answer it, then try again.
# $text is Claude Code's or Notchling's own words for what went wrong.
chat-chrome-failed = { $text }
chat-chrome-help-title = Good to Know
chat-chrome-help-install = Install the Claude in { -brand-chrome } extension from the { -brand-chrome } Web Store.
chat-chrome-help-account = Sign in to the extension with the same Claude account this session uses.
chat-chrome-help-profiles = Several { -brand-chrome } profiles with the extension can confuse it: keep it in one profile.
chat-chrome-try-again = Try Again
chat-chrome-turn-on = Turn On
chat-chrome-turn-on-anyway = Turn On Anyway
chat-chrome-turn-off = Turn Off
chat-chrome-turn-off-anyway = Turn Off Anyway
chat-chrome-open-terminal = Open Terminal

# The Reload Session menu item and its card: restarts a session's process with the same conversation, to pick up new tools, settings, skills and hooks.
chat-reload-item = Reload Session
chat-reload-title = Reload Session
chat-reload-lead = Reloads the session to pick up new tools. The conversation is re-read.
chat-reload-cost = Reloads the session to pick up new tools. The conversation is re-read: { $tokens } tokens, about { $cost } on { $model }.
chat-reload-tokens = Reloads the session to pick up new tools. The conversation is re-read: { $tokens } tokens.
chat-reload-reload = Reload
chat-reload-cancel = Cancel
chat-reload-cancel-reload = Cancel Reload
chat-reload-close = Close
chat-reload-try-again = Try Again
chat-reload-copy = Copy Command
chat-reload-wait-turn = Waiting for the turn to end…
chat-reload-wait-dialog = Waiting for the open question to be answered…
chat-reload-wait-tasks = { $count ->
    [one] 1 background command running: reload when it finishes? The conversation is kept.
   *[other] { $count } background commands running: reload when they finish? The conversation is kept.
}
chat-reload-wait-note = The session reloads on its own once it can. Cancel to leave it as it is.
chat-reload-row = Reloading…
chat-reload-starting = Starting the reload…
chat-reload-cancelling = Cancelling the reload…
chat-reload-working = Reloading… the conversation is kept
chat-reload-done = Session reloaded
chat-reload-done-new = Session reloaded. It continues as a new session id.
chat-reload-busy-turn = The turn didn't end in time. Try again when it has.
chat-reload-busy-dialog = A question is still open in the session. Answer it, then try again.
chat-reload-busy-tasks = Background work was still running. Try again when it has finished.
chat-reload-tasks-unknown = Notchling can't tell whether this session has background work. Reloading the session stops any.
chat-reload-failed = { $text }
chat-reload-terminal = This session runs in a terminal Notchling didn't start, so it can't restart it. Quit the session there, then run this in the same folder:
chat-reload-terminal-command = claude --resume { $id }

# The tooltip of the ⋯ button in Chat's session header: it opens the same menu as a right click on the session's row.
chat-session-menu-tip = Session Menu

# Strip above the reply box when the session's agent is stopped on a card. $title is what the card asks.
chat-blocked-strip = Waiting for your answer: { $title }. Replies here go to the agent, not the card.
# Button on that strip: opens the card in the Inbox.
chat-blocked-open = Open Card

## What's New

# The title of the What's New sheet, and the tooltip of the version number beside the ? button that opens it. Title Case.
chat-whats-new-title = What's New
chat-whats-new-tip = What's New

# The titles of the groups of notes in the What's New sheet: what was added, what got better, what was fixed, taken away, marked for removal, and made safer. More holds notes with no group.
chat-whats-new-new = New
chat-whats-new-improved = Improved
chat-whats-new-fixed = Fixed
chat-whats-new-removed = Removed
chat-whats-new-deprecated = Deprecated
chat-whats-new-security = Security
chat-whats-new-more = More

# Title above the folded list of earlier versions in the What's New sheet. Title Case.
chat-whats-new-older = Older Versions

# Shown in the What's New sheet when the app has no notes at all.
chat-whats-new-none = No notes yet.

# Button at the foot of the What's New sheet: opens the full list of changes on GitHub. Title Case.
chat-whats-new-changelog = Full Changelog

## Notchling Agent sessions

# Shown when a new Notchling Agent session can't start because the most it keeps open at once are all working. { $count } is that number.
chat-agent-sessions-running = { $count } sessions are running

## The list of notchling sessions in the terminal

# Last line of notchling sessions in the terminal, when the list was too long to send whole. $count is the number of finished sessions that are missing from it.
chat-sessions-left-out = { $count ->
    [one] The oldest finished session is not listed: the list is too long.
   *[other] The { NUMBER($count) } oldest finished sessions are not listed: the list is too long.
}

# Menu item that opens the sheet to add an MCP server to Claude Code. Also the button in the Details Panel and Settings.
chat-mcp-add-menu = Add MCP Server…
# Shown when a session's tool can't add MCP servers from Chat.
chat-mcp-add-unavailable = This provider doesn’t add MCP servers from Chat.
# Title of the sheet that adds an MCP server to Claude Code.
chat-mcp-add-title = Add MCP Server
# Heading over the one-click servers (presets) in the Add MCP Server sheet.
chat-mcp-presets = Quick Add
# Name of a preset MCP server (a company's product). Keep the product name.
chat-mcp-preset-notion = Notion
# Name of a preset MCP server (a company's product). Keep the product name.
chat-mcp-preset-linear = Linear
# Name of a preset MCP server (a company's product). Keep the product name.
chat-mcp-preset-sentry = Sentry
# Name of a preset MCP server (a company's product). Keep the product name.
chat-mcp-preset-atlassian = Atlassian
# Name of a preset MCP server (a company's product). Keep the product name.
chat-mcp-preset-asana = Asana
# Heading over the form to add any MCP server by hand.
chat-mcp-custom = Or Add Your Own
# Label of the server's name field.
chat-mcp-name = Name
# Label of the choice between a server that runs a command and one reached at an address.
chat-mcp-kind = Kind
# Choice: the server is a program Claude Code starts on this Mac.
chat-mcp-kind-command = Command
# Choice: the server is reached at a web address.
chat-mcp-kind-address = Address
# Label of the field for the program to run.
chat-mcp-command = Command
# Label of the field for the server's web address.
chat-mcp-url = Address
# Example shown in the empty command field.
chat-mcp-command-hint = npx
# Example shown in the empty address field.
chat-mcp-url-hint = https://example.com/mcp
# Label of the field for the command's arguments.
chat-mcp-args = Arguments
# Hint in the empty arguments field.
chat-mcp-args-hint = Separate with spaces
# Label over the environment variables of a command server. Each value is picked from the Vault.
chat-mcp-env = Environment
# Label over the headers sent to an address server. Each value is picked from the Vault.
chat-mcp-headers = Headers
# Button that adds one environment variable row.
chat-mcp-add-variable = Add Variable
# Button that adds one header row.
chat-mcp-add-header = Add Header
# Hint in the empty field for a variable or header name.
chat-mcp-key-hint = Name
# Shown beside the Vault entries to pick from for a variable or header value. The value is never typed.
chat-mcp-from-vault = Value from the Vault
# Shown when a variable or header row has no Vault entry to pick.
chat-mcp-no-vault = No Vault entries yet. Save one in the Vault first.
# Label of the choice of where the server is saved.
chat-mcp-where = Where
# Choice: the server is for this project only, on this Mac.
chat-mcp-where-project = This Project
# Choice: the server is for every project of this user.
chat-mcp-where-all = All My Projects
# Choice: the server is saved in the project's own file so the whole team gets it.
chat-mcp-where-repo = Shared With The Repo
# Button that adds the server.
chat-mcp-add-go = Add Server
# Tells that a session already running doesn't see the new server until it restarts.
chat-mcp-note = A running session picks this up after it restarts.
# Shown in the sheet while the server is added.
chat-mcp-adding = Adding…
# Shown in the sheet when a server is added. $name is the server's name.
chat-mcp-added = Added { $name }.
# Shown when a server needs the user to sign in in the browser. $name is the server's name.
chat-mcp-signin-needed = { $name } needs you to sign in.
# Shown while Notchling waits for the user to finish signing in in the browser.
chat-mcp-signin-waiting = Waiting for sign-in…
# Shown when the sign-in worked.
chat-mcp-signed-in = Signed in
# Shown when the sign-in didn't work. $reason says why.
chat-mcp-signin-failed = Failed: { $reason }
# Button that signs in to an MCP server in the browser.
chat-mcp-sign-in = Sign In
# Button that removes an MCP server.
chat-mcp-remove = Remove
# Asks for a server name.
chat-mcp-need-name = Give the server a name.
# Asks for the command of a command server.
chat-mcp-need-command = Give the command to run.
# Asks for the address of an address server.
chat-mcp-need-address = Give the server's address.
# Asks for a name on a variable or header row.
chat-mcp-need-key = Give each variable or header a name.
# Asks to pick a Vault entry for a variable or header row.
chat-mcp-need-vault = Pick a Vault entry for each value.
# Title of the Details Panel section that lists a session's MCP servers.
chat-mcp-details-title = MCP Servers
# Shown in the Details Panel when the session has no MCP servers.
chat-mcp-details-none = No MCP servers.
# Shown in the Details Panel while the MCP servers are read.
chat-mcp-details-loading = Reading MCP servers…
# Shown in the Details Panel when the MCP servers can't be read.
chat-mcp-details-failed = Couldn’t read the MCP servers.
# State of an MCP server: it answers.
chat-mcp-state-connected = Connected
# State of an MCP server: the user has to sign in.
chat-mcp-state-needs-sign-in = Needs sign-in
# State of an MCP server: the user has to approve it first.
chat-mcp-state-pending = Pending approval
# State of an MCP server: it can't be reached.
chat-mcp-state-failed = Failed
# State of an MCP server: not checked yet.
chat-mcp-state-unknown = Not checked

# Shown where a reply, an answer or a new session is refused because the Sessions switch is off. "Sessions" is the switch's name, "Settings > Permissions" the place of it in this app.
chat-acting-off = Sessions are off. Turn Sessions on in Settings > Permissions.
# A line in Chat and in the terminal while Notchling Agent can't reach the model. It goes on by itself if the network comes back within 30 minutes (2 minutes before the first answer).
chat-network-waiting = No connection. Trying again for a while; you can stop it at any time.
# A line in Chat and in the terminal while Notchling Agent waits because the model's server takes no more requests right now. It tries again by itself and gives up with an error after about two minutes.
chat-agent-endpoint-busy = The endpoint is busy. Waiting to try again; you can stop it at any time.
# The message Notchling sends to the model in the user's place after the connection dropped in the middle of its answer.
chat-network-continue = The connection dropped and cut off your last answer. Continue exactly where you stopped, without repeating what you already wrote.
# A line in Chat and in the terminal, once per session, when the server of a model never says that an answer is finished. Notchling Agent can't tell a whole answer from one that was cut off.
chat-no-end-mark = This model's server doesn't say when an answer is finished, so the answer above may be incomplete.
# A line in Chat and in the terminal when the model's server refuses a request because the conversation is longer than the model can read. Notchling Agent shortens earlier parts by itself and sends the request again.
chat-agent-too-long = This conversation is longer than the model can read. Shortening earlier parts and trying again.
# The error when that didn't help. { $reason } is what the model's server said, a whole sentence in the server's language.
chat-agent-still-too-long = { $reason } Shortening the conversation didn't help: start a new session, or pick a model that reads more.
# The error when a request is too long and holds nothing that could be made shorter, such as one very long first message. { $reason } is what the model's server said, a whole sentence in the server's language.
chat-agent-nothing-to-shorten = { $reason } There is nothing left to shorten: send less at once, or pick a model that reads more.
# The message Notchling sends to the model in the user's place after the model sent an empty answer twice.
chat-agent-empty-nudge = Your last answer was empty. Go on with the task: call a tool, or answer the user.
# The error when the model keeps sending answers without any text. { $count } is how many it sent, always more than one.
chat-agent-empty = The model sent an empty answer { $count } times. Send a message to try again, or pick another model.
# The error when the model sent one empty answer and the session may not ask it again.
chat-agent-empty-once = The model sent an empty answer. Send a message to try again, or pick another model.
# The error when the model used up the longest answer it may give, for example on thinking, before it said anything.
chat-agent-empty-at-length = The model reached its longest answer before it said anything. Ask for less at once, lower the effort, or pick another model.
# The error when the model's server held back the whole answer because of its rules about content.
chat-agent-empty-filtered = The model's server held back the answer because of its content rules. Ask in another way, or pick another model.
