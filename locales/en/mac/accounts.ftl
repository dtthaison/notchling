### The Accounts window: only the words added since the area was last migrated live here.
### The window's other texts are still in code (the area is not moved yet).

## Renewing a login

# Shown on a Claude Code account's card while Notchling asks Claude Code to renew the login that ran out. It takes up to half a minute.
accounts-renewing = Renewing login…

# Shown in a Claude Code account's Details Panel when Claude Code ran and could not renew its login. Add is the button in the Accounts header.
accounts-renew-failed = { -brand-claude-code } couldn't renew this login. Use Add to sign in again.

## Switching and adding, from the daemon

# Title of the message shown when a switch between Claude Code accounts fails.
accounts-switch-failed-claude = Couldn't switch { -brand-claude-code } accounts

# Shown instead of starting a second sign-in while one for Claude Code is still waiting in the browser.
accounts-sign-in-under-way = A { -brand-claude-code } sign-in is under way.

## Stats paused

# On a Claude Code account whose login in use ran out, so its limits are not read any more and the bars show the last reading. Notchling never renews a login in use; a session on the account does.
accounts-stats-paused = Stats paused: login expired

# Same as accounts-stats-paused, with how long ago the limits were last read. $n is whole minutes.
accounts-stats-paused-minutes = Stats paused: login expired · read { NUMBER($n) } min ago

# Same as accounts-stats-paused, with how long ago the limits were last read. $n is whole hours.
accounts-stats-paused-hours = Stats paused: login expired · read { NUMBER($n) } h ago

# Same as accounts-stats-paused, with how long ago the limits were last read. $n is whole days.
accounts-stats-paused-days = Stats paused: login expired · read { NUMBER($n) } d ago

# On the row of a Claude Code account in Settings > Accounts whose login ran out in its lane or in the main login, so its limits are not read. $time is a clock time such as "3:05 PM" or "Mon 3:05 PM". { -brand-claude-code } renews such a login by itself the next time it runs on the account, so the person is not asked to do anything; a login that needs a sign-in shows accounts-renew-failed instead. A reading older than 6 days shows its date instead, such as "Jan 7".
accounts-stats-paused-since = Limits not read since { $time } · { -brand-claude-code } renews the login the next time it runs

# Same as accounts-stats-paused-since, when the limits have not been read at all.
accounts-stats-paused-unread = Limits not read yet · { -brand-claude-code } renews the login the next time it runs

# Shown instead of accounts-stats-paused-since when the lane or main login of the row's account holds another account's login. /login is a { -brand-claude-code } command that signs in again; it is typed in the session's terminal and isn't translated. "Open a session" is the button accounts-open-session beside it.
accounts-stats-paused-other = Another account is signed in there · open a session and sign in with /login in its terminal

# Button beside a paused account's row: opens New Session on that account (in its lane), so Claude Code runs and renews the login. Nothing starts until the person starts it there.
accounts-open-session = Open Session

# Button in the details of a Claude Code account whose login ran out. { -brand-claude-code } renews the login; when it can't, a sign-in page opens in the browser.
accounts-log-in = Log In

## Log In

# On a Claude Code account's row while Log In runs: Claude Code is asked to renew the login that ran out.
accounts-login-working = { -brand-claude-code } is renewing the login…

# On a Claude Code account's row while Log In waits for a sign-in in the browser.
accounts-login-sign-in = Finish signing in in your browser.

# What the answer to Log In says will happen next.
accounts-login-next = { -brand-claude-code } renews the login first. A sign-in page opens only if it can't.

# On a Claude Code account's row, and printed by the command line, once Log In worked.
accounts-login-signed-in = Signed in.

# Log In did not work. $why is one sentence with the reason.
accounts-login-failed = Couldn't sign in. { $why }

# The sign-in page of Log In was given up: another sign-in was started, or Accounts was turned off.
accounts-login-cancelled = The sign-in was cancelled.

# Log In ended without an answer, because something inside Notchling stopped.
accounts-login-stopped = Log In stopped before it finished. Try again.

