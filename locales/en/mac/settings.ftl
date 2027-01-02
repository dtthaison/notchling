### The Settings sheet: its General, Agents and Activity pages.
### A setting's title is settings-<setting key>, a choice is settings-<setting key>-<value>; a row with no setting key is named by what it says.

## The sheet

# Title at the top of the Settings sheet.
settings-title = Settings


## Pages

# Page in the Settings Sidebar: the app-wide settings.
settings-page-general = General

# Heading in the Settings Sidebar over one page per tool and the pages about what agents may do.
settings-page-agents = Agents

# Page in the Settings Sidebar: the list of what Notchling did and refused.
settings-page-activity = Activity

# Page in the Settings Sidebar: how each project's changes reach its default branch.
settings-page-delivery = Delivery

# Page in the Settings Sidebar: each project's scorecard and check sets, which sets are approved on this Mac, and their last run.
settings-page-checks = Checks

# Row on the Checks page: the project's scorecard of the seven layers.
settings-checks-scorecard = Scorecard

# Row on the Checks page: the check sets a project defines, each with its steps.
settings-checks-sets = Check Sets

# Row on the Checks page: whether each set is approved on this Mac.
settings-checks-approval = Approval

# Row on the Checks page: the last run of each set.
settings-checks-last-run = Last Run

# Page in the Settings Sidebar: how much agents may do on their own in each project.
settings-page-autonomy = Autonomy

# Line at the top of the Autonomy page.
settings-autonomy-intro = How much agents may do on their own in each project. You raise it; anyone, agents included, can lower it.

# Label over the row of project buttons on the Autonomy page.
settings-autonomy-project = Project

# Autonomy level: every change waits for the user. The default.
settings-autonomy-ask = Ask

# Autonomy level: small and medium changes merge on evidence, the rest waits.
settings-autonomy-tiered = Tiered

# Autonomy level: every change merges on evidence, except the paths that always wait.
settings-autonomy-full = Full

# Row on the Autonomy page: the paths that wait for the user at every level.
settings-autonomy-always-wait = Always Wait

# Line on the Autonomy page: the level that counts now. $level is Ask, Tiered or Full.
settings-autonomy-effective = In effect: { $level }

# Line on the Autonomy page: where the level in effect comes from. $local and $repo are level names, or the not-read word.
settings-autonomy-sources = This Mac: { $local }. The project's .notchling/delivery.json: { $repo }. The lower one counts.

# Stands in for a level when the project's .notchling/delivery.json could not be read.
settings-autonomy-not-read = not read

# Line on the Autonomy page while nothing merges on its own yet.
settings-autonomy-shadow = For now Notchling only reads the level: nothing merges on its own yet.

# Line on the Autonomy page under the level buttons.
settings-autonomy-raise-note = Lowering counts at once. Raising also needs the project's .notchling/delivery.json to allow it.

# Evidence pack item: the pull request's checks passed on the latest main.
settings-evidence-ci-green-on-main = CI green on the latest main

# Evidence pack item: a model other than the author's reviewed and approved it.
settings-evidence-other-reviewer = Reviewed by a model other than the author's

# Evidence pack item: the Verifier reproduced the bug and saw the fix pass.
settings-evidence-verifier-repro = The Verifier's repro check

# Evidence pack item: for a change to the app, it was installed and smoke tested on the m1 Mac.
settings-evidence-smoke-on-m1 = Install-and-smoke run on m1 for app changes

# Evidence pack item: it lands through the merge queue or train.
settings-evidence-merge-queue = Lands through the merge queue or train

# Evidence pack item: a merge that turns main red is reverted on its own.
settings-evidence-auto-revert = Auto-revert of a merge that turns main red

# Evidence pack item: the pull request links an issue the Verifier marked verified, or the issue came from the maintainer or the user's own bots.
settings-evidence-verified-issue = A verified issue stands behind the change

# Evidence pack item: the project's merge caps for the day are not reached.
settings-evidence-caps = Today's merge caps are not reached

# Why a change still waits for a person: the project's file is below the phase that allows merging on evidence.
settings-evidence-blocker-phase = The project's .notchling/delivery.json is below phase 3.

# A condition before merge is switched on, missing so far: the required delivery-gate check is not yet pinned to the user's own GitHub App.
settings-autonomy-condition-gate-pinned = The delivery-gate check is not pinned to your GitHub App yet.

# A condition before merge is switched on, missing so far: the App's merge switch in Settings > Autonomy is off.
settings-autonomy-condition-merge-switch-on = The merge switch is off.

# A condition before merge is switched on, missing so far: the week or two of "would have merged" logging has not been compared with what the maintainer did.
settings-autonomy-condition-shadow-compared = The shadow week has not been compared yet.

# A condition before merge is switched on, missing so far: floor paths (workflows, AGENTS.md, lock files) are not T2 at the Full level.
settings-autonomy-need-floor-t2 = Floor paths are not T2 at Full yet.

# A condition before merge is switched on, missing so far: changes to tests are not T2.
settings-autonomy-need-tests-t2 = Test changes are not T2 yet.

# A condition before merge is switched on, missing so far: the Verifier, the bot that checks issues and pull requests, is not set up for this project.
settings-autonomy-need-verified-issue = The Verifier is not set up for this project yet.

# A condition before merge is switched on, missing so far: the project has no release feed, so releases cannot go to Beta and pass a smoke run before Stable.
settings-autonomy-need-beta-first = The project has no release feed yet.

# A condition before merge is switched on, missing so far: the caps on merges per day and per week are not set.
settings-autonomy-need-caps = The merge caps are not set yet.

# Shown after the name of a piece of evidence the shadow check could not read, because Notchling keeps no record of it yet. Follows "Name: ".
settings-evidence-no-record = missing: no record

# Why a change still waits for a person: T2 changes always do.
settings-evidence-blocker-t2 = T2 changes always wait for a person.

# Why a change still waits for a person at the Full level: it touches a path or a test that no level merges without one.
settings-evidence-blocker-always = This change waits for a person at every level.

# Why a change still waits for a person: the project's token budget is spent or what it spent could not be read.
settings-evidence-blocker-budget = The project's token budget is spent, or what it spent couldn't be read.

# Why a change still waits for a person: part of the evidence pack is missing.
settings-evidence-blocker-missing = The evidence pack is not complete.

# Shown while the Autonomy page reads a project.
settings-autonomy-loading = Reading…

# Shown on the Autonomy page when Notchling knows no project with a repository.
settings-autonomy-no-projects = No project with a GitHub repository yet.

# Shown on the Autonomy page when a read or a change failed. $why is the reason.
settings-autonomy-failed = That didn't work: { $why }

# Page in the Settings Sidebar: every setting that is no longer at its default value. Its count is how many.
settings-page-changed = Changed

# Page in the Settings Sidebar: what Notchling does when an account nears its limit. Title Case.
settings-page-limits = Limits & Switching

# Heading in the Settings Sidebar over Permissions, Organizations, Delivery and Activity.
settings-group-notchling = { -brand-notchling }

# Page in the Settings Sidebar: the notch's rows and how hard Notchling tries to reach you. Title Case.
settings-page-notch-attention = Notch & Attention

# Page in the Settings Sidebar: keeping the Mac awake while agents work. Title Case.
settings-page-keep-awake = Keep Awake

# Placeholder in the search box at the top of the Settings Sidebar.
settings-search-placeholder = Search settings

# Shown in place of the rows when no setting matches what was typed in the search box.
settings-search-none = No setting matches your search.

# Shown on the Changed page when every setting is still at its default value.
settings-changed-none = Every setting is at its default.

# Note at the top of the Changed page.
settings-changed-note = Settings you changed from their default.

# Button beside each row on the Changed page: puts the setting back to its default value.
settings-reset = Reset

## General page: section titles

# Section title on the General page: the appearance of the app.
settings-section-general = General

# Section title on the General page: the shortcut that opens Search.
settings-section-search = Search

# Page in the Settings Sidebar and its section: the daemon's switches, which decide what agents may do. Each is off whenever the daemon starts.
settings-section-daemon = Permissions

# Section title on the General page: how hard Notchling tries to reach you when an agent is stopped.
settings-section-attention = Attention

# Section title on the General page: keeping the Mac awake.
settings-section-keep-mac-awake = Keep Mac Awake

# Section title on the General page: the notch.
settings-section-notch = Notch

# Section title on the Claude Code tab of the Agents page: settings for Claude Code.
settings-section-claude-code = { -brand-claude-code }

# Section title on the Agents page, above the tool tabs: what happens when the account in use nears its usage limit.
settings-section-account-limit = When the Account in Use Nears Its Limit

# Section title on the Codex tab of the Agents page: settings for Codex.
settings-section-codex = { -brand-codex }

# Section title on the Antigravity tab of the Agents page: settings for Antigravity.
settings-section-antigravity = { -brand-antigravity }

# Section title on the General page: the Chat window.
settings-section-chat = Chat

# Section title on the General page: which tools agents may hand jobs to. Title Case.
settings-section-delegation = Delegation

## General page: notes under a section

# Note under the Search section. The shortcut is a keyboard shortcut; keep ⌘⇧P as it is.
settings-footer-search = The Search Shortcut opens Search from any app, so no other app can use this key. Inside { -brand-notchling }, ⌘⇧P always opens Search.

# In the notice that asks which switches to turn on, when macOS refused access to the Keychain item that remembers them.
settings-switches-keychain-denied = macOS didn't allow access to the Keychain item.
# The same notice, when the Keychain or the item failed another way. $error is the system's own error text.
settings-switches-keychain-failed = The Keychain item couldn't be used: { $error }
# The same notice, when another program made or changed the Keychain item, so Notchling doesn't trust it.
settings-switches-keychain-foreign = The Keychain item isn't one this app made.
# Heading line of that notice the first time after switches moved from a settings file to the Keychain.
settings-switches-ask-moved = { -brand-notchling } now remembers your switches in your Keychain. Pick the ones you want on.
# The same line when the Keychain item couldn't be read. $why is one of the three sentences above.
settings-switches-ask-unreadable = { -brand-notchling } couldn't read which switches you had on. { $why } Pick the ones you want on.

# Note under the Daemon section.
settings-footer-daemon = Each is off whenever the daemon starts. After a restart a notice offers to turn back on the ones you had on.

# Note under the Keep Mac Awake section.
settings-footer-keep-mac-awake = Closing the lid still puts the Mac to sleep. When it wakes, background agents whose reply was cut off by sleep are told to continue.

# Note under the section about the account in use nearing its limit. Notify and Notify and Switch are the names of two choices above it.
settings-footer-account-limit = Notify tells you at 90% and 100% of a limit. Notify and Switch also moves to the saved account with the most room.

# Note under the Antigravity section.
settings-footer-antigravity = The app and Remote Control open { -brand-antigravity } for you: nothing is sent until you press Send there, and the phone can't reply to { -brand-antigravity } sessions then. Remote Control copies your message to paste.

# Note under the Delegation section.
settings-footer-delegation = Off keeps a tool free for your own work: agents can't hand it new jobs. A job already running keeps going.

# Note under the Chat section.
settings-footer-chat = Chat shows the newest part of a long session. More shows earlier turns and uses more memory. It applies the next time a session loads.

## General page: rows with no setting key

# Row in the Daemon section: lets Notchling answer and control sessions.
settings-act-on-sessions = Act on Sessions

# Row in the Daemon section: the connection to the phone app.
settings-phone-bridge = Phone Bridge

# Row in the Daemon section: signing in to accounts and switching lanes.
settings-logins-and-lanes = Logins and Lanes

# Row in the Daemon section: the store for passwords and tokens.
settings-secret-vault = Secret Vault

# Row in the Daemon section: installing the hooks and skills into the agents' folders.
settings-install-hooks-and-skills = Install Hooks and Skills

# Row in the Daemon section: agents may ask to reach, set up and change your machines and this Mac's Tailscale network.
settings-machines-for-agents = Machines

# Row in the Daemon section: the maintainer bots may run and open pull requests.
settings-maintainer-bots = Maintainer Bots

## General page: rows

# Row in the General section: look for a newer Notchling release when the app starts and once a day.
settings-check-for-updates = Check for updates automatically

# Row in the General section: download a newer Notchling release in the background as soon as a check finds it.
settings-download-updates-automatically = Download updates automatically

# Row in the General section: on opens the What's New sheet once in Chat after the app is updated. What's New is the sheet's name. Title Case.
settings-show-whats-new = Show What's New After Updates

# Row in the Delegation section: on lets agents hand jobs to Codex.
settings-delegate-codex = Delegate to { -brand-codex }

# Row in the Delegation section: on lets agents hand jobs to Antigravity CLI.
settings-delegate-agy = Delegate to { -brand-antigravity }

# Row in the Delegation section: on lets agents hand jobs to Claude Code.
settings-delegate-claude = Delegate to { -brand-claude }

# Row in the Delegation section: on lets agents hand jobs to Notchling Agent through a saved Agent endpoint.
settings-delegate-agent = Delegate to Notchling Agent

# Row in the Delegation section: one switch for each saved Claude account; an account that is on may be used for delegated jobs.
settings-delegate-claude-accounts = Use for delegated work

# Note under the Use for delegated work row: the order of the list is the order Auto tries the accounts that are on.
settings-delegate-claude-accounts-order = Agents use only the accounts that are on. Auto tries them in this order; use the arrows to move one.

# Row in the Delegation section: one switch for each saved Codex account; an account that is on may be used for delegated jobs.
settings-delegate-codex-accounts = { -brand-codex } accounts for delegated work

# Row in the Delegation section: one switch for each saved Antigravity account; an account that is on may be used for delegated jobs.
settings-delegate-agy-accounts = { -brand-antigravity } accounts for delegated work

# Note under the Codex and Antigravity account rows in the Delegation section: with every account on or none on, agents may use all of them.
settings-delegate-pool-accounts-note = Agents use only the accounts that are on. At least one stays on.

# Row in the General section: on shows the Notchling icon in the Dock at all times.
settings-show-in-dock = Show in Dock

# Row in the General section.
settings-appearance = Appearance

# Choice of the Appearance row: follow the Mac's light or dark setting.
settings-appearance-system = System

# Choice of the Appearance row.
settings-appearance-light = Light

# Choice of the Appearance row.
settings-appearance-dark = Dark

# Row in the Search section: the keyboard shortcut that opens Search from any app.
settings-search-shortcut = Search Shortcut

# Row under the Search Shortcut: the keyboard shortcut that opens the Inbox from any app. Title Case.
settings-inbox-shortcut = Inbox Shortcut

# Row in the Search section: how far back Search indexes sessions. Title Case.
settings-search-index-range = Index Sessions

# Choice in the Index Sessions row: sessions from the last 14 days are searched.
settings-search-index-range-v14d = Last 14 Days

# Choice in the Index Sessions row: sessions from the last 30 days are searched.
settings-search-index-range-v30d = Last 30 Days

# Choice in the Index Sessions row: every session on disk is searched.
settings-search-index-range-all = Everything on Disk

# Row in the Search section: a switch for each kind of thing Search finds, in the order Search groups them. Title Case.
settings-search-categories = Categories

# Note under the Categories row: the order of the list is the order of the results.
settings-search-category-order = Search lists results in this order. Use the arrows to move a category.

# Name of a search category in the Categories row: the sessions of Claude Code, Codex and Antigravity. Title Case.
settings-search-category-sessions = Sessions

# Name of a search category in the Categories row: the settings of the app. Title Case.
settings-search-category-settings = Settings

# Name of a search category in the Categories row: the Artifact pages. Title Case.
settings-search-category-pages = Pages

# Name of a search category in the Categories row: the items in the Inbox. Title Case.
settings-search-category-inbox = Inbox

# Name of a search category in the Categories row: the actions Search can run. Title Case.
settings-search-category-actions = Actions

# Name of a search category in the Categories row: the names of the saved logins in the Secret Vault, never their values. Title Case.
settings-search-category-vault = Vault Names

# Button in a shortcut row while it waits for the keys.
settings-shortcut-recording = Press a shortcut…

# Button in a shortcut row that starts recording a new shortcut.
settings-shortcut-record = Record

# Button in a shortcut row that turns the shortcut off.
settings-shortcut-off = Off

# Note under a shortcut row when the keys pressed can't be a shortcut.
settings-shortcut-needs-key = Use a letter, a number or Space with Control, Option or Command.

# Refusal when the keys chosen for the Inbox shortcut are the ones that open Search. { $shortcut } is the keys, such as ⌃⌥P.
settings-shortcut-opens-search = { $shortcut } already opens Search.

# Refusal when the keys chosen for the Search shortcut are the ones that open the Inbox. { $shortcut } is the keys, such as ⌃⌥I.
settings-shortcut-opens-inbox = { $shortcut } already opens the Inbox.

# Row in the Keep Mac Awake section.
settings-mode = Keep awake

# Choice of the Keep awake row.
settings-mode-off = Off

# Choice of the Keep awake row.
settings-mode-on = On

# Choice of the Keep awake row: only while an agent is working.
settings-mode-while-working = While Agents Work

# Row in the Keep Mac Awake section.
settings-keep-display-on = Keep display on

# Row in the Keep Mac Awake section.
settings-continue-after-sleep = Continue agents after sleep

# Row in the Keep Mac Awake section.
settings-continue-after-network-loss = Continue agents after a network drop

# Row in the Keep Mac Awake section.
settings-continue-after-restart = Continue agents after a restart

# Row in the Notch section. It is on when the notch is shown.
settings-hide-notch = Show agents in the notch

# Row in the Notch section: how wide the notch opens.
settings-notch-width = Width

# Choice of the notch Width row.
settings-notch-width-small = Small

# Choice of the notch Width row.
settings-notch-width-medium = Medium

# Choice of the notch Width row.
settings-notch-width-large = Large

# Row in the Notch section.
settings-show-pet = Animate pet

# Row in the Notch section.
settings-show-last-reply = Show the last reply when peeking

# Row in the Notch section.
settings-reply-from-notch = Reply to background agents from the notch

# Row in the Claude Code section.
settings-answer-from-notch = Answer prompts from the notch

# Row in the Claude Code section.
settings-keep-pages = Keep local copies of artifacts

# Row in Settings > Agents > Claude Code. It starts new sessions with Claude in Chrome turned on, so they can drive the user's own Chrome.
settings-claude-use-chrome = Use { -brand-chrome }
# The line under the Use Chrome row.
settings-claude-use-chrome-note = New sessions can use your { -brand-chrome } and its sign-ins through the Claude in Chrome extension. The extension asks for permission site by site.
# Title of the section holding the Use Chrome row in Settings > Agents > Claude Code.
settings-chrome-title = Browser

# Row in the account limit section: what to do for Claude Code. The title is the tool's name.
settings-limit-mode = { -brand-claude-code }

# Choice of the Claude Code limit row.
settings-limit-mode-off = Off

# Choice of the Claude Code limit row: tell the user at the limit.
settings-limit-mode-notify = Notify

# Choice of the Claude Code limit row: tell the user and move to another saved account.
settings-limit-mode-notify-and-switch = Notify and Switch

# Row in the account limit section: what to do for Codex. The title is the tool's name.
settings-codex-limit-mode = { -brand-codex }

# Choice of the Codex limit row.
settings-codex-limit-mode-off = Off

# Choice of the Codex limit row: tell the user at the limit.
settings-codex-limit-mode-notify = Notify

# Choice of the Codex limit row: tell the user and move to another saved account.
settings-codex-limit-mode-notify-and-switch = Notify and Switch

# Row in the account limit section: what to do for Antigravity. The title is the tool's name.
settings-antigravity-limit-mode = { -brand-antigravity }

# Choice of the Antigravity limit row.
settings-antigravity-limit-mode-off = Off

# Choice of the Antigravity limit row: tell the user at the limit.
settings-antigravity-limit-mode-notify = Notify

# Choice of the Antigravity limit row: tell the user and move to another saved account.
settings-antigravity-limit-mode-notify-and-switch = Notify and Switch

# Row in the account limit section: the percentage of a limit at which to switch accounts. A stepper shows the number.
settings-limit-switch-at = Switch at

# Row in the Codex section.
settings-codex-network = Allow network in Codex turns

# Row in the Codex section. It starts Codex turns with a Chrome DevTools server so they can drive a Chrome window.
settings-codex-use-chrome = Codex uses { -brand-chrome }

# Row in the Antigravity section: how Notchling sends a message to Antigravity.
settings-antigravity-channel = Talk to { -brand-antigravity } through

# Row in the Antigravity section: where Remote Control opens.
settings-antigravity-remote-in = Open Remote Control in

# Choice of the Remote Control row: the right-hand panel of Chat.
settings-antigravity-remote-in-panel = Chat panel

# Choice of the Remote Control row: the default web browser.
settings-antigravity-remote-in-browser = Browser

# Choice of the Antigravity row: Notchling runs the agy command line and sends the message itself. acp is the name of the protocol; keep it.
settings-antigravity-channel-acp = { -brand-antigravity } CLI (agy acp)

# Choice of the Antigravity row: Notchling opens the Antigravity app with the message as a draft and the user presses Send there.
settings-antigravity-channel-app = { -brand-antigravity } app (draft, you press Send)

# Choice of the Antigravity row: Notchling opens the conversation in Antigravity Remote Control in the browser and the user presses Send there.
settings-antigravity-channel-remote = { -brand-antigravity } Remote Control (browser, you press Send)

# Choice of the Antigravity row: Notchling drives the Antigravity app through its sidecar and hooks, so it sends, starts, stops softly and answers permission prompts itself.
settings-antigravity-channel-sidecar = { -brand-antigravity } app (full: Notchling sends and approves)

# Row under the Antigravity section, shown when the sidecar choice is on: turns on Notchling's sidecar inside Antigravity. Sidecar is Antigravity's word for a helper program it runs; keep it.
settings-antigravity-sidecar = Turn on the Notchling sidecar in { -brand-antigravity }

# State of the sidecar row while Notchling is still asking the daemon.
settings-sidecar-state-checking = Checking

# State of the sidecar row: everything is in place and Antigravity runs the sidecar.
settings-sidecar-state-on = On

# State of the sidecar row: everything is in place but Antigravity has not started the sidecar yet.
settings-sidecar-state-waiting = On, not started yet

# State of the sidecar row: nothing of it is set up.
settings-sidecar-state-off = Off

# State of the sidecar row: some of it is set up, some is not.
settings-sidecar-state-partial = Partly on

# State of the sidecar row: the Antigravity app is missing, so it can't be turned on.
settings-sidecar-state-no-app = { -brand-antigravity } app not installed

# State of the sidecar row: something in Antigravity's folders is not Notchling's or can't be read, so Notchling leaves it alone.
settings-sidecar-state-blocked = Can't turn on: a file in { -brand-antigravity }'s folder is in the way

# Button of the sidecar row: asks for a confirmation, then sets the sidecar up.
settings-sidecar-turn-on = Turn On

# Button of the sidecar row: takes the sidecar and hooks Notchling put in Antigravity out again.
settings-sidecar-turn-off = Turn Off

# Button of the sidecar row: confirms writing to Antigravity's config.json.
settings-sidecar-confirm = Confirm

# Button of the sidecar row: backs out of the confirmation.
settings-sidecar-cancel = Cancel

# Question under the sidecar row before it writes. config.json is a file name; keep it.
settings-sidecar-confirm-note = This adds one line to { -brand-antigravity }'s config.json, keeps a backup of it, and puts Notchling's sidecar and hooks in place. Continue?

# Note under the sidecar row: what to expect from this choice.
settings-sidecar-note = Your messages show in { -brand-antigravity } as "Message from System". Stop ends the turn at its next step. A new conversation has no workspace folder. Questions from { -brand-antigravity } are answered in { -brand-antigravity }. Worker machines keep the { -brand-antigravity } CLI.

# Shown under the sidecar row after Turn On or Turn Off worked.
settings-sidecar-done = Done.

# Row in the Chat section: how much of a long conversation Chat loads.
settings-chat-history = Conversation history to load

# Choice of the Conversation history row: two megabytes.
settings-chat-history-v2mb = 2 MB

# Choice of the Conversation history row: four megabytes.
settings-chat-history-v4mb = 4 MB

# Choice of the Conversation history row: eight megabytes.
settings-chat-history-v8mb = 8 MB

# Choice of the Conversation history row: sixteen megabytes.
settings-chat-history-v16mb = 16 MB

# Row in the Chat section: how long finished sessions stay in Chat's Done list and the notch's Completed tab. Title Case.
settings-keep-finished-sessions = Keep Finished Sessions

# Choice of the Keep Finished Sessions row: one day.
settings-keep-finished-sessions-v1d = 1 Day

# Choice of the Keep Finished Sessions row: seven days.
settings-keep-finished-sessions-v7d = 7 Days

# Choice of the Keep Finished Sessions row: thirty days.
settings-keep-finished-sessions-v30d = 30 Days

## Agents page

# Name of the tool whose hooks the Agents page shows.
settings-tool-claude-code = { -brand-claude-code }

# Section title on the Agents page: the tool's program on this Mac and on other machines.
settings-client-title = Client

# Shown in the Client section while the daemon is asked.
settings-client-looking = Looking…

# Shown in the Client section when the daemon can't be reached.
settings-client-not-running = { -brand-notchling } isn't running

# Shown in the Client section when the tool's program was not found.
settings-client-not-found = Not found

# Line in the Client section. $path is where the program is and $version its version.
settings-client-found = Found at { $path } · { $version }

# Line in the Client section when the install method is known. $method says how it was installed.
settings-client-found-by = Found at { $path } · { $version } · { $method }

# Part of the Client section's line when the program's version could not be read.
settings-client-version-unknown = version unknown

# Part of a machine's line in the Client section: the tool is not installed there.
settings-client-not-installed = Not installed

# Button in the Client section that asks for the newest version again.
settings-client-check-again = Check Again

# Button in the Client section that updates the tool on this Mac.
settings-client-update = Update

# Button in the Client section that backs out of going back to an older version.
settings-client-cancel = Cancel

# Note beside the Update button when the Install switch is off.
settings-client-install-first = Turn on Install in Settings first

# Line in the Client section before the tool has ever been checked.
settings-client-not-checked = Not checked yet

# Line in the Client section while a check runs.
settings-client-checking = Checking…

# Line in the Client section when the check could not decide; it will run again.
settings-client-cant-tell = Couldn't tell yet. Trying again in a couple of minutes.

# Section title on the Agents page: the hooks Notchling puts into the tool's settings.
settings-hooks = Hooks

# Shown above the hooks while Notchling reads the tool's settings file.
settings-hooks-checking = Checking { -brand-claude-code }'s settings

# Under a hook with no description of its own.
settings-hooks-other = Runs { -brand-notchling }'s hook

# Note under the hooks.
settings-hooks-footer = Read from { -brand-claude-code }'s settings.json when Settings opened. Install Hook in Welcome adds or changes them.

# Note under the hooks. claude -p is a command; keep it as it is.
settings-hooks-pass-note = The permission and question hooks pass straight through, and { -brand-claude } asks in its terminal, when the daemon, the app or Act on Sessions is off, and in a claude -p run. The Artifact hooks work without them.

# State tag of a hook: it is in the settings file.
settings-hook-installed = Installed

# State tag of a hook: it is not in the settings file.
settings-hook-missing = Not installed

# State tag of a hook: it was written by the old Swift app.
settings-hook-swift = Swift app

# State tag of a hook: it is in the file but Notchling does not manage it.
settings-hook-not-managed = Not managed

# What the PermissionRequest hook does.
settings-hook-permission-request = { -brand-claude }'s permission asks show in the notch, in Chat and on the phone, not only in the terminal.

# What the AskUserQuestion hook does.
settings-hook-ask-user-question = { -brand-claude }'s multiple-choice questions can be answered from the notch, Chat or the phone.

# What the hook before a read of an Artifact page does.
settings-hook-artifact-read = When { -brand-claude } reads a page saved on this Mac, it is given the local copy's path instead of the live page.

# What the hook after an Artifact publish does. notchling pages is a command; keep it as it is.
settings-hook-artifact-saved = After a publish, a local copy is saved for the Pages window and notchling pages.