# After a sign-in that went through, when the login still reads as run out.
accounts-login-still-expired = The login still reads as expired. Try Log In again.

# Log In needs the browser while another sign-in is already waiting there.
accounts-login-busy = Another sign-in is open in the browser. Finish or cancel it first.

# Log In was answered by another account than the row's. $got and $wanted are email addresses.
accounts-login-wrong-account = You signed in as { $got }, but this row is { $wanted }. Nothing was changed.

# Log In found another account's login in the row's lane or main login. $got and $wanted are email addresses.
accounts-login-other-account = { $got } is signed in there, not { $wanted }. Nothing was changed.

# What an agent that asked for Log In is told when another account turned up. It names nobody on purpose.
accounts-login-other-private = It was another account. The account's row in Notchling says which.

# What an agent that asked for Log In is told when the reason is only for the person at the Mac.
accounts-login-see-row = The account's row in Notchling says why.

# While Log In ran, the account was taken out of the lane or main login it was started for.
accounts-login-moved = The account isn't in use there any more. Try again.

# Log In read a working login, but the check of whose it is got no answer.
accounts-login-owner-unknown = Couldn't check which account is signed in. Try again.

# Log In needed the browser, and the Mac couldn't open the page.
accounts-login-no-page = The sign-in page couldn't be opened. Try again.

# Button on a Claude Code account's row while Log In waits for the browser: opens the same sign-in page once more.
accounts-login-open-again = Open Page Again

# Button on a Claude Code account's row while Log In waits for the browser: gives the sign-in up.
accounts-login-cancel = Cancel Sign-In

# On a Claude Code account's row whose weekly limit is used up. $when says when it resets, such as "in 2h 5m" or "Mon 3:05".
accounts-used-up-week = Weekly limit used up · resets { $when }

# Same as accounts-used-up-week, when the reset time is not known.
accounts-used-up-week-unknown = Weekly limit used up

# Same as accounts-used-up-week, for the 5-hour limit.
accounts-used-up-session = 5-hour limit used up · resets { $when }

# Same as accounts-used-up-session, when the reset time is not known.
accounts-used-up-session-unknown = 5-hour limit used up

## Notchling Agent endpoints

# Title of the tab in the Accounts window that lists the model endpoints Notchling Agent runs on. Notchling Agent is a product name.
accounts-agent-tab = Agent

# Shown on the Notchling Agent tab when no endpoint is saved. An endpoint is a model server's address.
accounts-agent-empty = No endpoints yet. Add one so Notchling Agent has a model to run on.

# Note beside the Add Endpoint button. The Vault is Notchling's store for secrets.
accounts-agent-note = A key is kept in the Vault and never shown here.

# Button that opens the form to add a model endpoint.
accounts-agent-add = Add Endpoint

# Button on an endpoint's card that checks the endpoint again.
accounts-agent-test = Test

# Button on an endpoint's card that opens its form.
accounts-agent-edit = Edit

# Button on an endpoint's card that removes it. The … means a question follows.
accounts-agent-remove = Remove…

# Button on an endpoint's card that opens New Session with that endpoint picked. The … means a sheet follows.
accounts-agent-new-session = New Session…

# Shown on an endpoint's card while Notchling checks it.
accounts-agent-testing = Testing…

# Shown on an endpoint's card that has not been checked yet.
accounts-agent-untested = Not tested yet

# Shown on an endpoint's card; $name is the name of the Vault entry that holds its key.
accounts-agent-vault-entry = Vault entry { $name }

# Shown in the Add Endpoint form when the daemon saved the endpoint but its reply could not be read.
accounts-agent-bad-reply = The daemon's reply had no endpoint.

# Shown on an endpoint's card that needs no key.
accounts-agent-no-key = No key

# Start of a card's check line when the last check worked.
accounts-agent-ok = Reachable

# Start of a card's check line when the last check failed.
accounts-agent-failed = Check failed

# Part of a card's check line; $mode is how the model calls tools: native, text or off.
accounts-agent-tools = Tools { $mode }

# Part of a card's check line; $size is the model's context size, like 128k.
accounts-agent-context = Context { $size }

# Part of a card's check line; $model is the model the check used.
accounts-agent-checked-with = Model { $model }

# Line on an endpoint's card; $list is the models the endpoint listed, separated by commas.
accounts-agent-models = Models: { $list }

# Line on an endpoint's card; $list is a few models, $more is how many more it listed.
accounts-agent-models-more = Models: { $list } and { $more } more

# Line on an endpoint's card when the endpoint listed no models.
accounts-agent-no-models = No models listed yet

# Title of the form that adds an endpoint.
accounts-agent-form-add = Add Endpoint

# Title of the form that changes an endpoint.
accounts-agent-form-edit = Edit Endpoint

# Label of the form's name field.
accounts-agent-field-name = Name

# Label of the form's preset choice. A preset is a ready-made address for a known model host.
accounts-agent-field-preset = Preset

# Label of the form's address field.
accounts-agent-field-url = URL

# Label of the form's choice for where the key comes from.
accounts-agent-field-key = Key

# Placeholder of the form's name field.
accounts-agent-name-placeholder = my-endpoint

# Placeholder of the form's address field.
accounts-agent-url-placeholder = https://api.example.com/v1

# Placeholder of the form's key field. The Vault is Notchling's store for secrets.
accounts-agent-key-placeholder = Paste the key. It is saved in the Vault.

# Placeholder of the form's Vault entry field.
accounts-agent-entry-placeholder = Name of an existing Vault entry

# Choice in the form: the endpoint needs no key.
accounts-agent-source-none = No Key

# Choice in the form: keep the key the endpoint already has.
accounts-agent-source-keep = Keep Key

# Choice in the form: type a new key and save it in the Vault.
accounts-agent-source-key = New Key

# Choice in the form: use a key that is already in the Vault.
accounts-agent-source-entry = Vault Entry

# Button that saves the form.
accounts-agent-save = Save

# Button that closes the result of a save.
accounts-agent-done = Done

# Shown while the form saves and checks the endpoint.
accounts-agent-saving = Saving and checking…

# Shown after a save; the check result follows.
accounts-agent-saved = Saved.

# Problem shown in the form when the name is empty.
accounts-agent-need-name = Give the endpoint a name.

# Problem shown in the form; $max is the longest a name may be.
accounts-agent-name-long = A name is at most { $max } characters.

# Problem shown in the form when the name has characters it may not have.
accounts-agent-name-chars = A name starts with a letter and has only letters, digits, - _ and . in it.

# Problem shown in the form when the name is local; --base-url is a command line flag and stays as it is.
accounts-agent-name-reserved = local is kept for --base-url: pick another name.

# Problem shown in the form when an endpoint with that name exists.
accounts-agent-name-taken = An endpoint with that name already exists.

# Problem shown in the form when the address is empty.
accounts-agent-need-url = Give the address of the endpoint.

# Problem shown in the form when the address is not a web address.
accounts-agent-url-bad = The address starts with http:// or https://.

# Problem shown in the form when the key field is empty.
accounts-agent-need-key = Paste the key, or pick another choice.

# Problem shown in the form when the Vault entry field is empty.
accounts-agent-need-entry = Give the name of a Vault entry.

# Title of the question before an endpoint is removed; $name is its name.
accounts-agent-remove-title = Remove { $name }?

# Question before an endpoint is removed. The Vault is Notchling's store for secrets.
accounts-agent-remove-message = The endpoint is removed. A key that Notchling saved for it is removed from the Vault too.

# Button that confirms removing an endpoint.
accounts-agent-remove-confirm = Remove

# Name of the form's last preset: the address is typed by hand.
accounts-agent-preset-custom = Custom

## Antigravity limits

# Shown in the reset column of a limit bar when the number is a guess: the window reset since the last reading, so Notchling shows it as full again. It must fit in a narrow column.
accounts-limit-estimated = estimated

# Under an Antigravity account's limits: how long ago they were read. $n is whole minutes.
accounts-limit-read-minutes = Read { NUMBER($n) } min ago