# What the hook after a failed Artifact read does.
settings-hook-artifact-read-failed = When a page read fails (a 404 or another account's page), { -brand-claude } gets the local copy's path.

# What the hook before every tool call does. A cluster is a group of Macs and servers.
settings-hook-fence = Keeps a cluster session from running tool calls here once it moved to another machine.

# What the cost guard hook before Bash, Read and helper calls does at either active level.
settings-hook-guard-tools = Checks Bash, Read and helper calls. Log records findings. Block records findings and can deny a call.

# What the cost guard hook when a helper starts does.
settings-hook-guard-start = Tells the cost guard a helper started, so it can count helpers working at once.

# What the cost guard hook when a helper stops does.
settings-hook-guard-stop = Tells the cost guard a helper stopped, so it stops counting it.

# What the Gate on Stop hook does when the agent ends a turn.
settings-hook-gate-stop = Runs the fast checks of a project with Gate on Stop on when the agent ends a turn.

# Shown above the hooks when the settings file was left alone because it is not valid JSON.
settings-hooks-refused-invalid-json = { -brand-claude-code }'s settings.json was left alone: it isn't valid JSON.

# Shown above the hooks when the settings file was left alone because it is not a JSON object.
settings-hooks-refused-not-object = { -brand-claude-code }'s settings.json was left alone: it isn't a JSON object.

# Shown above the hooks when the settings file was left alone because a key is written twice.
settings-hooks-refused-twice = { -brand-claude-code }'s settings.json was left alone: it has a key written twice.

# Shown above the hooks when the settings file was left alone because hooks is not an object.
settings-hooks-refused-hooks-not-object = { -brand-claude-code }'s settings.json was left alone: it has hooks that aren't an object.

# Shown above the hooks when the settings file was left alone because a hook event is not a list.
settings-hooks-refused-event-not-list = { -brand-claude-code }'s settings.json was left alone: it has a hook event that isn't a list.

# Shown above the hooks when the settings file was left alone because it is a link to nothing.
settings-hooks-refused-broken-link = { -brand-claude-code }'s settings.json was left alone: it is a link to a missing file.

# Shown above the hooks when the settings file was left alone because it is not a regular file.
settings-hooks-refused-not-regular = { -brand-claude-code }'s settings.json was left alone: it isn't a regular file.

# Shown above the hooks when the settings file was left alone because it is too big.
settings-hooks-refused-too-big = { -brand-claude-code }'s settings.json was left alone: it is too big.

# Shown above the hooks when the settings file was left alone because it can't be written.
settings-hooks-refused-read-only = { -brand-claude-code }'s settings.json was left alone: it is read-only.

# Shown above the hooks when the settings file was left alone because it is not UTF-8 text.
settings-hooks-refused-not-utf8 = { -brand-claude-code }'s settings.json was left alone: it isn't UTF-8 text.

# Shown above the hooks when the settings file was left alone and the reason is not known.
settings-hooks-refused-unreadable = { -brand-claude-code }'s settings.json was left alone: it can't be read.

# Section title on the Agents page: what Notchling does for a tool that the tool does not do itself.
settings-capabilities-title = What { -brand-notchling } Can Do

# Note under What Notchling Can Do. notchling providers is a command; keep it as it is.
settings-capabilities-footer = Anything not listed works natively for that tool. notchling providers prints every row.

# Tag on a capability: the tool lacks it and Notchling does it itself.
settings-capability-fallback = { -brand-notchling }'s own

# Tag on a capability: it does not apply to this tool.
settings-capability-not-applicable = Not applicable

# Tag on a capability: Notchling has not built it for this tool yet.
settings-capability-gap = Not built yet

## Activity page

# Filter chip and tag on the Activity page: calls that agents made.
settings-activity-kind-agents = Agents

# Filter chip and tag on the Activity page: an operation that was refused.
settings-activity-kind-refused = Refused

# Filter chip and tag on the Activity page: an operation that failed.
settings-activity-kind-failed = Failed

# Filter chip and tag on the Activity page: an operation that was done.
settings-activity-kind-acted = Acted

# Filter chip and tag on the Activity page: a setting that changed.
settings-activity-kind-setting = Setting

# Filter chip and tag on the Activity page: an inbox item that was answered.
settings-activity-kind-inbox = Inbox

# Filter chip and tag on the Activity page: the account in use was switched.
settings-activity-kind-account-switch = Account Switch

# Activity row: the user switched the account. $tool is the tool's name.
settings-activity-switch-by-hand = { $tool }, switched by hand

# Activity row: the account was switched automatically at a usage limit. $tool is the tool's name.
settings-activity-switch-by-limit = { $tool }, switched at a usage limit

# Activity row: the account was switched together with every session. $tool is the tool's name.
settings-activity-switch-by-move-all = { $tool }, switched by Move All

# Activity row: the account was changed by something other than this app. $tool is the tool's name.
settings-activity-switch-outside = { $tool }, changed outside { -brand-notchling }

# Activity row about adding a login. $tool is the tool's name.
settings-activity-login-added = { $tool }, adding a login

# Activity row about removing a login. $tool is the tool's name.
settings-activity-login-removed = { $tool }, removing a login

# Activity row about renewing a saved login. $tool is the tool's name.
settings-activity-login-renewed = { $tool }, renewing a saved login

# Filter chip with a count. $label is the kind, for example Refused; $count is how many rows have it.
settings-activity-chip = { $label } { NUMBER($count) }

# Placeholder of the search box on the Activity page.
settings-activity-search = Search Operation or Result

# Button on the Activity page.
settings-activity-refresh = Refresh

# The Refresh button while it reloads.
settings-activity-refreshing = Refreshing…

# Shown on the Activity page while the first load runs.
settings-activity-loading = Loading…

# Shown on the Activity page when nothing was recorded.
settings-activity-empty = No activity yet

# Shown on the Activity page when the filter or the search matches nothing.
settings-activity-no-match = Nothing matches

# Who did it, for a row that came from the phone. $who is the phone's name.
settings-activity-from-phone = { $who } (phone)

# Who did it, for a row an agent made. $tool is the tool, for example claude or codex.
settings-activity-from-agent = { $tool }

# Who did it, for a row an agent made when its transcript names the agent. $tool is the tool and $agent is the agent's kind, main or subagent.
settings-activity-from-agent-as = { $tool }, { $agent } (as its transcript says)

# Added to who did it for an agent's row when the session's name is known. $place is who did it and $session is the session's name.
settings-activity-in-session = { $place } in { $session }

# Added to who did it when Notchling can't vouch for the agent. $place is who did it.
settings-activity-not-verified = { $place }, not verified

# Second line of a row. $who is who asked and $result what came of it.
settings-activity-line = { $who } · { $result }

# Second line of a row that has a detail. $who is who asked, $result what came of it and $detail why.
settings-activity-line-detail = { $who } · { $result } · { $detail }

# Note under the list when there are more rows than it shows. $shown is how many show and $total how many there are.
settings-activity-showing = Showing the newest { NUMBER($shown) } of { NUMBER($total) } rows

# Note under the list when the daemon sent only the newest rows.
settings-activity-truncated = The oldest rows are not shown

# Time of a row from earlier today, in the 12-hour clock before noon. $hour is 1 to 12 and $minute two digits.
settings-activity-time-am = { $hour }:{ $minute } AM

# Time of a row from earlier today, in the 12-hour clock from noon on.
settings-activity-time-pm = { $hour }:{ $minute } PM

# Time of a row from another day this year. $month is the short month name, $day the day and $clock the time.
settings-activity-time-date = { $month } { $day }, { $clock }

# Time of a row from another year. $year is the year.
settings-activity-time-date-year = { $month } { $day }, { $year }, { $clock }

# Short month name in a row's time.
settings-activity-month-jan = Jan

# Short month name in a row's time.
settings-activity-month-feb = Feb

# Short month name in a row's time.
settings-activity-month-mar = Mar

# Short month name in a row's time.
settings-activity-month-apr = Apr

# Short month name in a row's time.
settings-activity-month-may = May

# Short month name in a row's time.
settings-activity-month-jun = Jun

# Short month name in a row's time.
settings-activity-month-jul = Jul

# Short month name in a row's time.
settings-activity-month-aug = Aug

# Short month name in a row's time.
settings-activity-month-sep = Sep

# Short month name in a row's time.
settings-activity-month-oct = Oct

# Short month name in a row's time.
settings-activity-month-nov = Nov

# Short month name in a row's time.
settings-activity-month-dec = Dec

# Result under an Activity row after Check Against the Audit Log: the entry is the one that was sealed.
settings-activity-check-matches = Matches the sealed entry

# Result under an Activity row after Check Against the Audit Log: the entry was changed.
settings-activity-check-differs = Doesn't match the sealed entry

# Result under an Activity row after Check Against the Audit Log: the entry was never sealed.
settings-activity-check-unsealed = That entry isn't sealed

# Result under an Activity row when the daemon sent nothing for the entry.
settings-activity-check-no-entry = The daemon didn't send that entry

# Result under an Activity row when the row left the list while it was checked.
settings-activity-check-gone = That row is no longer listed

# Button under an Activity row while the check runs.
settings-activity-check-running = Checking…

# Button under an Activity row that compares the entry with the audit log.
settings-activity-check-button = Check Against the Audit Log

# Note under an Activity row the app recorded while the daemon was down.
settings-activity-spooled = Recorded by the app while the daemon was down

# Detail line under an Activity row. $event is the name of the event.
settings-activity-detail-event = Event: { $event }

# Detail line under an Activity row. $outcome is how the event ended.
settings-activity-detail-outcome = Outcome: { $outcome }

## Skills & Models page

# Tab of the Settings sheet: how skills and model choices work, which skills are installed and which model each job uses.
settings-page-skills = Skills & Models

# Tab of the Settings sheet: the Cost Profile, where the models and efforts per role are chosen and Set Up writes them into each tool.
settings-page-costs = Models & Costs

# Name of a tool on the Skills & Models page.
settings-tool-codex = { -brand-codex }

# Name of a tool on the Skills & Models page.
settings-tool-antigravity = { -brand-antigravity }

# Section title on the Skills & Models page: how skills and model knowledge are kept up to date.
settings-how-title = How It Works

# First line under How It Works: skills follow the app's version.
settings-how-skills = New builds can update the skills { -brand-notchling } installed when Install is on and you haven’t edited them.

# Second line under How It Works: the commands a skill calls do not change between versions.
settings-how-commands = The commands a skill runs, such as notchling delegate, stay the same from one version to the next.

# Third line under How It Works: model choices come from the providers' lists.
settings-how-models = Which model to use for a job comes from the built-in list and each provider's own list of models, so a new model needs no app update.

# Fourth line under How It Works: the user's file beats the built-in list.
settings-how-override = Your override file wins over the built-in list.

# Section title on the Skills & Models page: the skills Notchling writes for each tool.
settings-skills-title = Skills

# Shown above the skills while Notchling asks the daemon.
settings-skills-checking = Checking the skills

# Shown when the daemon is not attached, so the skills cannot be read.
settings-skills-detached = The daemon isn't attached, so the skills can't be checked.

# State tag of a skill: written, and the same as this version's text.
settings-skill-installed = Installed

# State tag of a skill: written by an older version, so its text differs.
settings-skill-out-of-date = Out of date

# State tag of a skill: not written yet.
settings-skill-not-installed = Not installed

# State tag of a skill: the tool it is for is not on this Mac.
settings-skill-tool-missing = Tool not installed

# State tag of a skill: a folder of that name is there and Notchling did not write it, so it is left alone.
settings-skill-left-alone = Left alone

# Button under the skills: writes the missing and out-of-date skills.
settings-skills-reinstall = Reinstall Skills

# Button text while the skills are being written.
settings-skills-reinstalling = Reinstalling…

# Line under the skills after a reinstall.
settings-skills-reinstalled = Skills are up to date.

# Line under the skills when the daemon's install switch is off.
settings-skills-switch-off = Skills can't be written yet: the install switch is off in the daemon.

# Note under the skills.
settings-skills-footer = Skills go in each tool's own skills folder. A tool that isn't installed is skipped, and a folder Notchling didn't write is never changed.

# Section title on the Skills & Models page: the model each job uses.
settings-models-title = Models by Job

# Shown above the jobs while Notchling asks the daemon.
settings-models-checking = Checking the model lists

# Shown when the daemon is not attached, so the model choices cannot be read.
settings-models-detached = The daemon isn't attached, so the model choices can't be read.

# Name of a job that a model is chosen for: review after each task.
settings-role-review = Review

# Name of a job that a model is chosen for: the review of a whole branch.
settings-role-review-final = Final Review

# Name of a job that a model is chosen for: the second review of code that touches secrets.
settings-role-review-secrets = Secrets Review

# Name of a job that a model is chosen for: the check of a spec against what was built.
settings-role-spec-check = Spec Check

# Line under a job that no model is marked for.
settings-model-no-pick = No model is marked for this job.

# Line for a model choice. $tool is the tool, $effort the effort level to run it at.
settings-model-effort = { $tool } · effort { $effort }

# Where a model choice came from: the list that ships with the app.
settings-model-source-built-in = Built-in

# Where a model choice came from: the user's own override file.
settings-model-source-override = Your override

# Where a model choice came from: the provider's own list replaced the marked model.
settings-model-source-live = Live list

# Line for a model choice when nothing in the marked model's family is on the provider's list.
settings-model-none = No model available

# Line under a model choice when the provider's list has not been read yet.
settings-model-unchecked = Not checked against the provider's list yet.

# Note under the jobs.
settings-models-footer = The same choice notchling delegate-models --for makes for an agent.

# Button under the model choices: reads each tool's own model list and updates Notchling's copy.
settings-models-refresh = Refresh Models

# Button text while the model lists are being read.
settings-models-refreshing = Refreshing…

# Line under Refresh Models when nothing changed in any tool's list.
settings-models-refreshed-none = The model lists are up to date.

# Start of the line under Refresh Models when something changed. The parts that follow are joined with commas.
settings-models-refreshed = Model lists updated:

# Part of the line under Refresh Models: models that are new. $count is how many.
settings-models-refresh-new = { $count ->
    [one] { $count } new model
   *[other] { $count } new models
}

# Part of the line under Refresh Models: models a tool no longer lists. $count is how many.
settings-models-refresh-gone = { $count ->
    [one] { $count } model gone
   *[other] { $count } models gone
}

# Part of the line under Refresh Models: models whose efforts changed. $count is how many.
settings-models-refresh-efforts = { $count ->
    [one] { $count } model with new efforts
   *[other] { $count } models with new efforts
}

# Second sentence under Refresh Models: models with no price, which are shown as tokens and left out of the totals. $count is how many.
settings-models-refresh-unpriced = { $count ->
    [one] { $count } model has no price.
   *[other] { $count } models have no price.
}

# Third sentence under Refresh Models: job choices worth a look; none is changed. $count is how many.
settings-models-refresh-picks = { $count ->
    [one] { $count } job choice to review.
   *[other] { $count } job choices to review.
}

# Sentence under Refresh Models when a tool's list could not be read, so Notchling kept what it had. $tools names them.
settings-models-refresh-unread = Couldn't read: { $tools }.

# Error under Refresh Models. $why says what went wrong.
settings-models-refresh-failed = Couldn't refresh the models: { $why }

# Note under the model choices.
settings-models-refresh-footer = Refresh Models reads each tool's own list of models and efforts and updates Notchling's copy and its skills. It never changes which model a job uses.

# Section title on the Skills & Models page: the user's own model list.
settings-override-title = Override

# Line in the Override section when there is no file.
settings-override-missing = No override file yet. Open Override File makes an empty one.

# Line in the Override section when the file is in use.
settings-override-found = Your override file is in use.

# Line in the Override section when the file can't be read as an override.
settings-override-unreadable = The file isn't a JSON object, so it is ignored.

# Button in the Override section: opens the file in the user's editor, making it first if it is missing.
settings-override-open = Open Override File

# Button in the Override section: reads the model choices again.
settings-override-reload = Reload

# Error when the empty override file could not be made. $why says what went wrong.
settings-override-failed = Couldn't make the override file: { $why }

# Note under the Override section.
settings-override-footer = An entry here replaces the built-in one for the same model. Model choices change on Reload; prices, windows and names apply when the daemon starts.

# Shown on the Skills & Models page when the daemon's answer isn't in a shape this version of the app reads.
settings-reply-unreadable = The daemon's answer isn't one this app reads.

# Line under Reinstall Skills when one skill could not be written. $skill is the skill's folder name, $why what went wrong.
settings-skill-error = { $skill }: { $why }

## Cluster section

# Section title on the General page, shown only on a Mac that is in a cluster.
settings-section-cluster = Cluster

# Row in the Cluster section. It is not offered in v1: a Standby never takes over by itself.
settings-cluster-failover = Automatic Failover

# Line in the Automatic Failover row. Move to <name> Now is the button in the cluster view, <name> being a machine.
settings-cluster-failover-unavailable = Not available yet. To move the primary, use Move to <name> Now in the cluster view, or the Machines popup on your phone.

## Semantic Search

# Switch in the Search section: search by meaning as well as by the words typed. Title Case.
settings-semantic-search = Semantic Search

# Line under the Semantic Search switch.
settings-semantic-search-about = Finds sessions and pages by what they mean. The models are kept on this Mac, and nothing you search for leaves it.

# Name of a model in the Semantic Search list: good for English and Vietnamese. Title Case.
settings-model-standard = Standard

# Line under the Standard model. The sizes and times are measured; keep the numbers.
settings-model-standard-about = Good for English and Vietnamese. 195 MB. About 4 ms a search; the first index takes about 20 minutes.

# Name of a model in the Semantic Search list: helps search find Vietnamese typed without accents. Title Case.
settings-model-accent-helper = Accent Helper

# Line under the Accent Helper model. The sizes are measured; keep the numbers.
settings-model-accent-helper-about = Finds Vietnamese typed without accents. 434 MB download, 54 MB kept. Instant.

# Name of a model in the Semantic Search list: a larger model for hard questions. Title Case.
settings-model-large = Large

# Line under the Large model. The sizes are measured; keep the numbers.
settings-model-large-about = Better on hard questions. 669 MB. Slower to search and index.

# Small tag on the models Notchling suggests. Title Case.
settings-model-recommended = Recommended

# Button on a model that is not on this Mac. Title Case.
settings-model-download = Download

# Button on a model that is downloading. Title Case.
settings-model-cancel = Cancel

# Button on a model that is on this Mac: deletes its files and its vectors. Title Case.
settings-model-remove = Remove Model

# Progress on a model that is downloading. $done and $total are whole numbers of megabytes.
settings-model-downloading = Downloading { NUMBER($done) } of { NUMBER($total) } MB

# Line on a model whose download failed. $why is a short plain reason from Notchling.
settings-model-failed = The download failed. { $why }

# Line on a model that is downloaded and ready.
settings-model-ready = On this Mac

# Button that pauses building the index by meaning. Title Case.
settings-semantic-pause = Pause

# Button that continues building the index by meaning. Title Case.
settings-semantic-resume = Resume

# Line while the index by meaning is being built. $done and $total are whole numbers of passages.
settings-semantic-indexing = Indexing { NUMBER($done) } of { NUMBER($total) } passages

# Line under the model list: where the Standard model's tokenizer comes from. Keep Gemma 3 and the Gemma Terms of Use as they are.
settings-model-gemma = The Standard model's tokenizer comes from Gemma 3, so the Gemma Terms of Use apply to it.

# Line under the model list: what a download fetches.
settings-model-hosts = A download asks huggingface.co for the model's files and checks each one before it is kept.

## Attention

# Row in the Attention section: how hard Notchling tries to reach you.
settings-attention-level = Level

# Choice of the Attention Level row.
settings-attention-level-calm = Calm

# Choice of the Attention Level row.
settings-attention-level-normal = Normal

# Choice of the Attention Level row.
settings-attention-level-urgent = Urgent

# Description under the Attention section. Only agents that are stopped and waiting for an answer get attention.
settings-attention-footer = Only an agent that is stopped and waiting for you gets attention. Calm opens the notch quietly and posts a silent banner. Normal adds a banner with a sound that returns after 1 and 3 minutes. Urgent keeps the notch open and repeats until you answer.

# Description under the Attention section when the notch is turned off.
settings-attention-footer-no-notch = The notch is off, so banners lead. Calm posts silent banners. Normal adds a sound that returns after 1 and 3 minutes and bounces the Dock. Urgent repeats the sound and bounces the Dock until you answer.

# Row in the Attention section: the sound a banner plays.
settings-attention-sound = Sound

# Button on the Attention Sound row that plays the sound once.
settings-attention-play = Play

# Row in the Attention section when macOS does not allow Notchling's notifications.
settings-attention-denied = Notifications are off for Notchling

# Button on the denied row that opens the macOS Notifications settings.
settings-attention-open-settings = Open System Settings


# Switch on the Skills & Models page for updating already-installed skills and hook entries.
settings-skills-auto-update = Keep { -brand-notchling }'s skills up to date

# Switch on the Skills & Models page: on lets Notchling Agent also load the skills in the Claude Code skills folder.
settings-agent-share-claude-skills = Let { -brand-notchling } Agent use { -brand-claude-code }'s skills

# One Inbox notice after a startup update rewrites installed skills or hooks.
settings-skills-auto-update-notice = { -brand-notchling } Skills and Hooks Updated
settings-skills-auto-update-notice-part = { $tool } · { $name }
settings-skills-auto-update-notice-hook = { -brand-claude-code } · { $slot }

# Actions on an out-of-date skill.
settings-skill-show-changes = Show Changes
settings-skill-hide-changes = Hide Changes
settings-skill-update = Update
settings-skill-updated = Skill updated.
settings-skill-loading-changes = Checking for changes…
settings-skill-changed-since-plan = This skill changed since it was checked. Review it again before updating.
settings-skill-preview-unavailable = Couldn’t show the changes to this skill.

## Delivery page

# Note under the tabs on the Delivery page.
settings-delivery-intro = The rules for how a project's changes reach its default branch. A change here is proposed as a pull request and takes effect once it lands.

# Heading of the project picker on the Delivery page.
settings-delivery-project = Project

# Shown on the Delivery page when no project with a GitHub repository is followed.
settings-delivery-no-projects = No followed project has a GitHub repository yet.

# Shown on the Delivery page while a project's rules are read.
settings-delivery-loading = Reading the rules…

# Shown on the Delivery page when the rules could not be read; $why is the reason in English.
settings-delivery-read-failed = The rules couldn't be read: { $why }

# Shown on the Delivery page when the app has no connection to the daemon.
settings-delivery-detached = The daemon isn't running, so Delivery can't be read.

# State line when the project's rules file is on its default branch.
settings-delivery-base-valid = Rules file found on the default branch.

# State line when the project has no rules file; the fields show the defaults.
settings-delivery-base-missing = This project has no rules file yet. The fields show the defaults.

# State line when the rules file can't be used; $why is the reason in English.
settings-delivery-base-broken = The rules file can't be used: { $why }

# Button on the Delivery page that opens the first pull request for a project without a rules file. Title Case.
settings-delivery-adopt = Adopt Delivery

# Note next to that button.
settings-delivery-adopt-note = Opens a pull request that adds the rules file with these fields.

# Section title on the Delivery page: which paths land on their own, with an agent or with the maintainer. Title Case.
settings-delivery-tiers = Tiers

# Title of a path list: what lands on its own.
settings-delivery-t0 = Lands on its own (T0)

# Title of a path list: new files that land on their own.
settings-delivery-t0-new = New files that land on their own (T0)

# Title of a path list: what waits for the maintainer.
settings-delivery-t2 = Waits for the maintainer (T2)

# Note under the path lists.
settings-delivery-t1-note = Everything else is for an agent to approve (T1).

# Shown in a path list with no paths.
settings-delivery-no-paths = No paths

# Title of the list of the people who can approve a change that waits for the maintainer.
settings-delivery-approvers = Approvers

# Shown in the approvers list when it is empty.
settings-delivery-no-approvers = No approvers

# Placeholder of the field that adds an approver.
settings-delivery-approver-placeholder = A GitHub login

# Note under the approvers list.
settings-delivery-approvers-note = A new rules file needs at least one approver, a GitHub login that can approve a change to the tiers.

# Placeholder of the field that adds a path to a list.
settings-delivery-path-placeholder = A path such as docs/**

# Button that adds the typed path to a list.
settings-delivery-add = Add

# Section title on the Delivery page: how large a change may be. Title Case.
settings-delivery-size = Size Caps

# Field title: the most lines a T0 change may have.
settings-delivery-size-t0-lines = T0 lines

# Field title: the most lines a T1 change may have.
settings-delivery-size-t1-lines = T1 lines

# Field title: the most files a T1 change may touch.
settings-delivery-size-t1-files = T1 files

# Field title: the most commits a T1 change may have.
settings-delivery-size-t1-commits = T1 commits

# Field title: the bot whose review an agent's change needs.
settings-delivery-reviewer = Reviewer rule

# Placeholder of the reviewer field.
settings-delivery-reviewer-placeholder = No reviewer needed, or a bot such as name[bot]

# Section title on the Delivery page: the merge train. Title Case.
settings-delivery-train = Merge Train

# Status of the merge train.
settings-delivery-train-on = The train is on.
settings-delivery-train-off = The train is off.

# Buttons that turn the merge train on or off. Title Case.
settings-delivery-train-turn-on = Turn On
settings-delivery-train-turn-off = Turn Off

# Shown under the train row when turning it on or off failed. { $why } is the reason.
settings-delivery-train-failed = The train couldn't be changed: { $why }

# Section title on the Delivery page: the release switch. Title Case.
settings-delivery-release = Release

# Status of the release switch.
settings-delivery-release-on = Agents may cut a Beta and promote it to Stable.
settings-delivery-release-off = Agents may not cut or promote a release.

# Buttons that turn the release switch on or off. Title Case.
settings-delivery-release-turn-on = Turn On
settings-delivery-release-turn-off = Turn Off

# One line under the release switch row.
settings-delivery-release-note = Even with the switch on, a Beta is cut only when you press Cut Beta on its card, and Stable needs a passing smoke run of the Beta.

# Shown under the release row when turning it on or off failed. { $why } is the reason.
settings-delivery-release-failed = The release switch couldn't be changed: { $why }

# Field title: how many changes the train tests and lands together.
settings-delivery-batch = Batch size

# Field title: how far the merge train may go on its own. The five choices follow; keep them short.
settings-delivery-phase = Phase
settings-delivery-phase-shadow = Shadow
settings-delivery-phase-train = Train
settings-delivery-phase-small = Small
settings-delivery-phase-reviewer = Reviewer
settings-delivery-phase-full = Full

# One line under the Phase choice for the phase picked.
settings-delivery-phase-note-shadow = Shadow: the train does not run. Changes are only tiered and counted.
settings-delivery-phase-note-train = Train: the train lands only changes you approved at their latest commit.
settings-delivery-phase-note-small = Small: the train also lands small changes in the auto zone with no approval. Raise it only after a week at Train.
settings-delivery-phase-note-reviewer = Reviewer: the train also lands normal changes the reviewer bot approved. Raise it only after a week at Small.
settings-delivery-phase-note-full = Full: every change may merge on evidence, except the paths that always wait. Raise it only after a week at Reviewer.

# Counts under the merge train; $landed, $held and $ejected are numbers.
settings-delivery-train-counts = { $landed } landed · { $held } held · { $ejected } sent back

# Section title on the Delivery page: where builds run. Title Case.
settings-delivery-runners = Runners

# Name of a lane in Runners.
settings-delivery-os-linux = Linux
settings-delivery-os-windows = Windows
settings-delivery-os-macos = macOS

# Choice for a lane: GitHub's own machines.
settings-delivery-runner-github = GitHub

# Choice for a lane: the user's own machines.
settings-delivery-runner-own = Own Machines

# Labels a lane's own machines carry; $labels is a list.
settings-delivery-runner-labels = Labels: { $labels }

# Field title: how many jobs one of the user's own machines runs at once.
settings-delivery-max-jobs = Jobs per machine

# Note under Runners.
settings-delivery-runners-note = Notchling never edits the workflow itself. The runners are the rule it follows.

# Section title on the Delivery page: what would change. Title Case.
settings-delivery-changes = Changes

# Shown under Changes when nothing is edited.
settings-delivery-no-changes = Nothing changed yet.

# Shown under Changes while the daemon works out the effect.
settings-delivery-checking = Checking the change…

# Shown under Changes when a project without a file has edits but no approver yet.
settings-delivery-add-approver-first = Add an approver first; the change is checked once there is one.

# One changed field; $key is its name, $from and $to its old and new value.
settings-delivery-change-line = { $key }: { $from } → { $to }

# Shown under the changed fields while the daemon tiers the recent merged pull requests with the new rules.
settings-delivery-tiering-checking = Checking recent pull requests…

# Shown under the changed fields when the recent pull requests could not be read; $why is the reason.
settings-delivery-tiering-failed = Recent pull requests could not be tiered: { $why }

# Heading of the tier preview; $count is the pull requests looked at.
settings-delivery-tiering-heading = { $count ->
    [one] The last merged pull request, tiered
   *[other] The last { NUMBER($count) } merged pull requests, tiered
}

# One line of the tier preview; $label is Now or After, the rest are counts.
settings-delivery-tiering-counts = { $label }: T0 { NUMBER($t0) }, T1 { NUMBER($t1) }, T2 { NUMBER($t2) }

# The first word of the tier preview line for the rules on the default branch.
settings-delivery-tiering-now = Now

# The first word of the tier preview line for the rules with the change.
settings-delivery-tiering-after = After

# Shown when no recent pull request would change tier.
settings-delivery-tiering-none = No recent pull request would change tier.

# One pull request that would change tier; $number its number, $from and $to the tiers, $title its title.
settings-delivery-tiering-moved = #{ $number } { $from } → { $to }  { $title }

# Shown when only part of the recent history could be read.
settings-delivery-tiering-partial = Only part of the history was read.

# Says what the tier preview looks at.
settings-delivery-tiering-note = The preview judges paths, sizes and commits, not what the code does.

# The word for an empty value in a changed field.
settings-delivery-empty-value = none

# Note under the buttons that propose a change.
settings-delivery-save-note = Saving opens a pull request. Nothing changes on the default branch until it lands, and a change to the tiers needs the maintainer.

# Button that opens the pull request. Title Case.
settings-delivery-save = Propose Change

# Button that drops the edits. Title Case.
settings-delivery-discard = Discard

# Shown after the pull request opened; $number is its number.
settings-delivery-opened = Pull request #{ $number } is open.

# Link that opens the pull request in the browser. Title Case.
settings-delivery-open-pull = Open on GitHub

# Shown when the same change is already a pull request.
settings-delivery-already = This change is already proposed.

# Shown when the pull request could not be opened; $why is the reason in English.
settings-delivery-save-failed = The pull request wasn't opened: { $why }

# Section title on the Delivery page: how the project is doing. Title Case.
settings-delivery-status = Status

# Button that measures the project now. Title Case.
settings-delivery-measure = Measure Now

# Shown under Status before any numbers were taken.
settings-delivery-no-numbers = No numbers yet. Measure Now takes the first.

# Shown under Status while the numbers are read.
settings-delivery-reading = Reading the numbers…

# Line under Status; $count is the merged changes and $days the days they cover.
settings-delivery-merged = { $count ->
    [one] { NUMBER($count) } change merged in { NUMBER($days) } days
   *[other] { NUMBER($count) } changes merged in { NUMBER($days) } days
}

# Line under Status: how many times the default branch was red.
settings-delivery-main-red = { $count ->
    [one] The default branch went red { NUMBER($count) } time
   *[other] The default branch went red { NUMBER($count) } times
}

# Line under Status; $rate is a percentage, or a dash when unknown.
settings-delivery-flake = Flaky runs: { $rate }

# Line under Status; $rate is a percentage, or a dash when unknown.
settings-delivery-follow-ups = Changes that needed a follow-up: { $rate }

# Note under Status when part of the history was not read.
settings-delivery-partial = Part of the history wasn't read, so these numbers are partial.

# Name of the Notchling Agent tab on the Agents page.
settings-tool-notchling-agent = { -brand-notchling } Agent

# Tag beside a tool's name on the Agents page: the tool works, but parts a person expects from it are not built yet.
settings-agent-preview = Preview

# Section title on the Notchling Agent tab of the Agents page.
settings-section-notchling-agent = { -brand-notchling } Agent

# Refusal when an agent asks to turn a setting on while another setting it depends on is off. { $title } is the setting asked for, { $needs } the setting that must be on first; both are setting names.
settings-needs-other-on = { $title } can't be turned on while { $needs } is off. It would let a session reach what { $needs } keeps closed. The user turns { $needs } on in Notchling first.

# Note under the Notchling Agent section.
settings-footer-notchling-agent = A session uses these when it is started without an endpoint or a mode. Full is never a default: you choose it for one session.

# Row in the Notchling Agent section: the saved endpoint a session uses when none is named. A list of saved endpoints follows.
settings-agent-default-endpoint = Default Endpoint

# Choice in the Default Endpoint list: no default, so a session must name an endpoint.
settings-agent-endpoint-none = None

# Row in the Notchling Agent section with a button that opens the Notchling Agent tab of Accounts, where endpoints are added.
settings-agent-endpoints = Endpoints

# Button on the Endpoints row that opens Accounts on its Notchling Agent tab.
settings-agent-manage-in-accounts = Manage in Accounts

# Row in the Notchling Agent section: the mode a session starts in when none is named.
settings-agent-default-mode = Default Mode

# Choice for the default mode: the agent reads and plans but changes nothing.
settings-agent-default-mode-plan = Plan

# Choice for the default mode: the agent asks before it changes files or runs commands.
settings-agent-default-mode-ask = Ask

# Choice for the default mode: the agent edits files without asking and still asks before commands.
settings-agent-default-mode-edits = Edits

# Choice for the default mode: a reviewer model decides the calls that would otherwise ask the user.
settings-agent-default-mode-auto = Auto

# Row in the Notchling Agent section: which model reviews the calls Auto mode would otherwise ask the user about.
settings-agent-auto-reviewer = Auto Mode Reviewer

# Choice for the Auto Mode Reviewer: the model the Cost Profile and Delegation pool name for reading work.
settings-agent-auto-reviewer-read = Read Role

# Row in the General section: how often Notchling asks GitHub about new and changed issues of followed projects. A stepper shows minutes.
settings-github-poll-minutes = Check GitHub Every

# Row in the Notchling Agent section: how long an idle session stays open before it closes. A stepper shows minutes.
settings-agent-idle-minutes = Keep Idle Sessions For

# Number shown on a stepper that counts percent. $value is the number.
settings-stepper-percent = { NUMBER($value) }%

# Number shown on a stepper that counts minutes. $value is the number.
settings-stepper-minutes = { NUMBER($value) } min

# Number shown on a stepper that counts gigabytes of disk space. $value is the number.
settings-stepper-gigabytes = { NUMBER($value) } GB

# Row in the Delegation section: the free disk space a delegated job that may edit files needs before it starts. A stepper shows gigabytes.
settings-disk-min-free-for-write-gb = Free Space for Editing Jobs

# Row in the Delegation section: under this much free space on the data disk, the Inbox shows a warning. A stepper shows gigabytes.
settings-disk-warn-free-gb = Warn When Free Space Is Under

# Row in the Delegation section: under this much free space on the data disk, running jobs that may edit files are paused. A stepper shows gigabytes.
settings-disk-pause-free-gb = Pause Jobs When Free Space Is Under

# Section title on the Notchling Agent tab: the MCP servers the agent can use.
settings-mcp-section = MCP Servers

# Shown in the MCP Servers section when none is added yet.
settings-mcp-none = No MCP servers yet.

# Shown under the MCP Servers list: how to type a server to add. The text vault:entry is typed as written and names a Secret Vault entry.
settings-mcp-note = Type a name and a command, or a name and an address. A secret stays in the Vault: write KEY=vault:entry, never the value.

# Placeholder of the field where a new MCP server is typed.
settings-mcp-placeholder = docs npx -y docs-server

# Button that adds the MCP server typed in the field.
settings-mcp-add = Add

# Button that removes one MCP server from the list.
settings-mcp-remove = Remove

# Button that copies the MCP servers set up in Claude Code into the list.
settings-mcp-import = Import from Claude Code

# Shown on an MCP server's row: the Secret Vault entries it uses. $entries is a comma list of entry names, never a secret.
settings-mcp-vault = Vault: { $entries }

# Shown after importing MCP servers from Claude Code. $added is how many were added, $kept how many were there already, $needs how many secrets are still to be saved in the Secret Vault.
settings-mcp-imported = { $added } added, { $kept } already there, { $needs } secrets to save in the Vault.

# Shown after importing MCP servers when some were left out because a secret sits in their command or address. $names is a comma list of server names.
settings-mcp-import-skipped = Left out, a secret is in the command or address: { $names }.

# Shown when importing finds no MCP server in Claude Code.
settings-mcp-import-none = No MCP servers found in Claude Code.

# Shown when the text typed for a new MCP server is not a name with a command or an address.
settings-mcp-bad-text = Type a name, then a command or an address.

# Shown when the text typed for a new MCP server holds what looks like a secret, or a vault:entry that can't be read. The text vault:entry is typed as written and names a Secret Vault entry.
settings-mcp-secret = A secret never goes here. Save it in the Vault and write KEY=vault:entry.

# Button in Settings that opens the sheet to add an MCP server to Claude Code, not to Notchling's own agent.
settings-mcp-claude-add = Add Claude Code MCP Server…


## Descriptions: one line under each setting, saying what it does for you. A setting's description is settings-about-<setting key>; a switch on the Permissions page is settings-about-switch-<switch>; a row with a button is settings-about-press-<button>.

# Under Appearance.
settings-about-appearance = Shows { -brand-notchling } light, dark or the same as your Mac.

# Under Check for updates automatically.
settings-about-check-for-updates = Tells you when a newer { -brand-notchling } is out.

# Under Download updates automatically.
settings-about-download-updates-automatically = Downloads a newer { -brand-notchling } in the background, so Update installs it in one click.

# Under Show What's New After Updates. What's New is the sheet's name.
settings-about-show-whats-new = Shows what changed the first time you open Chat after an update.

# Under Show in Dock.
settings-about-show-in-dock = Keeps the { -brand-notchling } icon in the Dock.

# Under the Search Shortcut.
settings-about-search-shortcut = Opens Search from any app.

# Under the Inbox Shortcut.
settings-about-inbox-shortcut = Opens the Inbox from any app.

# Under Semantic Search.
settings-about-semantic-search = Finds what you mean, not only the words you type.

# Under the row that sets how far back Search looks.
settings-about-search-index-range = Sets how far back Search looks through your sessions.

# Under the row that picks what Search looks through.
settings-about-search-categories = Picks what Search looks through, for you and for agents.

# Under Act on Sessions on the Permissions page.
settings-about-switch-acting = Lets agents answer, start and stop your sessions.

# Under Phone Bridge on the Permissions page.
settings-about-switch-bridge = Lets the phone app see and answer your sessions.

# Under Logins and Lanes on the Permissions page.
settings-about-switch-accounts = Lets agents sign in to accounts and switch lanes.

# Under Secret Vault on the Permissions page.
settings-about-switch-vault = Lets agents ask for passwords and tokens from the Secret Vault.

# Under Install Hooks and Skills on the Permissions page.
settings-about-switch-install = Lets agents install { -brand-notchling }'s hooks and skills into your tools.

# Under Machines on the Permissions page.
settings-about-switch-machines = Lets agents ask to reach, set up and change your machines.

# Under Maintainer Bots on the Permissions page.
settings-about-switch-bots = Lets the maintainer bots run and open pull requests.

# Under the Delegation switch for Codex.
settings-about-delegate-codex = Lets agents hand jobs to { -brand-codex }.

# Under the Delegation switch for Antigravity.
settings-about-delegate-agy = Lets agents hand jobs to { -brand-antigravity }.

# Under the Delegation switch for Notchling Agent.
settings-about-delegate-agent = Lets agents hand jobs to Notchling Agent on your saved endpoints.

# Under the Delegation switch for Claude Code.
settings-about-delegate-claude = Lets agents hand jobs to { -brand-claude-code } on your other accounts.

# Under Free Space for Editing Jobs.
settings-about-disk-min-free-for-write-gb = A delegated job that may edit files starts only when its disk has this much free.

# Under Warn When Free Space Is Under.
settings-about-disk-warn-free-gb = The Inbox warns when the disk with { -brand-notchling }'s data has less free than this.

# Under Pause Jobs When Free Space Is Under.
settings-about-disk-pause-free-gb = Running jobs that may edit files pause when the disk has less free than this.

# Under the list of Claude accounts that delegated jobs may use.
settings-about-delegate-claude-accounts = Picks which { -brand-claude-code } accounts take delegated jobs.

# Under the list of Codex accounts that delegated jobs may use.
settings-about-delegate-codex-accounts = Picks which { -brand-codex } accounts take delegated jobs.

# Under the list of Antigravity accounts that delegated jobs may use.
settings-about-delegate-agy-accounts = Picks which { -brand-antigravity } accounts take delegated jobs.

# Under Keep Mac Awake's mode: off, on, or while agents work.
settings-about-mode = Keeps your Mac from sleeping, always or while agents work.

# Under Keep display on.
settings-about-keep-display-on = Keeps the screen on too while the Mac stays awake.

# Under Continue agents after sleep.
settings-about-continue-after-sleep = Tells agents that sleep cut off to carry on when the Mac wakes.

# Under Continue agents after a network drop.
settings-about-continue-after-network-loss = Tells agents that a lost connection cut off to carry on once the network is back.

# Under Continue agents after a restart.
settings-about-continue-after-restart = Tells agents to carry on when a restart or an update of Notchling cut off their turn.

# Under Show agents in the notch.
settings-about-hide-notch = Shows your agents in the notch.

# Under Notch width.
settings-about-notch-width = Sets how wide the notch's panel opens.

# Under Animate pet.
settings-about-show-pet = Shows the animated pet in the notch.

# Under Show the last reply.
settings-about-show-last-reply = Shows an agent's last reply when you peek at the notch.

# Under Reply from the notch.
settings-about-reply-from-notch = Lets you reply to background agents from the notch.

# Under Attention.
settings-about-attention-level = Sets how hard { -brand-notchling } tries to reach you when an agent is stopped.

# Under the row with the button that plays the banner's sound.
settings-about-press-play-sound = Plays the sound a banner makes.

# Under the row shown when macOS does not allow Notchling's notifications.
settings-about-press-open-notification-settings = Opens macOS settings so banners can show.

# Under Chat history.
settings-about-chat-history = Sets how much of a long session Chat loads.

# Under Keep finished sessions.
settings-about-keep-finished-sessions = Sets how long finished sessions stay in the list.

# Under the Claude Code limit row.
settings-about-limit-mode = Tells you, or switches accounts, when { -brand-claude-code } nears its limit.

# Under the Codex limit row.
settings-about-codex-limit-mode = Tells you, or switches accounts, when { -brand-codex } nears its limit.

# Under the Antigravity limit row.
settings-about-antigravity-limit-mode = Tells you, or switches accounts, when { -brand-antigravity } nears its limit.

# Under Switch at: the percentage of a limit at which to switch.
settings-about-limit-switch-at = Sets how full an account gets before you switch.

# Under Answer prompts from the notch.
settings-about-answer-from-notch = Lets you answer questions and permission prompts from the notch.

# Under Keep local copies of artifacts.
settings-about-keep-pages = Keeps a copy of every page { -brand-claude-code } publishes.

# Under Allow network in Codex turns.
settings-about-codex-network = Lets { -brand-codex } reach the network while it works.

# Under Talk to Antigravity through.
settings-about-antigravity-channel = Picks how your messages reach { -brand-antigravity }.

# Under Open Remote Control in.
settings-about-antigravity-remote-in = Picks where Remote Control opens.

# Under Default Endpoint.
settings-about-agent-default-endpoint = Picks the endpoint a new { -brand-notchling } Agent session uses.

# Under Endpoints, with the button that opens Accounts.
settings-about-press-manage-endpoints = Adds and changes endpoints in Accounts.

# Under Default Mode.
settings-about-agent-default-mode = Picks the mode a new { -brand-notchling } Agent session starts in.

# Under Auto Mode Reviewer.
settings-about-agent-auto-reviewer = Picks the model that reviews Auto mode calls: the read role, or one model.

# Under Check GitHub Every.
settings-about-github-poll-minutes = Sets how often Notchling looks for new and changed issues on GitHub.

# Under Keep Idle Sessions For.
settings-about-agent-idle-minutes = Sets how long an idle session stays open.

# Under Let Notchling Agent use Claude Code's skills.
settings-about-agent-share-claude-skills = Lets { -brand-notchling } Agent use your { -brand-claude-code } skills.

# Under Codex uses Chrome.
settings-about-codex-use-chrome = Starts new { -brand-codex } turns with a { -brand-chrome } window they can drive.

# Under Use Chrome.
settings-about-claude-use-chrome = Starts new { -brand-claude-code } sessions with your Chrome.

# Under Scorecard on the Checks page.
settings-about-checks-scorecard = Shows which of the seven layers of checks each project has, and what is missing.

# Description of the Ask level on the Autonomy page.
settings-about-autonomy-ask = Every pull request, decision record and release waits for you.

# Description of the Tiered level on the Autonomy page. T0, T1 and T2 are the delivery tiers; D0, D1 and D2 the decision record tiers.
settings-about-autonomy-tiered = T0 and T1 changes merge on evidence; T2 changes and D2 records wait. Agents cut releases.

# Description of the Full level on the Autonomy page.
settings-about-autonomy-full = Everything merges on evidence except the paths that always wait. Agents cut releases.

# Description of the Always Wait row on the Autonomy page: the paths that wait for the maintainer at every level.
settings-about-autonomy-always-wait = The gate, rules, delivery config, .github, AGENTS.md and release keys wait at every level.

# Under Check Sets on the Checks page.
settings-about-checks-sets = Lists each project's check sets from .notchling/checks.json and the steps they run.

# Under Approval on the Checks page.
settings-about-checks-approval = Shows whether a set is approved on this Mac, changed since, or never approved.

# Under Last Run on the Checks page.
settings-about-checks-last-run = Shows each set's last run here: its result, when it ran and how long it took.
# Under Lessons on the Checks page. A lesson is an improvement Notchling can set up in a project.
settings-about-checks-lessons = Shows each lesson that fits a project, and turns one off or on there.

# Under Keep Notchling's skills up to date.
settings-about-skills-auto-update = Updates { -brand-notchling }'s skills and hooks when it starts.

## Checks page: a project's scorecard, read from its files only

# Heading of the Checks section on the Delivery page: which kinds of checks (lint, tests, CI and so on) a project has.
settings-checks-title = Checks

# Intro under the Checks heading.
settings-checks-intro = Which kinds of checks a project has, read from its files. Nothing is run.

# Button that reads the chosen project's files again.
settings-checks-rescan = Rescan

# Shown while the project's files are read.
settings-checks-scanning = Reading the project…

# Shown when no project has been scanned yet. notchling checks scan is a command, kept as written.
settings-checks-none = No project scanned yet. Run notchling checks scan in a project's folder.

# Shown when the app can't reach Notchling's background service.
settings-checks-detached = Notchling's service isn't running, so no scorecard can be read.

# Shown when the scorecard couldn't be read; $why is the reason.
settings-checks-read-failed = The scorecard couldn't be read: { $why }

# Summary under the project name: how many of the seven layers are good and how many partly there.
settings-checks-summary = { $good } of { $of } layers good, { $partial } partial

# The stacks found in the project, like rust, dart; $stacks is the list.
settings-checks-stacks = Found: { $stacks }

# Shown when no known stack (Rust, TypeScript, Python, Go, Dart, Swift) was found.
settings-checks-no-stack = No known stack found
# Shown when no programming language was recognised. { $kinds } lists file endings with a count of each, such as ".zig 12, .md 2".
settings-checks-no-stack-seen = No known stack found. Files seen: { $kinds }. You can name the build and test commands in .notchling/checks.json.

# Note on an item: in how many of the project's packages it was found.
settings-checks-packages = { $with } of { $of } packages

# Note on an optional item that wasn't found.
settings-checks-could-add = Could add

# Line under the Review check item when Notchling's own Reviewer bot is on for the project; how active the bot is follows it, such as Review only. Notchling Reviewer is the bot's name.
settings-checks-review-bot = Notchling Reviewer

# After Notchling Reviewer under the Review check item, when the project's Reviewer bot is set but the bots switch is off, so it reviews nothing. $level is how active the bot is set to be, such as Review only.
settings-checks-review-bot-bots-off = { $level }, but bots are off

# After Notchling Reviewer under the Review check item, when the project's Reviewer bot is set to only watch, so it posts no reviews and the item isn't met. $level is the name of that setting, Watch.
settings-checks-review-bot-watch = { $level }, doesn't review pull requests

# After Notchling Reviewer under the Review check item, when Notchling hasn't read its bots yet and can't tell whether the Reviewer is on.
settings-checks-review-bot-unknown = Not known yet

# Note on an item that doesn't apply to this project.
settings-checks-not-applicable = Doesn't apply

# Shown when the project had more files than are read.
settings-checks-cut = Only the first 200,000 files were read.

# Title of the per-project switch that runs the fast set when an agent ends a turn.
settings-checks-gate-title = Gate on Stop

# Title of the Rules page: the five rules a project's agents work under, each with a switch.
settings-checks-rules-title = Rules
# Under the Rules title.
settings-checks-rules-intro = The rules this project's agents work under. Each switch turns on the feature behind the rule.
# Name of rule 1: an agent's work is done only when checks prove it.
settings-checks-rules-proven-title = Done Means Proven
# Under rule 1's name.
settings-checks-rules-proven-detail = An agent's turn ends only when the project's checks pass.
# Name of rule 2: a second reviewer reads every pull request.
settings-checks-rules-person-title = A Second Pair of Eyes
# Under rule 2's name.
settings-checks-rules-person-detail = The Reviewer bot reads every pull request before it lands.
# Name of rule 3: someone other than the author grades the work.
settings-checks-rules-grader-title = An Independent Grader
# Under rule 3's name.
settings-checks-rules-grader-detail = The Verifier bot checks the change does what its issue asked.
# Name of rule 4: changes that are hard to undo wait for a person.
settings-checks-rules-doors-title = One-Way Doors Wait
# Under rule 4's name. The file is a path in the repository; keep it as is.
settings-checks-rules-doors-detail = Changes that are hard to undo wait for you. Set in the repository's .notchling/delivery.json.
# Name of rule 5: mistakes turn into rules so they don't repeat.
settings-checks-rules-corrections-title = Mistakes Become Rules
# Under rule 5's name.
settings-checks-rules-corrections-detail = Each failure goes to the mistake log, which offers a rule once it repeats.
# The rule with no switch, shown under the five rules.
settings-checks-rules-hard = Agents never merge, deploy or touch production. This rule has no switch.
# Which feature a rule's switch turns on or off. $feature is the feature's name, like Gate on Stop.
settings-checks-rules-switches = Switches { $feature }
# Feature names for settings-checks-rules-switches.
settings-checks-rules-feature-reviewer = the Reviewer bot
# Feature names for settings-checks-rules-switches.
settings-checks-rules-feature-verifier = the Verifier bot
# Feature names for settings-checks-rules-switches.
settings-checks-rules-feature-delivery = delivery tiers
# Feature names for settings-checks-rules-switches.
settings-checks-rules-feature-mistakes = the mistake log
# One line per AI tool under a rule. $tool is the tool's name, like Codex. The rule works on pull requests, whoever wrote them.
settings-checks-rules-tool-pr = { $tool }: on its pull requests
# One line per AI tool under a rule. $tool is the tool's name. The tool has no way to follow this rule yet.
settings-checks-rules-tool-gap = { $tool }: not yet
# Shown instead of the rules when no project is chosen.
settings-checks-rules-none = Choose a project to see its rules.
# Shown under the Mistakes Become Rules rule when Notchling can't read its saved switch. Nothing goes to the mistake log until the file is fixed or removed.
settings-checks-rules-broken = The saved switch can't be read, so nothing is logged. Fix or remove checks/rules.json in Notchling's data folder.
# Shown under a rule whose bot is on but its permission (grant) ran out, so the bot is skipped every time. Renew asks you on a card.
settings-checks-rules-grant-expired = On but not running: its grant expired.
# Button under a rule whose bot's grant expired. It asks on a card to give the bot its permissions again.
settings-checks-rules-renew = Renew

# One line per AI tool under Gate on Stop. $tool is the tool's name, like Claude Code. The tool waits until the checks pass.
settings-checks-gate-tool-holds = { $tool }: holds the turn
# One line per AI tool under Gate on Stop. $tool is the tool's name, like Codex. The turn ends, and a failure is sent as the next message.
settings-checks-gate-tool-after = { $tool }: feedback after the turn
# One line per AI tool under Gate on Stop. $tool is the tool's name. Its feedback is turned off for this project.
settings-checks-gate-tool-off = { $tool }: off

# Under the Gate on Stop title. $retries is how many times the agent is sent back, from the project's setting.
settings-checks-gate-intro = When an agent ends a turn, run this project's fast set. If it fails, the agent is sent back to fix it, at most { NUMBER($retries) } times.
# Under the Gate on Stop title on Windows, where the hook cannot run.
settings-checks-gate-unix-only = Gate on Stop works on macOS and Linux only.

# Button that turns Gate on Stop on for the chosen project.
settings-checks-gate-turn-on = Turn On

# Button that turns Gate on Stop off for the chosen project.
settings-checks-gate-turn-off = Turn Off

# Shown when a project has the gate on but Claude Code's Stop hook isn't installed yet.
settings-checks-gate-needs-hook = Install Hook in Settings > Agents to add the Stop hook.

# Why a project's Gate on Stop is still off though its checks pass: Claude Code's Stop hook was taken out, and the setup the user allowed didn't name it. Shown by the command and on the Gate on Stop card.
settings-checks-gate-waits-hook = Still off: the checks pass, but Claude Code's Stop hook is missing. Set up Project Checks again to add it.
# Why a setup didn't turn Gate on Stop on: the Stop hook went away after the card was written, so the card didn't name it.
settings-checks-gate-hook-unshown = Claude Code's Stop hook is missing and this card didn't say so, so Gate on Stop wasn't changed. Set up Project Checks again to add the hook.

# Name of the per-project switch on the Gate on Stop card that starts the fast set early.
settings-checks-gate-warm-title = Warm Start

# Under Warm Start: what it does. It is off unless the user turns it on.
settings-checks-gate-warm-note = Runs the fast set once the agent has been quiet for 10 seconds after an edit, so the result is often ready when the turn ends. A newer edit stops that run.

# Under Warm Start, once enough turn ends were counted. $percent is a whole number from 0 to 100.
settings-checks-gate-warm-rate = Ready at { NUMBER($percent) }% of turn ends.

# Button that turns Warm Start on for the chosen project.
settings-checks-gate-warm-on = Turn On Warm Start

# Button that turns Warm Start off for the chosen project.
settings-checks-gate-warm-off = Turn Off Warm Start

# Heading of the mistake ledger on the Checks page: failures that keep coming back.
settings-checks-mistakes-title = Repeated Mistakes

# Under that heading: what the list is.
settings-checks-mistakes-intro = Failures from the gate, CI, reviews and the guard. When one repeats, an Inbox card offers to make it a check.

# Shown when the project has no repeated mistakes.
settings-checks-mistakes-none = No repeated mistakes yet.

# One line under a mistake. $count is how often it failed in the last 14 days, $threshold how often it must fail before the card, $sessions in how many sessions.
settings-checks-mistakes-count = { NUMBER($count) } of { NUMBER($threshold) } in { NUMBER($sessions) } sessions

# A mistake's line: $count is the line above, $state one of the states below.
settings-checks-mistakes-line = { $count } · { $state }

# In `notchling checks corrections`: one project's line. $project is the project folder; $state is settings-checks-corrections-on or settings-checks-corrections-off; $read is how many of the user's messages a model sorted today, $cap the most it sorts in a day; $found how many corrections it counted so far.
settings-checks-corrections-line = { $project }: { $state }, { NUMBER($read) } of { NUMBER($cap) } messages sorted today, { NUMBER($found) } corrections counted

# The state in that line when the project's chats are read for corrections.
settings-checks-corrections-on = on

# The state in that line when they are not.
settings-checks-corrections-off = off

# In `notchling checks corrections`, under a project's line: the last error. $error is its text.
settings-checks-corrections-error = Last error: { $error }

# In `notchling checks corrections` when no project has the setting.
settings-checks-corrections-none = No project counts your corrections in chat. Turn it on with: notchling checks corrections on <path> --reason <text>

# In `notchling checks corrections on`, once the user said yes.
settings-checks-corrections-done-on = Done: Notchling counts your repeated corrections in this project's chats (the user said yes).

# In `notchling checks corrections off`.
settings-checks-corrections-done-off = Done: Notchling no longer reads this project's chats for corrections.

# notchling checks mistakes, after a reply: $card is the Inbox card's id.
settings-checks-mistakes-card = Card: { $card }

# notchling checks mistakes, after Write It: $path is the builder brief's file.
settings-checks-mistakes-brief = Brief: { $path }

# The state of a mistake, shown after its count.
settings-checks-mistakes-seen = Watching
settings-checks-mistakes-proposed = Card raised
settings-checks-mistakes-accepted = Builder writing it
settings-checks-mistakes-ruled = Now a check
settings-checks-mistakes-declined = Not now
settings-checks-mistakes-never = Never

# Heading of the evals on the Checks page: runs of the same task with and without a rule or skill.
settings-checks-evals-title = Evals

# Under that heading: what an eval is. .notchling/evals is a folder name, kept as written.
settings-checks-evals-intro = Each eval in .notchling/evals runs a task with and without a rule or skill, and the project's checks grade it.

# Shown when the project has no evals.
settings-checks-evals-none = No evals yet.

# An eval run's arms: $with and $without are passes out of runs, like 5/5 and 2/5.
settings-checks-evals-arms = with { $with } · without { $without }

# An eval run's token spend. $tokens is the count.
settings-checks-evals-tokens = { NUMBER($tokens) } tokens

# notchling checks eval, when an agent asked: $card is the Inbox card's id.
settings-checks-evals-card = Waiting for Run It on card { $card }

# The eval's grade set isn't approved on this Mac. $set is the set's name.
settings-checks-evals-not-approved = The { $set } set isn't approved on this Mac. Approve it in Settings > Checks first.

# An eval is already running for this project.
settings-checks-evals-busy = An eval is already running here.

# Button on an eval: run it now.
settings-checks-evals-run = Run Eval

# The verdict of an eval run.
settings-checks-evals-keep = Earns its place
settings-checks-evals-drop = No effect
settings-checks-evals-toolable = A check could do this
settings-checks-evals-unclear = Unclear: too few clean runs, or the arms overlap
settings-checks-evals-harmful = Harmful: worse with it

# One arm of an eval run in notchling checks eval show. $arm is with or without, $pass and $trials count runs, $tokens is the token count, $secs the seconds.
settings-checks-evals-arm-line = { $arm }: { $pass }/{ $trials } passed · { NUMBER($tokens) } tokens · { $secs } s

# The judge model's mean score for one arm, out of 10. $score is the number.
settings-checks-evals-score = judge score { $score }/10

# Shown on an eval graded only by a judge model.
settings-checks-evals-judged = Judged, not checked

# An eval that wasn't started because its judge has no model from another family than the agent. $tool is the judge's tool, codex or agy.
settings-checks-evals-judge-none = The judge needs a model from another family than the agent. Set judge.model, or pick a { $tool } model for Review in Delegation.

# The state of an eval run without a verdict yet.
settings-checks-evals-asked = Waiting for Run It
settings-checks-evals-running = Running
settings-checks-evals-failed = Failed
settings-checks-evals-declined = Not run
settings-checks-evals-stopped = Stopped

# Shown when stopping an eval run that already ended. $state is the run's state.
settings-checks-evals-already-ended = Already ended ({ $state }).

# An eval.json that can't be read. The command shows what's wrong.
settings-checks-evals-bad = This eval.json has a mistake. Run notchling checks evals to see it.

# An eval run that didn't start for another reason. The command shows why.
settings-checks-evals-not-started = The eval didn't start. Run notchling checks eval { $eval } to see why.
# Lessons are good practices that fit a project, each of them on, offered or off; notchling checks lessons lists them. Shown when no lesson fits the project.
settings-checks-lessons-none = No lesson fits this project.

# A lesson's state, the first word of its line: the project's files have it, a setup can add it, the user turned it off, or Notchling couldn't tell from the files.
settings-checks-lessons-on = On
settings-checks-lessons-offered = Offered
settings-checks-lessons-off = Off
settings-checks-lessons-unknown = Can't tell

# At the end of the line of a lesson that is off. $reason is the user's own words.
settings-checks-lessons-off-because = You said: { $reason }

# At the end of the line of a lesson that is off when an agent asked for it on a card and the user allowed it, and inside settings-checks-lessons-refused. $reason is the agent's words, not the user's.
settings-checks-lessons-by-agent = Asked by an agent: { $reason }

# At the end of the line of a lesson that changed since the user turned it off and is offered again, and on the setup card's line for it. $reason is the user's own words then.
settings-checks-lessons-was-off = You turned this off: { $reason }
# The same when an agent asked for it on a card and the user allowed it. $reason is the agent's words.
settings-checks-lessons-was-off-by-agent = This was off, asked by an agent: { $reason }

# Why a lesson can't be started or changed; shown by the command and returned to agents. $title is the lesson's title, $because is settings-checks-lessons-off-because or settings-checks-lessons-by-agent, $lesson an id like rust.rustfmt.
settings-checks-lessons-refused = { $title } is off for this project. Turn it on first. { $because }
settings-checks-lessons-has-it = The project's files already have { $title }, so there is nothing to turn off.
settings-checks-lessons-needs-reason = Say in one line why you turn it off.
settings-checks-lessons-no-id = No lesson { $lesson }.
# Why a lesson can't be turned off now: Notchling opened a pull request with its work and doesn't read whether it was closed. $title is the lesson's title, $folder the path of the folder the work was started in (the project's or one of its worktrees), $number the pull request's, $lesson an id like rust.rustfmt, $path the folder's path again, in quotes for a shell. Not Now is the button inbox-upgrade-not-now on the lesson's upgrade in Settings > Checks, which doesn't list a worktree's upgrades; don't translate the command.
settings-checks-lessons-pull-open = { $title } can't be turned off now: its work in { $folder } is in pull request #{ $number }. If that one was closed, press Not Now on its upgrade, or if Settings doesn't list it, run notchling checks upgrade not-now { $lesson } { $path }, then turn it off.
# Why an agent's request about a lesson is refused before the user is asked: the card couldn't show which project it is for.
settings-checks-lessons-unshown = A card can't show this project's path: it is too long or has characters that can't be shown. Ask the user to change the lesson in Settings > Checks.

# The reply to notchling checks lesson on for a lesson that doesn't fit the project any more, or that Notchling no longer has. $lesson is an id like rust.rustfmt.
settings-checks-lessons-not-off = { $lesson } isn't off any more. It doesn't fit this project now, so no setup offers it.
# Why an agent's request about a lesson is refused: nothing would change. $title is the lesson's title.
settings-checks-lessons-off-already = { $title } is off already.
settings-checks-lessons-not-off-now = { $title } isn't off, so there is nothing to turn on.
# Why Allow on a card about a lesson does nothing. It ends the sentence "It no longer fits: ".
settings-checks-lessons-changed = the lesson changed since the card was shown
# What notchling checks lesson prints once the user allowed the card. $lesson is an id like rust.rustfmt.
settings-checks-lessons-done-off = { $lesson } is off. No setup offers it in this project until the lesson changes.
settings-checks-lessons-done-on = { $lesson } isn't off any more.
# At the end of the line of a lesson Notchling can't tell about. $file is the file the doubt comes from: it may take the answer from another file, be too large to count, say a limit in a way Notchling can't read, or be a linter's settings file that doesn't settle the answer for the project's files. $file is the file's path, like .gitlab-ci.yml.
settings-checks-lessons-elsewhere = Notchling can't tell this for sure from { $file }.
# At the end of the line of a lesson that isn't on, and under it in Settings > Checks: a builder finished its upgrade job earlier, the job was put aside, and the work is still on its branch. $branch is that git branch.
settings-checks-lessons-kept = Its finished work is on the branch { $branch }.

# Settings > Checks: the heading of the lessons of the chosen project, and the line under it. Also a row that Settings search finds.
settings-checks-lessons-title = Lessons
settings-checks-lessons-intro = Good practices that fit this project. A setup offers the ones it lacks. Turn one off and no setup offers it here until the lesson changes.
# Shown while the lessons are read for the first time.
settings-checks-lessons-loading = Reading the lessons…
# Shown when the lessons couldn't be read. $why is the reason.
settings-checks-lessons-read-failed = The lessons couldn't be read: { $why }
# The line that opens the lessons the project's files already have. $count is how many.
settings-checks-lessons-on-count = { $count ->
    [one] { $count } lesson is on
   *[other] { $count } lessons are on
}
# Under a lesson that is off: the day it was turned off. $day is a date like Dec 28.
settings-checks-lessons-since = Off since { $day }
# The small sheet that asks why a lesson is turned off: its title, where $title is the lesson's title, the line under it, and the words in the empty field.
settings-checks-lessons-sheet-title = Turn Off { $title }
settings-checks-lessons-sheet-hint = No setup offers it in this project until the lesson changes or you turn it on again. Your reason is shown with it.
settings-checks-lessons-reason = Why you turn it off
# Under that line when a builder has finished the lesson's upgrade job and no pull request is open yet.
settings-checks-lessons-sheet-ready = The finished work stays on its branch and isn't offered.
# The same line when another finished upgrade job was built on top of this one, so its branch has this work too.
settings-checks-lessons-sheet-carried = The finished work stays on its branch. Another ready upgrade is built on it, so that one's pull request still carries it.
# On that sheet or on a lesson's row when the lesson changed after the page was read, so the press saved nothing and the page was read again. $state is what it is now, like Off or Offered, Ready for Delivery.
settings-checks-lessons-changed-now = This lesson changed in the meantime, so nothing was saved. Now it is: { $state }
# On that sheet when another change of a lesson is still being saved.
settings-checks-lessons-busy = Another change is being saved. Try again in a moment.
# On a lesson's row or sheet when a change failed and no reason was given.
settings-checks-lessons-failed = That didn't work, and Notchling got no reason.
# On a lesson's row after Set Up when the project lacks nothing a setup can add.
settings-checks-lessons-nothing = There is nothing to set up now.

# Above the lessons when the project's committed files couldn't be read. $why is the error.
settings-checks-lessons-unread = Notchling can't tell which lessons are on. { $why }

# Heading of the upgrade jobs on the Checks page: ready-made jobs that fill a gap in the scorecard.
settings-checks-upgrades-title = Upgrades

# Under that heading: what the list is.
settings-checks-upgrades-intro = Jobs that fill a gap in the scorecard. A builder makes the change on its own branch; it is done only when the scan shows the item present.

# Shown when no upgrade job fits the project.
settings-checks-upgrades-none = No upgrade fits this project.

# Button on an upgrade job: start a builder for it.
settings-checks-upgrades-start = Start Upgrade

# An upgrade job's line. $item is the scorecard item it fills, $size is S, M or L.
settings-checks-upgrades-line = Fills { $item } · Size { $size }

# The state of an upgrade job that has run, shown after its id.
settings-checks-upgrades-asked = Card raised
settings-checks-upgrades-running = Builder working
settings-checks-upgrades-failed = Builder failed
settings-checks-upgrades-unfilled = Item still missing
settings-checks-upgrades-filled = Ready for Delivery
settings-checks-upgrades-landed = Landed
settings-checks-upgrades-declined = Not now
# The same, for a job the user allowed on the setup card that has not started yet.
settings-checks-upgrades-waiting = Waiting

# Why an upgrade job can't start or didn't finish; shown on its row and returned to agents. $item is a check item's name, $job an upgrade job id, $op an op name, kept as written.
settings-checks-upgrades-busy = A builder is already on this upgrade.
settings-checks-upgrades-taken = Another builder took this upgrade.
settings-checks-upgrades-done = This upgrade is already done or waiting to land.
settings-checks-upgrades-open = A card for this upgrade is already open.
settings-checks-upgrades-not-declinable = An upgrade cannot be put off while running, after landing or while waiting for its first pull request.
# Why Not Now is refused: the job never ran or waited in that folder; it may have in another folder of the project. $job is an id like rust.rustfmt, $folder the folder's path, kept as written.
settings-checks-upgrades-none-here = { $job } has no upgrade to put off in { $folder }.
settings-checks-upgrades-unflipped = { $item } is still not present.
settings-checks-upgrades-no-commit = The builder changed nothing.
settings-checks-upgrades-dirty = The builder left changes it did not commit.
# Shown for an upgrade whose change Notchling could not save on its branch. $why is the reason git gave.
settings-checks-upgrades-uncommitted = Notchling couldn't commit the builder's change yet and tries again every 10 minutes: { $why }
# Why Notchling did not commit what a builder left in its folder. $files lists the files, like: .env, config/key.pem.
settings-checks-commit-secret = The change seems to hold a secret, so Notchling did not commit it: { $files }
settings-checks-commit-moved = The folder is no longer on the job's own branch, so Notchling did not commit the change.
settings-checks-commit-too-big = The change is too big for Notchling to check, so it was not committed.
# The same, when the builder made a second git repository inside its folder. $path is that repository's folder, like: vendor/tool/.
settings-checks-commit-nested = The folder holds another git repository, so Notchling did not commit the change: { $path }
settings-checks-upgrades-stopped = The builder stopped unexpectedly.
settings-checks-upgrades-put-off = You chose Not Now for this job.
settings-checks-upgrades-not-on-card = This job is not on the setup card you allowed.
settings-checks-upgrades-yes-old = Your yes is over 7 days old; run setup again.
settings-checks-upgrades-on-base = { $item } is already present on the main branch.
# Why a job of a setup did not run: the jobs of one setup build on each other, and one before it did this job's work too. $item is the scorecard item, like Dependency policy.
settings-checks-upgrades-in-setup = An earlier job of this setup already added this: { $item }.
# Shown beside a job of a setup that could not build on the job before it: that job's branch was deleted or merged, or it began at a commit the main branch no longer has. $branch is that earlier job's branch.
settings-checks-upgrades-gone = The earlier branch { $branch } is gone, merged or no longer fits the main branch, so this job started from the main branch.
# Why a job of a setup was not started: the jobs of one setup build on each other, so only one runs at a time.
settings-checks-upgrades-behind = Another job of this setup still runs, or its commit isn't read yet. Start this one when that has ended.
# The same when the job couldn't be put in line behind the running one either. $why is the error.
settings-checks-upgrades-cannot-wait = Another job of this setup still runs, and this one can't wait for it: { $why }
# Why a job of a setup is not ready: it was built on earlier jobs, and what they did is not in its commit. $jobs names those jobs, separated by commas.
settings-checks-upgrades-lost = The work of { $jobs } is missing from this job's commit, so this job isn't ready.
# Why a job is not ready: its branch no longer holds the commit it began with. $commit is the start of that commit's id, like 1a2b3c4.
settings-checks-upgrades-off-base = The commit this job started from, { $commit }, is missing from its branch, so this job isn't ready.
# The same, when that commit holds the work of earlier jobs of the setup. $jobs names those jobs, separated by commas.
settings-checks-upgrades-off-base-held = The commit this job started from, { $commit }, with the work of { $jobs }, is missing from its branch, so this job isn't ready.
# Shown beside a ready job, on its pull request card and in the pull request, when its branch was built on a job that was ready then and isn't now. $branch is the ready job's branch, like agent/checks-rust-rustfmt. $jobs names those jobs, separated by commas.
settings-checks-upgrades-also-holds = { $branch } also holds work that is no longer ready: { $jobs }.
# Why Open Pull Request was refused: one pull request holds all jobs of a setup.
settings-checks-upgrades-setup-busy = Jobs of this setup still run or wait. Open the pull request when all of them have ended.
settings-checks-upgrades-no-fit = { $job } does not fit this project.
settings-checks-upgrades-no-data = Checks has no data folder.
settings-checks-upgrades-no-builder = No builder on this daemon.
settings-checks-upgrades-no-delegate = No delegate on this daemon.
# Why an upgrade job waits: every model it could run on is at its limit. $why lists each model with its reason, like: gpt-6-sol: limit reached, resets in 2h 5m; opus: no account has room.
settings-checks-upgrades-no-room = No account can run this job now: { $why }
# Why an upgrade job waits, when an earlier try already changed files. $why is the reason it waits. $places lists each branch with its folder, like: notchling-checks/rust.rustfmt in /Users/ada/checks/worktrees/rustfmt.
settings-checks-upgrades-kept = { $why } (what it did so far is kept: { $places })
# Why an upgrade job ended: each of its tries was cut off by an account's limit. $tries is how many tries it had.
settings-checks-upgrades-limit-tries = The builder reached an account's limit { $tries } times, so this job ended.
# The same, when the tries changed files. $branches lists the git branches that hold them.
settings-checks-upgrades-limit-tries-kept = The builder reached an account's limit { $tries } times, so this job ended. Its work is kept on: { $branches }
# One entry of $places above: a git branch and the folder it is checked out in.
settings-checks-upgrades-kept-place = { $branch } in { $folder }
# Shown beside an upgrade job that was also started in other git worktrees of the same project: that work isn't deleted. $places lists each branch with its folder, like $places above.
settings-checks-upgrades-also-in = Other work on this upgrade is kept: { $places }
settings-checks-upgrades-answer = The answer is start, not_now or open.
settings-checks-upgrades-needs-job = { $op } needs a job id.
settings-checks-upgrades-unknown = No upgrade job { $job }.
settings-checks-upgrades-expired = The card expired.
settings-checks-upgrades-not-filled = Only an upgrade whose builder filled its item can become a pull request.
settings-checks-upgrades-pull-open = This upgrade already has a pull request.
settings-checks-upgrades-no-remote = The project has no GitHub remote, so there is nowhere to open a pull request.
settings-checks-upgrades-no-pulls = Opening pull requests is not set up on this daemon.
settings-checks-upgrades-no-changes = The upgrade's branch changes nothing against the main branch.
# Shown for an upgrade whose builder ended while git could not read its commit. $why is git's reason, like: git took longer than 120 s.
settings-checks-upgrades-unread = The builder's commit couldn't be read yet and is checked again every 10 minutes: { $why }
# The same upgrade once that went on for a day: it is not checked again.
settings-checks-upgrades-never-read = The builder's commit couldn't be read for 24 hours, so this job ended without a check.
# The reply to notchling checks upgrade pr: a card asks the user. $card is the Inbox card's id.
settings-checks-upgrades-pull-asked = Asked on an Inbox card to open the pull request: { $card }
# A filled upgrade's line once its pull request is open. $number is the pull request number.
settings-checks-upgrades-pull = Pull request #{ $number }
# The same line once the user chose Not Now for the job, and the command's reply to that: Not Now closes nothing on GitHub, and Notchling doesn't read whether the user closed it. $number is the pull request number.
settings-checks-upgrades-pull-stays = Pull request #{ $number } stays open unless you close it
# In notchling checks upgrades, after the number of a pull request that holds more than one job. $jobs is how many. Not Now is the answer that puts a job off.
settings-checks-upgrades-pull-put-off = { $jobs ->
    [one] Not Now puts off its { $jobs } job
   *[other] Not Now puts off all { $jobs } of its jobs
}
# The reply to Not Now on a job whose pull request holds more jobs: one answer puts them all off. $number is the pull request number, $names lists the jobs, separated by commas.
settings-checks-upgrades-all-put-off = { $jobs ->
    [one] Pull request #{ $number } holds { $jobs } job, which is now put off: { $names }
   *[other] Pull request #{ $number } holds { $jobs } jobs. All of them are now put off: { $names }
}
# Button on a filled upgrade job: open its pull request on GitHub through the project's bot.
settings-checks-upgrades-open-pull = Open Pull Request

# notchling checks upgrade, after a reply: $card is the Inbox card's id.
settings-checks-upgrades-card = Card: { $card }

# A line of notchling checks upgrades, one per setup, once all its jobs have ended. $id is the setup card's id. $project is the project's folder path, kept as written. $ready of its $jobs jobs filled their item.
settings-checks-upgrades-setup-ended = { $jobs ->
    [one] Setup { $id } ({ $project }): finished, { $ready } of { $jobs } job ready
   *[other] Setup { $id } ({ $project }): finished, { $ready } of { $jobs } jobs ready
}
# The same line while a job of that setup still waits or runs.
settings-checks-upgrades-setup-working = { $jobs ->
    [one] Setup { $id } ({ $project }): not finished, { $ready } of { $jobs } job ready
   *[other] Setup { $id } ({ $project }): not finished, { $ready } of { $jobs } jobs ready
}

# Under Check Sets when the project has no check file. .notchling/checks.json is a file name, kept as written.
settings-checks-sets-none = This project has no .notchling/checks.json yet.
# Button under Check Sets when a project has no check file yet but Notchling can draft one.
settings-checks-set-up = Set Up
# Shown under Check Sets after clicking Set Up opens the setup card in the Inbox.
settings-checks-setup-opened = Opened a setup card in the Inbox.
# Shown under Check Sets when opening the setup card failed; $why is the reason.
settings-checks-setup-failed = Couldn't open the setup card: { $why }
# Why setup was refused: only the branch of a git worktree has .notchling/checks.json, and setup would have written a second, different one. Shown by the command, in Settings and to agents. $folder is the worktree's folder, $project the repository's main folder, $set the check set's name, like fast. The last two sentences name the steps that are left: approving the other check sets, and turning on Gate on Stop, which only the user can do. Don't translate the file name and the commands.
settings-checks-setup-worktree-file = Only the worktree { $folder } has .notchling/checks.json; { $project } doesn't, so nothing was written. In that worktree, run: notchling checks request-approval --set { $set }. Do the same for each other set. Gate on Stop stays off until the user runs there: notchling checks gate on

# Undo Setup takes back what setting up checks did in a project. Why it was refused: a setup or an undo of the same project is running.
settings-checks-undo-busy = A setup or an undo is running for this project. Try again when it ends.
# Heading of the card under Gate on Stop that takes back what setting up checks did in the project.
settings-checks-undo-title = Setup
# Under that heading: what Undo Setup does.
settings-checks-undo-intro = Take back what setting up checks changed in this project.
# Button on that card. The first press shows what goes back; the same words on the second button do it.
settings-checks-undo-button = Undo Setup
# Button beside the second Undo Setup button: closes the list and changes nothing.
settings-checks-undo-cancel = Cancel
# Shown on that card while the undo runs.
settings-checks-undo-running = Undoing the setup…
# Button on that card after a part couldn't be undone. It shows the new list first.
settings-checks-undo-again = Try Again
# Shown above the new list when something changed between the two presses.
settings-checks-undo-new-plan = Something changed, so nothing was undone. This is the new list.
# A line on that card after the undo: a part that failed. $what names the part and, in brackets, the reason.
settings-checks-undo-couldnt = Couldn't undo: { $what }
# Why Undo Setup was refused: the setup was done by an older Notchling, which kept no record of what it changed.
settings-checks-undo-too-old = This setup is too old to undo
# Why Undo Setup was refused: no setup is left to undo.
settings-checks-undo-nothing = No setup is left to undo in this project.
# Why Undo Setup was refused: the plan the user was shown no longer fits.
settings-checks-undo-changed = Something changed since this was shown, so nothing was undone. Ask again.
# Why Undo Setup stopped short. $parts lists each part that failed with its reason.
settings-checks-undo-failed = Some of it couldn't be undone: { $parts }. Undo again to finish the rest.
# A part that failed, in the list of settings-checks-undo-failed. $what is the line of the plan, $why the reason.
settings-checks-undo-failed-part = { $what } ({ $why })
# Why a job wasn't stopped by Undo Setup yet.
settings-checks-undo-still-running = it is still stopping
# Why a part failed: it changed in the moment the undo reached it.
settings-checks-undo-moved = it changed just now
# Why the check file wasn't deleted: someone edited it in the moment the undo reached it, and the edit couldn't go back under its own name. $file is the file that holds the edit.
settings-checks-undo-kept-aside = it changed just now; what was in it is kept as { $file }
# Why the Stop hook wasn't removed: this daemon can't change Claude Code's settings.
settings-checks-undo-no-installer = the Stop hook can't be removed from here
# Why an undo wasn't asked: a line of its plan is too long for the card or holds hidden characters.
settings-checks-undo-unshown = The card can't show every line of this undo in full, so it wasn't asked.
# First line of notchling checks setup undo --dry-run. $project is the project's folder.
settings-checks-undo-plan = Undo the setup of { $project }:
# First line once the setup was undone. $project is the project's folder.
settings-checks-undo-done = Undid the setup of { $project }:
# A line of the plan, also on the card: what the undo does. $what is one of the settings-checks-undo-back lines.
settings-checks-undo-goes-back = Goes back: { $what }
# A line after the undo: what it did. $what is one of the settings-checks-undo-back lines.
settings-checks-undo-went-back = Went back: { $what }
# A line of the plan, also on the card: what the undo leaves alone. $what names the part, $why the reason.
settings-checks-undo-stays = Stays: { $what }, because { $why }
# What the undo does to a job that waits. $job is the job's id, like rust.rustfmt.
settings-checks-undo-back-waiting = take the job { $job } out of the queue
# What the undo does to a job that runs. $job is the job's id.
settings-checks-undo-back-running = stop the running job { $job }, and delete its branch when it has no work
# What the undo does to a job's branch without work. $branch is the git branch, $folder its checkout's folder.
settings-checks-undo-back-branch = delete the empty branch { $branch } and its checkout { $folder }
# What the undo does to one value of Gate on Stop. $value names it, $from is the value now, $to the value before the setup.
settings-checks-undo-back-gate = { $value } from { $from } to { $to }
# What the undo does to the hook the setup installed.
settings-checks-undo-back-hook = remove Claude Code's Stop hook
# What the undo does to an approval. $set is the check set's name, like fast.
settings-checks-undo-back-approval = take back the approval of the { $set } set
# What the undo does to the check file. $path is the file, kept as written.
settings-checks-undo-back-file = delete { $path }
# What the undo does to a check file that an undo cut short left under another name. $path is that other name.
settings-checks-undo-back-aside = put the check file back from { $path }, where an earlier undo left it
# A part the undo leaves alone: a check file that an undo cut short left under another name. $path is that other name.
settings-checks-undo-what-aside = { $path }, which an earlier undo left behind
# A part the undo leaves alone: a job's branch. $branch is the git branch, $folder its checkout's folder.
settings-checks-undo-what-branch = the branch { $branch } in { $folder }
# A part the undo leaves alone: the hook.
settings-checks-undo-what-hook = Claude Code's Stop hook
# A part the undo leaves alone: an approval. $set is the check set's name.
settings-checks-undo-what-approval = the approval of the { $set } set
# A value of Gate on Stop: whether it is on.
settings-checks-undo-gate-on = Gate on Stop
# A value of Gate on Stop: how many times an agent is sent back.
settings-checks-undo-gate-retries = Gate on Stop's retries
# A value of Gate on Stop: what happens when the checks run out of time.
settings-checks-undo-gate-timeout = Gate on Stop's answer when the checks run out of time
# A value of Gate on Stop: whether the checks start early.
settings-checks-undo-gate-warm = Gate on Stop's warm start
# A value of Gate on Stop: whether a tool gets failing checks as a reply. $tool is a tool's name, like Codex.
settings-checks-undo-gate-feedback = check-failure replies for { $tool }
# Why a part stays: the user changed it after the setup.
settings-checks-undo-why-changed = it changed since the setup
# Why the check file stays: it is part of the repository.
settings-checks-undo-why-tracked = git tracks it
# Why a branch stays. $pull is the pull request's number.
settings-checks-undo-why-pull = it has pull request #{ $pull }
# Why a branch stays: a job's work is on it.
settings-checks-undo-why-work = it has work on it
# Why the hook stays: another project's gate runs through it.
settings-checks-undo-why-needed = another project's gate needs it
# Why the check file stays: git gave no answer about it.
settings-checks-undo-why-unread = git couldn't say whether it tracks it
# Why a check file left under another name isn't put back: there is one under the right name.
settings-checks-undo-why-there = the project has a check file

# Under Check Sets when the sets couldn't be read; $why is the reason.
settings-checks-sets-failed = Couldn't read the check sets: { $why }

# A check set's state: this Mac approved its exact files.
settings-checks-set-approved = Approved

# A check set's state: approved once, then its files changed, so it must be approved again.
settings-checks-set-changed = Changed Since Approval

# A check set's state: never approved on this Mac.
settings-checks-set-not-approved = Never Approved

# A check set's state: the file has a mistake in this set, so it can't be approved or run.
settings-checks-set-invalid = Can't Be Read

# Button that approves a check set's exact files on this Mac.
settings-checks-set-approve = Approve

# Button that runs a check set now.
settings-checks-set-run = Run

# Shown on a check set while it is being approved.
settings-checks-set-approving = Approving…

# Shown on a check set while it runs.
settings-checks-set-running = Running…

# A check set's last run when it hasn't run on this Mac yet.
settings-checks-set-never-run = Never run here
# A check set's last run when it ran on an earlier version of the set, so its result is not this version's.
settings-checks-set-last-run-earlier = Last run was on an earlier version

# A check set's last run: $result is Passed, Failed and so on; $at is a date and time; $took is how long it took.
settings-checks-set-last-run = Last run: { $result } · { $at } · { $took }

# Approving a check set failed; $why is the reason.
settings-checks-set-approve-failed = Couldn't approve: { $why }

# Running a check set failed; $why is the reason.
settings-checks-set-run-failed = Couldn't run: { $why }

# Result of a check set's run.
settings-checks-result-pass = Passed

# Result of a check set's run.
settings-checks-result-fail = Failed

# Result of a check set's run: a step or the set took longer than allowed.
settings-checks-result-timeout = Timed out

# Result of a check set's run: a step couldn't start or was stopped.
settings-checks-result-error = Error

# Result of a check set's run: it didn't run.
settings-checks-result-skipped = Skipped

# How long a run took, under a minute; $seconds is like 4.2.
settings-checks-took-seconds = { $seconds } s

# How long a run took, a minute or more; $minutes and $seconds are whole numbers.
settings-checks-took-minutes = { $minutes } min { $seconds } s

# When the scorecard was read; $at is a date and time.
settings-checks-scanned-at = Read { $at }

# Title of one of the seven check layers.
settings-checks-layer-l1 = Codebase Shape

# Title of one of the seven check layers.
settings-checks-layer-l2 = Static Analysis

# Title of one of the seven check layers.
settings-checks-layer-l3 = Tests

# Title of one of the seven check layers.
settings-checks-layer-l4 = Formal Methods

# Title of one of the seven check layers.
settings-checks-layer-l5 = Runtime

# Title of one of the seven check layers.
settings-checks-layer-l6 = Feedback Loop

# Title of one of the seven check layers.
settings-checks-layer-l7 = Agent Judgment

# Name of a check item: a single file that builds the whole project, like Cargo.toml or a Makefile.
settings-checks-item-build-entry = One Build Entry

# Name of a check item: a file agents read first, like AGENTS.md or CLAUDE.md.
settings-checks-item-agent-index = Agent Index

# Name of a check item: a limit on how long a test run may take, so a hung test ends.
settings-checks-item-test-time-limit = Test Time Limit

# Name of a check item: a document that says where each feature's code and tests are.
settings-checks-item-feature-map = Feature Map

# Name of a check item: a lint setting that caps how long a file may be.
settings-checks-item-file-size-limit = File Size Limit

# Name of a check item: an automatic code formatter.
settings-checks-item-format = Format

# Name of a check item: a linter that flags risky code.
settings-checks-item-lint = Lint

# Name of a check item: type checking.
settings-checks-item-types = Types

# Name of a check item: rules about which module may use which.
settings-checks-item-import-boundaries = Import Boundaries

# Name of a check item: a tool that finds unused code or dependencies.
settings-checks-item-dead-code = Dead Code

# Name of a check item: a tool that checks or updates dependencies.
settings-checks-item-dependency-policy = Dependency Policy

# Name of a check item: small tests beside the code.
settings-checks-item-unit = Unit Tests

# Name of a check item: tests that run several parts together.
settings-checks-item-integration = Integration Tests

# Name of a check item: tests that compare output with a saved copy (snapshots).
settings-checks-item-golden = Golden Tests

# Name of a check item: tests that try many generated inputs.
settings-checks-item-property = Property Tests

# Name of a check item: random inputs to find crashes.
settings-checks-item-fuzz = Fuzzing

# Name of a check item: changing code on purpose to see whether the tests notice.
settings-checks-item-mutation = Mutation Tests

# Name of a check item: pinned API or message shapes, like Pact files or JSON Schema.
settings-checks-item-contract = Contract Tests
# Name of a check item: a valid .notchling/features.json lists the project's features and the user journeys an agent walks through in the running app.
settings-checks-item-walkthroughs = Walkthroughs

# Name of a check item: Go tests run with the race detector in CI.
settings-checks-item-race = Race Detector

# Name of a check item: C and C++ tests also run with AddressSanitizer or a similar compiler sanitizer.
settings-checks-item-sanitizers = Sanitizers

# Name of a check item: Swift's full data-race checks at compile time.
settings-checks-item-strict-concurrency = Strict Concurrency

# Name of a check item: proofs or models, like TLA+, Lean or Kani.
settings-checks-item-formal = Formal Methods

# Name of a check item: checks inside the running code.
settings-checks-item-assertions = Assertions

# Name of a check item: traces or error reports from the running app.
settings-checks-item-tracing = Tracing

# Name of a check item: recorded traffic or sessions played back in tests.
settings-checks-item-record-replay = Record and Replay

# Name of a check item: a library that turns features on and off.
settings-checks-item-feature-flags = Feature Flags

# Name of a check item: checks that run on every pull request.
settings-checks-item-ci-gate = CI Gate

# Name of a check item: pinned dependency versions in the repository.
settings-checks-item-lockfile = Lockfile

# Name of a check item: builds that use only the pinned dependencies.
settings-checks-item-hermetic = Locked Builds

# Name of a check item: a file that pins the compiler or runtime version.
settings-checks-item-toolchain-pin = Pinned Toolchain

# Name of a check item: an approved fast check set; comes with check sets.
settings-checks-item-fast-loop = Fast Loop

# Name of a check item: written rules for agents.
settings-checks-item-rules = Rules

# Name of a check item: skills or commands agents can use.
settings-checks-item-skills = Skills

# Name of a check item: code owners or a review bot.
settings-checks-item-review = Review

# Name of a check item: rules measured with evals.
settings-checks-item-rules-evaluated = Evaluated Rules

# A line under a project in `notchling checks corrections`: who sorts the messages. $reader is the tool and model the read role picks now, like Codex (gpt-6.3-astra).
settings-checks-corrections-reader = Sorted by { $reader }

# A line under a project in `notchling checks corrections` when the read role has no pick yet.
settings-checks-corrections-no-reader = No model is picked for the read role yet

# A line under a project in `notchling checks corrections`: whose chats are not read. $tools lists the tools, like Antigravity, Notchling Agent.
settings-checks-corrections-not-read = Not read: chats in { $tools }

# A line under a project in `notchling checks corrections` when the read role now picks another tool or model than the one the user said yes to. $approved is that tool and model, like agy gemini-flash.
settings-checks-corrections-reader-changed = Paused: you said yes to { $approved }, and the read role picks another now. Turn it on again to say yes to the new one.

# Title of the card on the Autonomy page that holds the merge switch.
settings-autonomy-merge-title = Merge Switch

# The merge switch is on: the train may merge on evidence. It is off at every start.
settings-autonomy-merge-on = The merge switch is on.

# The merge switch is off. It is off at every start and only you turn it on.
settings-autonomy-merge-off = The merge switch is off. Only you turn it on, on a card.

# Button on the Autonomy page: puts a card in the Inbox asking the user to turn the merge switch on.
settings-autonomy-merge-ask = Ask

# Button on the Autonomy page: turns the merge switch off at once.
settings-autonomy-merge-turn-off = Turn Off

# Reason sent with the card that asks to turn the merge switch on, from the Autonomy page.
settings-autonomy-merge-reason = Asked from Settings > Autonomy.

# Shown after Ask: the card is waiting in the Inbox.
settings-autonomy-merge-asked = The card is in the Inbox. Nothing changes until you allow it.

# Heading above the conditions still missing before the merge switch can be turned on.
settings-autonomy-merge-missing = Still missing

# Shown when no condition is missing and the merge switch can be asked for.
settings-autonomy-merge-ready = No condition is missing: you can ask to turn it on.

# Heading above the shadow numbers: what the evidence check would have done, compared with what the maintainer did.
settings-autonomy-shadow-title = Shadow Record

# Shadow numbers. $days is how many days it has been recorded, $seen how many pull requests, $merge how many it would have merged, $not how many it would not.
settings-autonomy-shadow-numbers = { $days } days recorded: { $seen } pull requests seen, { $merge } would have merged, { $not } would not.

# Shadow numbers, the maintainer's side. $merged and $closed are what the maintainer did, $open what is still open, $agree and $disagree how the check and the maintainer compare.
settings-autonomy-shadow-maintainer = The maintainer merged { $merged }, closed { $closed } and has { $open } open: { $agree } agree, { $disagree } disagree.

# Shown when the shadow record is long enough to compare. $min is the least number of days.
settings-autonomy-shadow-long = Long enough to compare ({ $min } days at least).

# Shown when the shadow record is too short to compare. $min is the least number of days.
settings-autonomy-shadow-short = Not long enough to compare yet ({ $min } days at least).

# Heading above the list of pull requests where the evidence check and the maintainer disagreed.
settings-autonomy-shadow-disagreements = Disagreements

# Shown when the check and the maintainer never disagreed.
settings-autonomy-shadow-none = No disagreement so far.

# One disagreement. $project is the repository, $pull the pull request number, $would what the check would have done, $end what the maintainer did.
settings-autonomy-shadow-row = { $project } #{ $pull }: { $would }; the maintainer { $end }

# What the evidence check would have done with a pull request.
settings-autonomy-shadow-would-merge = would merge

# What the evidence check would have done with a pull request. $because lists the missing evidence.
settings-autonomy-shadow-would-not = would not, because: { $because }

# Title of the delivery-gate check while a pull request waits for evidence or a person. { $tier } is T0, T1 or T2.
settings-gate-waiting-title = { $tier }: waiting for evidence

# Summary of the delivery-gate check while a pull request waits. { $tier } is T0, T1 or T2, { $main } the short commit of main it was judged at, { $why } the missing conditions in one line.
settings-gate-waiting-summary = { $tier } at { $main }: not merging on evidence yet. Missing: { $why } Posted by the Notchling daemon; it never approves or merges.

# One missing condition for the delivery-gate check: the project's Autonomy level is Ask, so a person decides.
settings-gate-level-ask = Autonomy for this project is Ask.

# One missing condition for the delivery-gate check: the pull request's file list was too long to read in full.
settings-gate-file-list-cut = The file list was cut, so it is judged at the highest tier.

# Says the cost rule file is current. Ends the sentence "The rule file ... is ...".
settings-rule-file-up-to-date = up to date

# Says the cost rule file is older than Set Up would write. Ends the sentence "The rule file ... is ...".
settings-rule-file-out-of-date = out of date: run `notchling cost profile setup` to update it

# Says the cost rule file was changed outside Notchling and a choice is waiting. Ends the sentence "The rule file ... is ...".
settings-rule-file-edited = edited outside Notchling: Settings > Models & Costs offers Update or Keep

# Says the cost rule file was changed outside Notchling and the user kept it. Ends the sentence "The rule file ... is ...".
settings-rule-file-kept = edited outside Notchling and kept as you left it: run `notchling cost profile restore rule` or press Update in Settings > Models & Costs

# Says the cost rule file does not exist yet. Ends the sentence "The rule file ... is ...".
settings-rule-file-not-installed = not set up yet

# One line about the cost rule file. $path is the file's path, $state says what is true of it.
settings-rule-file-line = The rule file { $path } is { $state }.

# One line about the cost rule file when its path is not known. $state says what is true of it.
settings-rule-file-line-no-path = The rule file is { $state }.

# Title of the card on the Autonomy page that holds the six GitHub switches, one per thing Notchling's App and bots may do on GitHub.
settings-github-switches-title = GitHub Switches

# Line under the title of the GitHub Switches card.
settings-github-switches-intro = What Notchling's own App and bots may do on GitHub for this project. Anyone, agents included, can turn a switch off; only you turn one on, on a card.

# A GitHub switch is on. $title is the switch's name.
settings-github-switch-on = { $title }: on

# A GitHub switch is off. $title is the switch's name.
settings-github-switch-off = { $title }: off

# Button next to a GitHub switch that is off: puts a card in the Inbox asking the user to turn it on.
settings-github-switch-ask = Ask

# Button next to a GitHub switch that is on: turns it off at once.
settings-github-switch-turn-off = Turn Off

# Reason sent with the card that asks to turn a GitHub switch on, from the Autonomy page.
settings-github-switch-reason = Asked from Settings > Autonomy.

# Shown after Ask on a GitHub switch: the card is waiting in the Inbox.
settings-github-switch-asked = The card is in the Inbox. Nothing changes until you allow it.

# Under Open Issues on the Autonomy page. Words people search for: issue, label, close.
settings-about-github-issues = The App may open, label and close issues for this project.

# Under Comment on the Autonomy page. Words people search for: comment, review, reply.
settings-about-github-comment = The App may comment on issues and pull requests, and review them.

# Under Push Branches on the Autonomy page. Words people search for: push, branch, commit.
settings-about-github-push = The App may push agent branches.

# Under Open Pull Requests on the Autonomy page. Words people search for: pull request, draft, ready.
settings-about-github-pr = The App may open and update pull requests, and mark them ready.

# Under Merge on the Autonomy page. Words people search for: merge, land, train.
settings-about-github-merge = The App may merge pull requests that have full evidence. This is the same switch as the Merge Switch card.

# Under Release on the Autonomy page. Words people search for: release, beta, stable, publish.
settings-about-github-release = The App may cut and promote releases.

# Under the list in the notice that asks which switches to turn on, when the background service didn't take the picks. The picks stay. "Not Now" is the button beside it.
settings-switches-ask-no-daemon = The daemon isn't answering. Try again, or choose Not Now to leave these off.
# In Settings, Permissions, under the switches, when a switch choice couldn't be written to the Keychain.
settings-switches-unsaved = { -brand-notchling } can't keep your switches in the Keychain, so it won't turn them back on after a restart.
# The same place, when a switch was turned off but the Keychain item that says it was on couldn't be changed or deleted. "Notchling Switch Choices" is the item's name in Keychain Access; don't translate it.
settings-switches-off-may-return = { -brand-notchling } couldn't change the Keychain, so a switch you turned off may come back on after a restart. Delete "Notchling Switch Choices" in Keychain Access to stop that.