# Under an Antigravity account's limits: how long ago they were read. $n is whole hours.
accounts-limit-read-hours = Read { NUMBER($n) } h ago

# Under an Antigravity account's limits: how long ago they were read. $n is whole days.
accounts-limit-read-days = Read { NUMBER($n) } d ago

## The Accounts layout: Sidebar, list and Details Panel

# Title of the Accounts window and sheet header.
accounts-title = Accounts

# Button in the Accounts header that starts adding an account to the provider picked in the Sidebar, or the picked account's provider.
accounts-add = Add

# Quick filter in the Accounts Sidebar: every saved account of every provider.
accounts-filter-all = All

# Filter in the Accounts Sidebar: only the accounts each tool is using now.
accounts-filter-in-use = In Use

# Filter in the Accounts Sidebar: only the accounts with a limit bar at 70% or more.
accounts-filter-near-limit = Near Limit

# Filter in the Accounts Sidebar: only the accounts whose login ran out and must be signed in again.
accounts-filter-signed-out = Signed Out

# Item at the bottom of the Accounts Sidebar that opens the token cost page.
accounts-filter-token-cost = Token Cost

# Placeholder in the search box at the top of the list of accounts. A search matches the email, the plan and the lane.
accounts-search-placeholder = Search accounts

# Count beside the search box while nothing is typed and the filter is All. $total is how many accounts are saved.
accounts-count-total = { $total ->
    [one] 1 account
   *[other] { NUMBER($total) } accounts
}

# Count beside the search box while a word is typed or a filter is picked. $shown is how many accounts match and $total how many are saved.
accounts-count-of = { NUMBER($shown) } of { NUMBER($total) }

# Shown in place of the account list while the app can't reach its daemon and keeps trying. No account is lost.
accounts-reconnecting = Reconnecting to { -brand-notchling }. Your accounts show again in a moment.
# Shown in the list when the search or filter matches no account.
accounts-no-match = No accounts match.

# Shown in the Details Panel while no account is picked in the list.
accounts-detail-pick-one = Select an account to see its details.

# Small round mark at the right of an account's row and the badge in its Details Panel: the tool uses this account now.
accounts-in-use = In Use

# Line in an account's Details Panel naming the Claude Code lanes that run on it. $names is a comma-separated list of lane names.
accounts-detail-lanes = Lanes: { $names }

# Button in an account's Details Panel that makes the tool use this account.
accounts-switch = Switch

# Button in the Details Panel of a signed-out account: starts the sign-in again for its tool.
accounts-sign-in-again = Sign In Again

# Tooltip of the copy button beside the email in an account's Details Panel.
accounts-copy-email = Copy email

## Removing an account, and limits that can't be read

# Error when an account could not be removed; $tool is the tool's name (Codex, Antigravity, Claude Desktop), $why is a short technical reason in English.
accounts-remove-failed = Couldn't remove the saved { $tool } login, so the account is still listed. Try again. ({ $why })

# Note after asking to remove an account, when removing takes long.
accounts-remove-slow = Notchling is still removing the account. It stays listed if that doesn't work.

# Line in an account's row in place of its limits; $why is one of the sentences below.
accounts-limits-error = Couldn't read limits. { $why }

# Reason limits can't be read; $tool is the tool's name.
accounts-limits-expired = The saved login is missing. Use this account once in { $tool }, or sign in again.

# Reason limits can't be read: the server turned the login down. $tool is the tool's name.
accounts-limits-refused = { $tool } refused the saved login. Use this account once in { $tool }, or sign in again.

# Reason limits can't be read: the request got no answer. $tool is the tool's name.
accounts-limits-no-answer = No answer from { $tool }. Notchling tries again later.

# Reason limits can't be read for a tool that only answers while it runs; $tool is the tool's name.
accounts-limits-no-answer-closed = No answer from { $tool }. Open { $tool } or one of its chats to read its limits.

# Note in an account's row, not a warning: its login's short-lived token ran out, and the tool renews it when the account is next used. $tool is the tool's name.
accounts-limits-ran-out = This account's limits can't be read right now. Use this account once in { $tool } and they show again.

# Reason limits can't be read: macOS wouldn't open the Keychain.
accounts-limits-no-keychain = The Keychain couldn't be read. Notchling tries again later.

# Reason limits can't be read: the answer wasn't in a form Notchling knows. $tool is the tool's name.
accounts-limits-unreadable = The answer from { $tool } couldn't be read.

# Why a Claude Code lane was not closed: sessions still live in it. $lane is the lane's name, $names a comma-separated list of session names.
accounts-lane-holds-sessions = The { $lane } lane still has sessions: { $names }. Move or stop them first.

# Why a Claude Code lane was not closed: Claude Code still runs in it in a terminal.
accounts-lane-in-use = Sessions are running in that lane. Move them first.

# Why Move All did nothing: the lane it would close holds sessions with no conversation to go on with. $lane is the lane's name, $names a comma-separated list of session names.
accounts-move-all-held = Nothing was moved. These sessions in the { $lane } lane can't go on anywhere else: { $names }. Stop them first, then try again.

# Why Move All stopped before it switched the account: sessions in the lane it would close kept running. $names is a comma-separated list of session names.
accounts-move-all-not-stopped = Nothing was moved. These sessions didn't stop: { $names }. Stop them yourself, then try again.

# Why Move All stopped before it switched the account: the lane of the new main account couldn't be closed.
accounts-move-all-not-closed = Nothing was moved: the account's lane couldn't be closed.

# Why Move All did nothing: the main login couldn't be switched to the chosen account. $why is the error, a whole sentence.
accounts-move-all-not-switched = Nothing was moved: the main login couldn't be switched. { $why }

# Move All closed the chosen account's lane, but then couldn't switch the main login to that account. $lane is the lane's name, $why the error, a whole sentence.
accounts-move-all-closed-not-switched = The main login couldn't be switched and keeps the account it had. The { $lane } lane is closed, so its sessions now use the main login. { $why }

# Follows the reason Move All did nothing, when it had already stopped sessions.
accounts-move-all-restarted = The sessions it had stopped were started again in their lanes.

# Follows the reason Move All did nothing, when a session it had stopped couldn't be started again. $names is a comma-separated list of session names.
accounts-move-all-stay-stopped = These are stopped and couldn't be started again: { $names }. Resume them in Chat.

# Why a Claude Code lane was not closed or given another account: the login in it couldn't be saved. $lane is the lane's name. "Log In" is the button on the account's row. /login is a { -brand-claude-code } command, typed in a session of that lane, and isn't translated.
accounts-lane-login-kept = The { $lane } lane's login couldn't be saved (it may be signed in to another account), so the lane was left as it is. Use Log In on that account, or run /login in the lane.

# Why a session move, Move All or removing a lane did not start: another one, or the restart of a session it would touch, is still running.
accounts-sessions-moving = Another session move or restart is still running. Try again in a moment.

# On a session that Move All stopped, couldn't move, and couldn't start again in its lane. $why is the error.
accounts-move-all-not-back = Stopped, but couldn't start it again in its lane: { $why }

# After a lane was closed or removed but its folder was left on disk. $lane is the lane's name, $path the folder's full path, $why the reason, a whole sentence.
accounts-lane-folder-stays = The { $lane } lane is removed, but its folder stays on disk at { $path }. { $why }

# Why a removed lane's folder stays on disk: sessions run in it. $names is a comma-separated list of session names.
accounts-lane-folder-held = Sessions still use it: { $names }.

# Why a removed lane's folder stays on disk: Claude Code runs in it in a terminal.
accounts-lane-folder-in-use = Claude Code still uses it.

# Follows the reason Move All did nothing, for sessions it told to stop that were still running when it ended. $names is a comma-separated list of session names.
accounts-move-all-still-stopping = These were told to stop and were still running: { $names }. If one stops, resume it in Chat.

# On a session Notchling told to stop so that it could start again elsewhere, when it was still running after the wait. Nothing was started.
accounts-session-still-stopping = This session was told to stop and was still running, so it wasn't started again. If it stops, resume it in Chat.
