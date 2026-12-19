# Changelog

Notable changes to Notchling. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [2.10.0] - 2026-12-19

### Added

- Notchling watches free disk space. Below Free Space for Editing Jobs (Settings > Delegation) it refuses to start a new writing delegate and says why, and below Warn When Free Space Is Under it shows a card in the Inbox. Agents read them with `notchling disk status --json`.
- Two mistakes builders kept making are now checks in `guard lint`: writing a config file another tool owns without the private writer, which replaces a symlink and loses its private mode, and tests that cannot fail. Existing cases sit in the lint baseline, which only shrinks.
- The Search panel is now a compact command palette: it sizes to its results with no black area below them, stays on screen, has a normal-sized field with a clear button, All, Sessions and Pages chips, group headers with counts, one-line rows that mark the words you typed and show the folder and time at the right, a plain empty state with a tip, and key hints in the footer.
- Notchling downloads a new release in the background, checks it against the release's SHA256SUMS and manifest.json, and offers an Update button that swaps the app, relaunches it and puts the old one back if the new one doesn't start. A new setting, Download Updates Automatically, is on by default; agents use `notchling update status|check|download|install`, and an install asks on an Inbox card first. Only a release build in /Applications updates, only with a one-use approval, and only to a download signed by the same team.

### Fixed

- The app's memory no longer grows all day, and it uses less CPU while nothing changes. GPUI kept every picture Chat ever drew (Markdown images, sent pictures, reply box attachments), decoded and in the GPU atlas, for the life of the app; they now share a 192 MB, 256-picture budget and the least recently drawn are released. The parsed transcript caches were capped only by count (60 sessions and 30 subagents at up to 16 MB of tail each); they now also hold at most 32 and 16 full tails. Chat's copies of cleared sessions with their earlier model keep 16 instead of 200, and a bot's chat histories keep 16 instead of every file. The reply box's caret no longer blinks, and so no longer redraws the Chat window twice a second, while Chat isn't the active window. `notchling status --json` now has an `app` part with the app's footprint, resident and peak memory, its CPU and Chat's draws per second over the last minute, so an agent can measure it without Instruments.
- Project rules 2 and 3 now do what they say. Turning on An Independent Grader or A Second Person in a project without that bot adds the bot, and the card says so; a refusal shows under the rule's button. A rule whose bot's grant expired reads "on but not running" with a Renew button, and `notchling bot renew` asks on a card. The Reviewer tries the next usable tool of the review role when the first one fails to start or is out of quota, and the run records why. It only ever uses a tool that can run with its tools off (Antigravity or the Notchling agent), never Codex or Claude, and a quota wall on one tool waits for the reset instead of failing the review. Rule 3 gives the Verifier a trigger on each open pull request head, and `notchling delivery status` says when a required check comes from a bot that has no trigger.
- A writing delegate in a Rust project now builds in its own target folder, so builders working at once no longer overwrite each other's builds and fail with errors in code they didn't touch.
- Checks no longer ask again for every worktree of the same project: a worktree whose checks are exactly the ones you approved in another worktree of that repository uses that approval with no card, while changed checks still ask. A gate you turned off stays off, and offers and cards for removed worktrees go away.
- A review or job handed to another tool keeps its answer: when the tool's final message is empty or cut off, delegate reads the answer from the tool's own transcript, so a finished review no longer comes back blank.
- Approving and merging a bot's pull request from its Inbox card, the bot publisher's links and the Cluster's check of outward `gh` commands now go through the GitHub forge adapter, so GitHub is reached from one place.
- When every account of a tool is out of quota, its limits read 100% and `notchling delegate` refuses before launching instead of starting a job that fails at once. Antigravity's limits no longer show room that isn't there.
- A session whose delegated jobs or background shells are still running now stays under Working in the Sidebar instead of showing Done. A job that has been quiet for 30 minutes, or has ended, no longer holds it there.
- The Verifier now runs on every open pull request. Each hour it checks each new pull request head once and posts the required repro check with the project's GitHub App: it passes when every bug the pull request closes was reproduced, fails when one was not, and passes with "No linked issue" or "No linked bug issue" otherwise, so such pull requests can still merge. It verifies the issues a pull request closes and posts its usual note on each, reuses a verdict when the issue has not changed and keeps to its daily verdict limit. When the check can't be posted, the run says why and the Verifier waits longer each time before trying again, and `notchling delivery status` says so. Installing the Verifier gives it a live grant and its hourly trigger, rule 3 turns that trigger on and off, and `notchling delivery status` stops warning about the repro check once the trigger is on.

## [2.9.0] - 2026-12-18

### Added

- A headless Notchling Agent run (`notchling agent -p`) no longer stops at a call that needs you: it asks on a Notchling Ask card with the tool, a short form of the call (warnings such as "without sandbox" always kept), the folder and the reason, and waits for Allow or Deny. Secrets are hidden on the card, also ones only recognisable by their shape (bearer tokens, `sk-…`, `ghp_…`, `KEY=…`, passwords in URLs). A reason from the reviewer model is shown as "Reviewer says:". Allow runs that one call; Deny, a typed answer, no answer within `--ask-timeout` (600 seconds unless set, at most an hour) or no Notchling to ask refuses it, and a card left without an answer is withdrawn. Nothing becomes a rule. Each answer is written to the session log as decided on the card, and `--output-format stream-json` shows the card's id while it waits. A run that Notchling can't tie to a known agent session (started from a plain terminal or a bot), or with Act on Sessions off, can't ask and refuses those calls. `--fail-on-deny` keeps refusing at once, with no card. A new agent op, `ask.withdraw`, lets an asker close its own open question.
- Notchling Agent has an Auto mode: a reviewer model decides the calls that would otherwise ask you, including ordinary edits and commands that Full would just run. It keeps Full's boundaries and is never looser than asking for risky calls: your Ask rules, reading secret files, edits to secret, Git, shell startup and agent settings files (inside the folder too), pushes, deletes, publishing, sending data out, installing system-wide, ssh, commands too tangled to check, reading secret files or printing the environment from a command, passing a variable named like a secret to a command, unpacking an archive, URLs that carry a secret, MCP tools the server doesn't mark read-only whose name has a verb that changes something or no verb that reads, MCP reads of secret files, running a script or build file (Makefile, package.json, build.rs, justfile) that Git doesn't have unchanged (untracked, changed, outside a repository) or that was written, downloaded, unpacked, patched or pulled earlier in the same command or in this session, calls that quote text a tool, MCP server or skill returned, and any reviewer failure all still ask you. Web fetches and MCP calls go to the reviewer too, unless one of your Allow rules matches. The reviewer sees the session's goal and last turns, never a cut-off call, and has a limit of calls and tokens per session that carries over when you resume. Each reviewer decision is written to the session log. Pick it with `--mode auto`, `/mode auto`, the New Session sheet or Default Mode in Settings; only you can choose it. The reviewer is the session's own model unless `--reviewer-endpoint` and `--reviewer-model`, or `reviewer` in the agent's settings, choose another, also when you switch to Auto mid-session. Auto mode isn't available on Windows yet. For now a headless run (`-p`) refuses a call that needs you; cards for those come in a later phase.
- Every op that `notchling capabilities` reports as app-only now has a written reason in `docs/app-only.toml`: kept for the user on purpose, reachable another way, or plain app wiring. A new check (`GUARD-APP-ONLY-REASON`) fails on an app-only op without a reason, a stale entry, and a Settings control marked as wiring.
- Agents can change when and how far the bots of a project run. In the agent's own project, turning a trigger off, removing one and lowering a bot's level happen at once; adding a trigger, turning one on, raising a level and a live publish probe ask on one Inbox card that names the project and each change old → new. A change to another project's bots always asks. `notchling bot trigger on|off <id>` is new, and the publish dry run and the checks self-test are open to agents.
- An agent can read the phone bridge with `notchling bridge status`, `notchling bridge devices` and `notchling bridge tunnel`, without asking. It sees whether the bridge is on, the paired phones by a short tag and kind, and the tunnel's state, never a phone's name, a token, the tunnel's hostname or a pairing code.
- An agent can change Gate on Stop's settings with `notchling checks gate set`. A change to its own project's gate that only holds the agent harder (more retries, holding it when the checks run out of time) applies at once. Anything else asks you on one card that lists every change, old to new. An agent asks on a card to pause the gate for its own session (`notchling checks gate request-pause`), and can resume it without asking.
- An agent sets up checks for a project with one card: `notchling checks setup` asks to approve each set not yet approved, turn on Gate on Stop and install Claude Code's Stop hook, and Allow does them in order. Turning the gate off from an agent also takes a card (`notchling checks gate request-off`). The Checks page keeps its scorecards across restarts.
- When an agent works in a project that has check sets but isn't fully set up, Notchling offers once in the Inbox to set up checks. Set Up shows the setup card; Not Now waits until the project's checks file changes. Agents see open offers with `notchling checks offers`.
- Checks has a walkthrough map: `.notchling/features.json` lists a project's features, where each is reached, the journeys to walk and the test targets they run against. `notchling checks features` reads it, `checks features draft` proposes one from the project's feature map, README and web routes, and `checks features propose` asks you on a card before writing it. The card names the test targets and how many steps the journeys spell out. The card also lists each journey with its step count. Targets must be test hosts: localhost, a `.test` or `.localhost` name, or a name like `staging.example.com` whose first label is dev, test, qa, staging, stage, preview or sandbox. Writing the map is macOS and Linux only for now. The scorecard gains a Walkthroughs item, met when the file is valid and lists at least one feature. Doors (how a walker gets into each surface) and scripts (recorded walks) come in a later version of the file.
- Cluster shows Codex, Antigravity and Notchling Agent sessions on each machine, and a job can run Notchling Agent on a machine by endpoint name. Logins other than Claude's are still made on that machine.
- Agents can hand a job to Notchling Agent with `notchling delegate agent --endpoint <name> --model <model>`, and a Cost Profile role can pick an Agent endpoint. A new switch, Delegate to Notchling Agent, in Settings → Delegation turns it off.
- Delivery can take required checks from Checks. A project's `.notchling/checks.json` can name the CI checks each set stands for, under `ci` (`pr` and `train`). While those sets are approved and unchanged in the repository's main checkout, the merge train requires their checks on top of the ones `.notchling/delivery.json` lists. Checks only adds checks and never removes one. The CI names are part of the set's approval, so changing them needs a new approval. A mistake in `ci` turns off only this part and leaves the rest of the Checks file working. `notchling delivery status` and `delivery.status` show which checks Checks adds and, when it adds none, why. A main checkout approved under another path, such as a symlink, is named as such. The approval card and `checks.config.get` show each set's CI names, and `checks.config.get` shows a mistake in `ci` as `ciError`. `notchling checks ci [--path <folder>] [--json]` (op `checks.ci`) lists each CI name with its set, whether that set is approved, and whether Delivery uses it. Flaky tests still come only from the quarantine file, and the bug repro check, reviewer and auto-merge settings still come only from the delivery file.
- Gate on Stop now covers every AI tool: Notchling Agent waits for the project's checks before it ends a turn, the same way Claude Code does; Codex and Antigravity get the result after the turn. The Checks page shows what each tool does.
- Guard checks keep Notchling provider-neutral: a new branch on a tool name outside that tool's own files, or a new direct GitHub call outside the GitHub adapter, fails `guard lint`; today's ones are counted in a baseline that only shrinks.
- The mistake log can count the corrections you repeat in chat. When it is on for a project (off by default; an agent asks with `notchling checks corrections on <path> --reason <text>`, and you say yes on a card), Notchling looks each hour at what you typed right after an agent's turn, keeps only messages that read like a correction, and has the model of the read role sort up to 40 of them a day into short labels, like "commands go in fenced code blocks". The card names the tool and model the messages go to, and only that one is used: if the read role later picks another, nothing is sent until you say yes again. Pastes, code and anything that looks like a key are left out, and each message is cut to 300 characters. Claude Code and Codex chats are read; Antigravity chats are not yet, and both the card and `notchling checks corrections` say so. A label that comes back 5 times in 2 sessions offers to become a check, like any other repeated mistake. Only the label is kept, never your text: labels live in the same mistake log file as every other repeated mistake (`checks/mistakes.json`), and the switch and daily count in `checks/corrections.json`. `notchling checks corrections` shows the setting and today's count for the folder you are in, and `notchling checks mistakes --source correction` lists what it found.
- Agents can edit, remove, hold, resend and discard queued messages. On their own session's messages it happens at once; on another session's, Notchling asks you on one Inbox card that names the session, the message and the change, and nothing changes until you say yes. A card for a message that changed or was sent meanwhile is refused.
- Settings > Checks shows each project's five rules (Done Means Proven, A Second Pair of Eyes, An Independent Grader, One-Way Doors Wait, Mistakes Become Rules) with the feature each one switches and how each AI tool is covered, and a button that turns the rule on or off. Agents read them with `notchling project rules` and ask to change one with `notchling project rules set`. The mistake log now has its own switch.
- Agents can now change Semantic Search themselves. `notchling semantic set` turns it off, pauses indexing or shortens how far back it looks at once. Turning it on, resuming or a longer range asks you on one card that lists each change from old to new. `notchling semantic remove` asks you on a card that names the model and its size. `notchling semantic cancel` stops a download at once, and `notchling semantic refresh` rebuilds this Mac's meaning index, at most once in 10 minutes.
- The Settings sheet in Chat can be resized from its edges and corners and remembers its size, and the line between its Sidebar and the page can be dragged (double click resets it). Settings pages no longer run off the side when the sheet is narrow.

### Fixed

- `notchling capabilities` now says an agent turns on the Antigravity sidecar through `install.request`, asking on one card, instead of calling it app-only.
- `notchling capabilities` no longer calls 65 ops app-only when an agent can reach them through another command: it names that command, and so does the refusal.
- Chat shows each session the models, efforts and context window of its own tool (Codex, Antigravity and Notchling Agent too), not Claude's.
- Settings > Checks: the Turn On button for Gate on Stop, the Warm Start switch and each eval's Run button stay in view. The text beside them wraps instead of pushing them past the window's edge.
- Checks: the Review item counts Notchling's own Reviewer bot. When the project's Reviewer is on and bots are on, the item is met and its line says Notchling Reviewer with how active the bot is, so the scorecard and its upgrade jobs no longer suggest adding another review tool. A worktree or another checkout of the same repository counts too, and turning the Reviewer on or off shows at once without a rescan. A Reviewer set to Watch doesn't count, since it reviews no pull requests. When it only watches, when bots are off, or when Notchling can't tell yet, the line says so. Code owners still count as before.
- Checks run cargo and local test servers inside their sandbox: a set can write to cargo's build folder and, with `"network": "loopback"`, reach this Mac only. A step that can't start says "couldn't run" instead of failing, and a failed step shows its exit code and the line that names the failure.
- Checks: setting up Gate on Stop from its card now fails, and turns the gate back off, when Claude Code's Stop hook could not be installed (for example while Notchling's install switch is off), instead of reporting success.
- A background session that closed its question no longer stays in Needs input, and a pick that lands on a closed question keeps your choice with Send as Message.
- Machines and the nightly checks reach GitHub through one place, and only GitHub hosts: a repo on another host is refused rather than sent to it.
- A session Notchling can't tell the tool of is no longer stopped, removed or messaged as if it were Claude Code: the request is refused as an unknown tool. The provider matrix now says what the code does for Antigravity hooks and Claude delegation, and has rows for history, suggested replies and visualize.

## [2.8.0] - 2026-12-16

### Fixed

- `notchling agent` runs on Windows: its lease reads the process start time there too.
- Switching a Claude Code account works again when MCP logins make its Keychain item just over 4000 bytes: the login goes to security single-quoted, so the quotes in it need no escaping, and the whole 4096-byte line is used.
- On Windows a running `notchling agent` session shows as running: its lease no longer locks the holder line other processes read.
- A session continued under a new id on another account or lane no longer sits beside its old row as a second plain Stopped row: the old row now says "Continued in" with the new session's name, whichever config folder it lives in. A session is never named after a `!` shell command line any more; it takes its custom name or first real prompt instead.
- New Session on a lane whose Claude Code background service lost its key now says so in plain words and offers Restart Lane Service, which asks first. Agents restart it with `notchling lanes restart-service <lane>`.
- The Reviewer's post retry finds a pull request by its number, so one beyond the first page of open pulls is posted, a closed or merged one is not posted to, and a post it cannot retry now ends as failed with a notice after five tries.
- The suggested next prompt no longer makes the reply box taller: it stays on one line and is cut with an ellipsis, in Chat and on the phone. It also hides while a message is sending or waiting to go, so a sent suggestion does not come back. Ended sessions (done, failed, stopped) no longer offer one.
- A Verifier check stopped before it starts no longer frees an extra check past the daily cap. `notchling github poll` waits out GitHub's rate limits and refusals and asks each repository at most once a minute. A card you send still posts while the Verifier is paused, and resuming clears its failed-post count.
- The work status watch counts failed reads again from zero after any pass whose reads worked, so earlier failures no longer add up to a false "cannot read" notice.

### Added

- Switch now shows on a Claude Code account that a lane uses. Switching the main login to it swaps the two: the lane takes the account the main login leaves, or another free signed-in account, and no login is used in two places. If a step fails, the lane is put back and the main login stays signed in. `notchling accounts switch` does the same on one consent card that names the lane move, and `--json` reports it.
- Chat's reply box shows the next prompt Claude Code suggests for an idle background session as grey text. Press Tab to put it in the box and edit it; Enter on an empty box does not send it, and it goes away when you type. `notchling sessions --json` lists it as `suggestedReply`, and the phone shows it with a Use button.
- Settings has a new row, Check GitHub Every, for how often the Verifier looks at GitHub for new and changed issues (2 to 60 minutes, 5 by default), and `notchling settings set githubPollMinutes` changes it; a change applies at the next check without a restart. Resuming a project clears the Verifier's failed-post count only when the project was paused, and a forced poll reads the clock again for each repository.
- The Verifier pauses itself after three failed posts in a row and says so in the Inbox. Check Again on the GitHub bot resumes a poll that GitHub refused, at once. `notchling github poll [--project <p>]` reads GitHub now instead of waiting for the next poll. A reproduction brief names a Cargo workspace's member packages, a stopped check frees its machine's place early, and a check stopped before it starts gives back its share of the daily verdicts.

## [2.7.0] - 2026-12-15

### Added

- Accounts shows the Vault in three panes, with a Sidebar, search and a Details Panel.
- `notchling limits --tool agy` (and `--tool codex`) now lists every login of your organization with its last stored reading for each pool, and `notchling delegate-models` counts an Antigravity pool as full only when every login turned on for delegated work that a job can reach is full in the pool of the chosen model.
- An agent can run an Antigravity job on a saved login that isn't the active one, with or without writing files. It moves to another login when one hits a limit, keeps the run's files, and frees logins left claimed by a dead job.
- A personal bot can talk on Telegram. `notchling bot channel add telegram <bot> --token-entry <entry>` asks on a card to connect it with the bot token in a Vault entry ("Replies and cards are sent to Telegram"), and `notchling bot channel pair <bot>` puts a one-time `/pair` code in the Inbox. The first private message with that code becomes the only person the bot answers; anyone else starts nothing and is logged. The Mac long-polls Telegram's Bot API: no port is opened and there is no webhook. Replies go back as messages, and an action card goes out only as a title and a Review in Notchling button. `notchling bot channel list|remove` and the `bots.channels` and `bots.channel.*` ops do the same for agents.
- A bot can propose an action (send mail, post, write somewhere) and shows it to you on a card first. You allow it once, change the text, deny it, or give a narrow standing grant on the Mac; the phone can allow once, edit or deny.
- A personal bot with its own soul, core memory and journal lives on a new Assistant page. It thinks through your Delegation pool, talks with you in Chat, uses skills, and asks you on consent cards before it acts.
- A bot's connectors use secrets from the Vault without ever seeing them.
- Pictures and other media a bot makes are kept in a media store and shown as tiles in Chat and on the phone.
- A bot can search its own memory, and its marks on past notes are kept.
- A personal bot can run daily routines, keeps a record of what it did each time, and shows up on the phone.
- Bots is laid out like Accounts and Vault: a Sidebar lists your personal bots and the project bots with search, the selected bot's pages fill the middle and its details sit on the right. A personal bot's dot shows when it is working, a removed bot says it is gone instead of offering Set Up, and Stop All sits apart from Refresh.
- The file panel in Chat can now edit a file, such as .env, and save it.
- A project can list its own check sets in .notchling/checks.json. Each set is approved once per Mac and runs sandboxed.
- An eval now says when a rule makes things worse (Harmful), can ask a judge from another model family for a score that never decides the verdict, and `notchling checks eval show` lists each arm's passes, tokens, time and score.
- Evals measure a rule on trial runs before it becomes a check, and an Evals section on the Checks page shows the verdicts and cost.
- Gate on Stop runs a project's fast check set when an agent ends its turn, and tells the agent what failed so it can fix it before you look.
- The same gate now runs when a Codex or Antigravity turn ends, with its own feedback setting for each tool.
- Nightly checks run a project's approved heavy checks on your idle cluster machines overnight, from the default branch only, and one Inbox card each morning sums up what failed. Only Macs run them for now: Linux and Windows machines skip nightly checks until Notchling can sandbox them there.
- Project Checks shows a read-only scorecard of a project's checks: which tests, lint, type and security checks it has and which are missing.
- Settings has a Checks page of its own, and an agent whose check set isn't approved can ask you on an Inbox card that shows the set, its steps and the files hashed; Approve approves exactly that hash. Each set's last run is kept, so it is still shown after a restart.
- An Upgrades card on the Checks page starts a job that fills a gap on the project's scorecard, for six stacks. The job counts as done only when a new scan of its work shows the gap closed.
- A filled upgrade job opens its pull request: Open Pull Request on the Checks page, `notchling checks upgrade open <job>`, or an agent's `notchling checks upgrade pr <job>`, which asks on an Inbox card first. The project's bot writes the branch's changes to GitHub as one commit and opens the pull request for Delivery's train.
- Gate on Stop can start the fast set early: with Warm Start on for a project, the checks run once the agent has been quiet for 10 seconds after an edit, so the result is often ready when the turn ends. A newer edit stops that run. It is off by default, and Settings > Checks and `notchling checks gate` show how often a turn end found the result ready.
- Notchling's Codex review and judge defaults use gpt-6.3-astra. When your Codex doesn't list it yet, Notchling uses the newest Astra it does list, at the nearest lower effort that model offers, and says so. This effort step-down also applies to Antigravity replacements: a replacement now takes a lower effort instead of moving to the next fallback. The Cost Profile follows the same pick as the role views, including your own not-for rules and the provider's replacement hints.
- Each Organization gets its own GitHub bot with only the permissions it needs. Accounts > GitHub creates it, links an existing one, installs it and grants missing permissions, and an agent can ask you on an Inbox card to do so.
- The Verifier now watches each project's GitHub repository through its Organization's bot, gives each new issue a verdict, and shows on the Bots page who reported it and how confident it is. An issue from someone outside the project is read by no model: it is marked Needs a Maintainer until you choose Try It on its Inbox card. Trying to reproduce a bug with one failing test is built but stays off: it runs only on this Mac, and nothing is tried until a tool can write the test with its tools and network turned off by its provider, which none can yet. It stays within 20 verdicts a day per project and 3 re-checks per issue, keeps what it could not check today for tomorrow, and an agent can ask you on an Inbox card to change its settings. Nothing is posted to GitHub yet.
- The Verifier now posts its verdicts on GitHub through the Organization's bot. Each comment is fixed English text with the evidence in one slot, ends with a "Checked by" line and a hidden marker, and is posted once per issue and outcome, even after a restart. The issue's Status moves to Todo, Duplicate or Not planned where the repository has issue Status. With Post set to auto, a collaborator's verdict that code could check is posted at once. Every other verdict, every stranger's issue, and every "not reproduced" or "does not fit" verdict waits on an Inbox card with Send and Skip, answered on the Mac or a paired phone. A card left 7 days is skipped. A comment from the reporter or a collaborator, or `/notchling verify` from a collaborator, checks the issue again. Daily caps, a missing Issues permission or a Vault value in the text hold the post with one notice. A daily digest lists each verdict and what was posted. `notchling bot posts`, `notchling bot status <issue>` and `notchling bot verdict send <issue>` give agents the same view, and agents may ask for a card. Auto-queue stays off.
- Search machines and worker jobs in the standalone Machines window. Filter by organization or status, review one machine at a time, and find morning tasks in the sidebar.
- Settings has a Sidebar and search, a short description for each setting, and a Changed page that lists what you changed.
- A delegated job in Chat's Details Panel names the machine it runs on after the tool, for example `Running · Claude Code · m1 · <account> · opus high`. A job on this Mac shows its name only when the cluster has more than one machine. `notchling delegate --machine <node> --json` also prints the machine. The phone's subagent rows don't show it yet: the optional `agentconsole.v1` field is left for a later change.
- `notchling bot eval [<bot>] [--skill <skill>]` replays every built-in bot skill (the Assistant's skills, the Verifier and the Reviewer) over recorded brain replies and reports pass or fail per case; live runs (`--live`) aren't available yet. `notchling bot page publish <bot> <page> [--to <folder>]` raises a card with the page's preview, where it goes and who can see it, and publishes the page to a folder on this Mac only after you say yes; publishing it again replaces the earlier copy.
- A personal bot can be pinned to a cluster machine of its organization that is marked to run models: its runs happen there and what it makes comes back to this Mac. The machine checks for itself that it belongs to the organization and has Bots on. A machine that is offline, or that can't start a run, falls back to this Mac, and the bot's row says so; so do files that couldn't be saved here or were dropped after a day. Stop ends the run on the machine too. `notchling bot pin`, `bot unpin` and `bot machine`; an agent's pin asks on an Inbox card.
- The Verifier can queue issues for the Builder by itself: with Auto-queue on for a project, a collaborator's small issue that a test reproduced gets the `notchling:queued` label, at most 3 a day; the 4th waits with a notice. Small means a body of at most 4,000 characters that names at most 5 file paths and no protected one (`AGENTS.md`, `CLAUDE.md`, `.claude/`, `docs/notes/`, account or settings paths); an issue edited after its verdict gets no label, and the Builder only takes a label the project's own App added. It is off by default and turning it on needs your yes on a card. The phone shows the Verifier's cards with the verdict, and you can Send, Skip or edit the text there.
- The Reviewer can post its review on the pull request through the Organization's GitHub App: one comment-only review per head, with line comments on changed lines, the rest in the summary, and the findings fixed since the last head. It reads the project's rules from the base branch, never from the pull request. Posting is off until it is turned on for the project, and `bots.reviews` shows `posted`, `reviewUrl` and `fixed`. It looks for new pull request heads every 5 minutes, or the project's own interval (5 to 60), through the bots' switch, grants and limits. `notchling bot review <pr> --project <p>` reviews one pull request now, and `notchling bot review settings` reads or changes the interval, Post and the rules file: a narrower change applies at once, a wider one asks on a card. The Bots board has an Open Review button on a posted review, and the daily digest says how many reviews it posted and opens the newest. A post GitHub refuses or fails is tried again from the saved findings, with no new model run: after 5, 10, 20 and 40 minutes, then one Inbox notice; a post held by the daily cap goes out the next day. It reviews a pull request at most 6 times a day.
- Work Status moves an issue to In progress when an agent branch for it appears and to In review when a pull request that closes it opens, with no comment: turn it on or off with `notchling bot work-status`. Only pull requests from collaborators move issues, drafts are skipped, and what already exists when it is turned on moves nothing.

### Changed

- **Breaking:** The Secret Vault no longer hands secret values to agents. `notchling secret <name> -- <command>` keeps its spelling, output and exit codes, but Notchling now runs the command itself with the secrets only in that command's environment, hides them in its output and gives back the hidden output and the exit code. An older `notchling` that asks for values is refused. A secret you add now asks before each use; secrets you saved before keep their setting. Each approval is for that one request: the agent, the item as it was when you were asked, its variables, the folder and the exact command. If the item changes while you are asked, the use is refused, and the next use asks again. Always Allow is only on the Mac, never on the Inbox or the phone, and always ends: you pick 8 hours, 1 day or 7 days, and it ends early if the item changes. If the agent's command line quits while you are asked, the request ends and nothing runs; if it quits while the command runs, the command is stopped. Always Allow for a machine's admin password covers only that machine's sudo, never agents. The app is now signed with the hardened runtime.

### Fixed

- The usage bars in the Accounts Details Panel fill the pane's width, not only the width of their label.
- After an Antigravity account switch, limits read from another account's server are kept under the account they belong to.
- A bot's Telegram channel is safer and lasts. A forwarded message is never acted on: the bot asks you to say it in your own words. Once someone pairs, the Inbox names the Telegram account (its @username and id), and only the Mac can allow the pairing card. When the 14 days end, `notchling bot channel add telegram <bot> --token-entry <entry>` renews the channel from one card and keeps it paired, and `bots.channels` shows `expired` and `account`. While the bots switch is off, new messages wait in Telegram and get no reply. Messages that waited more than 10 minutes, for example while the Mac was off, are not run. Stickers, photos and large files from you get a reply instead of being counted as strangers.
- A bot sheet with a card taller than the sheet now scrolls under its header instead of being cut off.
- The phone bridge no longer fails to start when two listeners race for the same port.
- Gate on Stop keeps checking when another session edits the project after the gate joins a warm run. Pausing the gate for a session also pauses warm starts. With enough project history, `notchling checks gate status` shows estimated token savings for the last seven days.
- When an upgrade changes several check sets, each changed set now gets its own approval card, both when the pull request opens and when it lands, instead of only the first one.
- Upgrade pull requests now check files for Vault secrets, preserve existing branches and explain why opening a pull failed. Changed check sets prompt for approval when the pull opens and when it lands. After closing a pull, use `notchling checks upgrade not-now <job>` to clear its link and start a new run.
- Delegated Codex and Antigravity jobs can use another login with room and update both usage readings while other sessions keep their login.
- `notchling delegate-models` no longer picks a Codex model whose pool the limits reading says is full: another login's idle numbers don't reopen it, so it skips to the next tool with room or says none has room and when the first one resets.
- Claude Code menus and questions whose footer is in lower case are now recognized, so you can answer them from Chat.
- The Verifier's comments are checked against every value in the Vault before they go to GitHub, and nothing is posted when that check can't run. Pressing Send while Bots or the Vault is off, or when GitHub doesn't answer, keeps the card open with a note so you can press Send again. A Status change that fails after the comment landed no longer marks the comment as failed. A post cut short by a quit or crash is sent again on the next try. A re-check after a comment now shows the new comments to the Verifier. A newer verdict that holds its post removes the old card, an expired card can be asked for again, and `notchling bot status` follows the Bots switch.
- A hook test that could fail on a busy machine now waits for the daemon to be asked instead of checking at once.
- In Settings, MCP Servers keeps Import from Claude Code inside its card: the command field and Add share the first row, and Import from Claude Code now sits beside Add Claude Code MCP Server… on the second row, wrapping when the window is narrow.
- The MCP Servers panel in Chat no longer shows another folder's servers, waits long enough for the list to load, and Sign In and Remove act only on the session's own folder.
- The usage bars in Accounts fill the details pane, and a menu row's hover covers the whole menu width.
- A right-click menu near the bottom of Chat opens upward so it stays inside the window.
- Notchling no longer rebuilds the transcript of every row on each idle tick, so CPU stays low with many sessions.
- A command that is stopped because its secret was revoked gives back nothing, even when it printed before the stop.
- A delegated Codex run on another login no longer keeps that login closed to switches after it ends because of a process it left behind, and a Codex process that exits or can't be read while Notchling checks no longer closes every other run's login. Logins Codex moved away from stay protected across a restart only while a Codex process from before the move still runs. A process that uses a run's login folder but isn't recognised as Codex, such as a renamed Codex binary, no longer keeps that login closed.
- An allowed request that is withdrawn before it applies keeps its answer in the Inbox and shows a withdrawn outcome.

## [2.6.0] - 2026-12-09

### Added

- An Antigravity account that is not in use can be refreshed with `notchling accounts refresh <account>`: Notchling runs agy as that account in a private folder, after you allow it on a card.
- Add MCP Server… for Claude Code sessions: a sheet in a session's menu, the Details Panel and Settings with one-click servers (Notion, Linear, Sentry, Atlassian, Asana) and a form for your own, where a value is picked from the Vault and never typed. A server that needs it opens the browser to sign in. The Details Panel lists a session's MCP servers with a state dot, and Sign In and Remove on each. `notchling mcp` does the same from the command line, and an agent asks on an Inbox card.
- Accounts has a Notchling Agent tab that lists the model endpoints Notchling Agent runs on. Each row shows the name, address, Vault entry, the last check with its tools and context, and the models it listed. Add Endpoint takes a name, a preset, an address and either a new key (saved in the Vault) or an existing Vault entry, then shows the check result. Test, Edit and Remove are on each row. A key is never shown.
- A host that drives Notchling Agent over ACP is now asked before an edit, a command or an MCP server, and gets the agent's questions too, instead of the agent refusing silently.
- Chat can steer a queued message into a running Notchling Agent turn, take it back, stop the session and change its model, mode and effort.
- Notchling Agent keeps its own list of trusted folders. In a folder that isn't trusted it loads no project instructions, skills, MCP servers or saved rules, and says so. The terminal session asks once, and `notchling agent trust <folder>` trusts a folder; folders that already had sessions stay trusted. `-p` runs accept `--trust` for one run. An agent can't trust a folder (`notchling agent trust` needs a terminal), and the start card of an agent session says when the folder isn't trusted yet.
- In a Notchling Agent terminal session, `/model`, `/mode` and `/effort` show or change the model, mode and effort from the next model call. The session also gets a mailbox for queued and steering messages, so a front end can add, promote or take back a message while a turn runs.
- Settings, Notchling Agent now lists the MCP servers the agent can use, with Add, Remove and Import from Claude Code. A secret is only ever a Vault reference. An agent can ask to add or remove a server with `notchling agent mcp request set|remove`, and you say yes on a card; `notchling agent mcp servers` lists them.
- New Session can start a Notchling Agent session in the daemon from Chat or from an endpoint's New Session button in Accounts, with its endpoint, model, mode and network choices.
- An agent can start a Notchling Agent session with `notchling session new <folder> --tool agent --endpoint <name> --model <model>` (or `session.start` with `tool: "agent"`): the card shows the endpoint, model and mode, never Full, and the session opens in your Terminal. For now it is view-only in Chat: replies can't reach it from there. The card is withdrawn if the endpoint is removed, changes its address or drops the model before you allow it. `notchling agent --endpoint <name>` also takes a Vault entry that has a URL, with the key from the Vault and no `notchling secret` wrapper.
- You can change the model, mode and effort of a Notchling Agent session while it runs, from `notchling session options`.
- Chat and the notch can answer a Notchling Agent's permission prompt: Allow Once, Allow for Session, Always Allow or Deny, with the diff shown.
- A Notchling Agent session shows its permission requests and questions as cards in the notch, Chat and the Ask list.
- You can reply to a Notchling Agent session from Chat or an agent: sent at once when idle, queued behind a running turn, or steered into it with `--steer`, and taken back while it still waits.
- Notchling Agent sessions now run inside Notchling: start, stop, interrupt, remove and resume them from the app or with `notchling session`, and use `--terminal` to start one in your terminal instead.
- Settings > Agents has a Notchling Agent tab. Default Endpoint and Default Mode (Plan, Ask or Edits, never Full) fill in what a session is started without, from `notchling agent`, `notchling session new --tool agent` and an agent's session start, and a flag you give always wins. Keep Idle Sessions For sets how long an idle session stays open, 1 to 120 minutes. Share Claude Code Skills moved here from Skills & Models, and Manage in Accounts opens the endpoints. An agent can read these with `notchling settings`, change the idle time freely, and asks you before it changes the default endpoint or mode.
- A Notchling Agent session running in a terminal can now be driven from Chat: send, queue, steer, stop and answer its questions from either place, and the first answer wins.
- `notchling delegate agy --write` asks Antigravity for its auto mode when the account offers it, so the delegated run can build and test in Antigravity's sandbox: commands run sandboxed, writes stay inside the folder, a request for a path outside it or to bypass the sandbox is still declined, and the commit stays with you. Without auto mode it works as before.
- Antigravity accounts whose limit window has reset show an estimated 0% with the reading's age, and Notchling reads the current account before it switches away (#289).
- The Bots board shows an Issue checks section for each project: the latest verdicts of the Verifier, with the class, the outcome and a short note.
- Bots has a Verifier that checks each new issue of a project: bug or feature, a duplicate, missing details, or whether it fits the goals. This first step only reads issues and keeps its verdicts; nothing is posted to GitHub. `notchling bot verify <issue>` checks one issue and `notchling bot verdicts` lists the verdicts.
- Chat has Continue On… in a session's menu (the row's right-click menu and the ⋯ button): a small sheet to continue a Claude Code or Codex session on another account, model or tool, with the tools that aren't built yet shown held. When a session's limit ring is full, its card offers Continue On… too.
- Agents can read a message of a Claude Code session as Markdown or as the HTML that Copy puts on the clipboard: `notchling sessions message <session> <message> --format markdown|html --json`. It reads only sessions of the caller's own organization and masks text that is not the caller's own session.
- Copy on a Chat message now puts the formatted text on the clipboard as well as the Markdown, so pasting into Zalo, Gmail, Mail, Pages or Word keeps bold, lists, code, links and tables, and plain-text fields still get the Markdown.
- Copying a selection in Chat (⌘C or Copy) keeps the formatting of what you selected when you paste it into Zalo, Gmail or Word: headings, lists, bold, code, links and tables. Pasting into a plain text field gives the same text as before.
- An agent can add a machine to the cluster by its address with `notchling cluster add user@host`: one card adds the machine to Machines, turns Cluster Node on for it and lists every step it may need, and one Allow runs them all. A machine already in Machines with Cluster Node off gets it turned on in the same plan. `notchling cluster add status` shows each step as done, waiting or failed with the reason, and a health line for the member after the join.
- An agent can add a machine to the cluster with `notchling cluster add <machine>`: one card shows every step, as which user and whether an admin password is needed, and one Allow runs the plan inside Notchling. `notchling cluster add status` follows the run, and the join token never leaves the daemon.
- Machines has Add to Cluster… on a machine that is not in the cluster, and the Cluster sheet has Add Machine by Address… (user@host, optional name) beside Add Machine. Both ask for the plan, then a status card shows each step as done, waiting or failed with the reason, and the member's health line, until the add ends.
- A delegated Codex or Antigravity run that hits a limit and moves to another account now continues in its own conversation instead of starting over; if the conversation cannot be continued, it starts again with a note to check the folder for finished work. `notchling delegate --json` shows `resumed`.
- Settings, Delegation has a switch for each Codex and Antigravity account, like Claude's: an account that is off is never picked for a delegated job, and `delegate-models --for` says it is turned off for delegated work. With none set, every account may be used. Only you change these lists; an agent can't.
- Picking a model for a job (`notchling delegate-models --for <role>`) now looks at every account a delegated job can use, not only the active login. It skips accounts that are signed out, turned off for delegated work or past 85% of a limit, takes the one with the most room, and says which account it chose and why.
- Delegation picks an account by room, reset time and live jobs, and caps jobs per account: at most 2 Gemini jobs on an Antigravity account, at most 1 job on an account past 70% used, none past 85%. Each delegated job keeps why it was picked (`--reason`, `reason` in `notchling delegate --json`), and `delegate claude --account auto` ranks accounts the same way as `delegate-models --for`.
- A merge train tests batches of approved pull requests on top of main and moves main only to the exact commit it tested, finds and sends back the pull request that broke a batch, and keeps a flaky test from landing. It is off at every start; `notchling delivery train status|run|hold|resume` controls it, and the GitHub side comes later.
- Settings, Delivery has a Phase choice for the merge train: Shadow (the train does not run), Train (it lands only changes you approved at their latest commit), and two later phases that stay unused until you say so. The tier check now reads the project's own delivery file, which it could not before.
- The merge train can now open a pull request that quarantines a flaky test, and `notchling delivery quarantine list` and `remove` read and change the list.
- Settings > Delivery shows how a project's last merged pull requests would be tiered with the rules you are editing, before you save, and `notchling delivery config preview` does the same from the command line.
- The merge train now tells the Inbox when a batch landed, when a pull request was sent back (with the reason, including the new recheck reasons) and when it held itself after three failures in a row; the held notice has a Resume button. An agent that wants the train on, or resumed after a hold, asks with `notchling delivery train ask --reason <text>`: a card asks the user, and Allow does exactly what the user's own switch does. `notchling delivery train log` shows what the train landed, sent back, held and resumed (kept in the data folder, bounded), with how many pull requests landed in 7 and 30 days and the median wait from approval to land.
- The merge train can use a GitHub App named in .notchling/delivery.json to build train branches, read their checks and move main to the tested commit.
- Just before the merge train moves main it reads every pull request in the batch again: if a head moved after the test, an approval is gone, changes were requested or the pull request no longer merges, that pull request is sent back with the reason and main does not move. While the train is on and the phase is 1 or more, the daemon also posts the `delivery-gate` check on each open pull request head from the tier classifier (never approving or merging), and `notchling delivery gate status` shows each pull request's tier and whether the gate is posted.
- `notchling dispatch --code send` reads the project's git remote and sends it the way it fits: from GitHub, from another git host, or as a git bundle when there is no remote. Its output says which (`source`, `remote`), and the card for the user names it. New Session shows the same line under the chosen repository, and Machines shows each machine's project remotes.
- A project with no remote can now be sent to another machine: its commits go along as a bundle and the work comes back as a branch. `notchling machines remote` tells which way a project folder would be sent (GitHub, another host, or no remote).
- Notchling Agent sessions now run in the daemon and work like any other session: start from Chat, reply, queue, steer and take back, answer permissions and questions, change the model, stop, resume, remove, and see their cost and search results.
- Settings > Agents labels a tool Preview while it cannot yet start, send, remove or manage logins, and `notchling providers --json` says which parts are missing.
- A session's menu in Chat offers the same actions for Claude Code, Codex, Antigravity and Notchling Agent sessions: Copy Session ID, Close, Close All, Stop, Interrupt Turn, Resume, Remove, Open Folder and Reveal in Finder. An action a tool can't do stays in the menu, dimmed, with a tip that says why.
- `notchling session continue <id>` continues a Claude Code session on another account or model, or hands a Codex session over to a new Claude Code session in the same folder with its first prompt and last reply; the same consent as resume applies.
- Settings has a Delivery page where a project's tiers, size caps, merge train and runners are edited, with a preview and a pull request instead of a direct change.
- A change to a project's delivery rules, including where its builds run, can be proposed from `notchling delivery config propose` as a pull request through the project's bot; the default branch is never changed directly.

### Fixed

- New Claude Code sessions keep their selected row in Chat and show your first message while the session opens.
- Antigravity 2.38 limits refresh again: Notchling reads the local server's token from Antigravity's own daemon file, and old Antigravity numbers count as unknown, not as a full pool. A used-up Antigravity window now shows as 100% used instead of disappearing.
- A new Notchling Agent session no longer stays a "No transcript yet" placeholder: its row opens as the real session, so Send and Close work.
- Notchling Agent sessions can be removed (they go to the Trash once they are idle), and their Sidebar row shows the endpoint and model under the title.
- A delegated Antigravity or Codex run is no longer refused by an old limit hit: a fresh reading with room wins, and a run that succeeds clears the hit. `notchling limits --json` now lists the stored hits for every tool, with their model, pool and reset time.
- An Antigravity account on Google AI Pro now shows its plan as "Google AI Pro" instead of "Starter", and signing in again with the same Google account updates its row instead of adding a second one.
- In an Antigravity chat your own message now stays in the conversation instead of showing as Queued and then vanishing.
- Antigravity limits refresh as soon as the switched account's Antigravity answers, and show the old numbers as old until then. An answer from another account (an old Antigravity session) leaves the new account blank until the next sync.
- A local API test that checks another process can't use the app's connection no longer fails now and then: it waits for the reply without touching the socket itself.
- A message with a long paste no longer leaves its faded "sent" copy under it in Chat once the real message shows.
- Machines no longer shows "saving the cluster failed: disk I/O error" long after the cluster file is fine again, and clearing or setting aside the cluster file no longer breaks a save running at the same time.
- When a Codex turn ends with an error, Chat now shows Codex's message under that turn instead of only "Worked for".
- A delegated Antigravity run that asks for a shell command is told to use its file tools and carries on, and a `--write` run that ends with no file changed after a declined command now fails with `declined_no_edits` instead of reporting done.
- The merge train's GitHub side trusts a gate verdict only from the gate App's check run for this pull's head and base under the rules now on main, says why a verdict doesn't count, waits for every workflow's re-run of a check name they share, and handles busy or moved GitHub answers without stalling.
- A session started from New Session keeps its row, with your first message shown, until the real session appears, for Codex, Antigravity and Notchling Agent.
- A new session keeps what you typed, dropped pictures and queued messages when it becomes the real session.
- On the phone, a session whose folder was deleted on the Mac shows "Folder missing" on its row, its conversation names the folder, and the message box says it cannot reply or resume instead of showing a raw error.
- Reload Session now restarts a Claude Code background session that is waiting for your next message. Before, such a session counted as having a question open, so a reload from the session itself answered ok and then waited for ever.
- In Chat, a session whose folder was deleted shows "Folder missing" on its row, and its conversation says so with Remove Session and New Session buttons. The Terminal panel says it opened in your home folder instead of doing it silently, and `notchling sessions --json` marks such a session with `folderGone`.
- Replying to or starting a session whose folder was deleted now says "This session's folder is gone" and names the folder, instead of "No such file or directory (os error 2)".

## [2.5.0] - 2026-12-06

### Added

- In a Notchling Agent session, a line starting with ! runs as a shell command in the terminal session.
- Add a model endpoint for Notchling Agent like a login: its URL and API key go in the Vault, `notchling agent endpoint add|update|list|test|remove` manages it, and Notchling asks on a card before an agent adds one.
- Notchling Agent is a provider like Claude Code, Codex and Antigravity: its sessions show in the notch and Chat, with costs, search and who started them.
- Click the version beside ? in Chat to see What's New, and see it once by itself after an update; `notchling whats-new` prints the same notes.
- Delegated Claude jobs show under Subagents in Chat, with their account and conversation.
- A pasted message in Chat keeps its pasted text: a chip shows its size and opens the full text.
- Notchling Agent sessions are listed and readable from the phone.
- A command written with its full path, like /opt/homebrew/bin/gh, gets a Run button in Chat.
- The Vault has search by name, compact rows, and the same Sidebar, list and Details Panel layout as Chat.

### Fixed

- A Notchling Agent transcript with a time after now no longer counts as just written.
- Chat no longer rereads every delegation record on each refresh, which made the Mac slow with many delegated jobs.
- Open Machines on a version-drift card in the Inbox opens Chat's Machines sheet.
- Inbox card buttons use the same padding as its tabs.
- When a login refuses a switch, limit watching passes over that account for the next one at the next check.
- Updating a machine says plainly when it runs no Notchling, and waits for a restarted daemon.
- Buttons in the notch's pop-up windows show the pointing-hand cursor.
- Chat's reply box stays in the window when several cards stack above it.

## [2.4.0] - 2026-12-05

### Added

- Notchling Agent can use MCP servers (stdio and Streamable HTTP, tools only): it asks once before starting a new or changed server, and `notchling agent mcp list|add|remove|import` manages the list, with secrets kept as Vault references.
- Notchling Agent loads skills: its own folder, the session folder's .notchling, .agents and .claude skills, and your Claude Code skills (turn that off with Share Claude Code skills or --no-shared-skills). A Skill tool loads one, and `notchling agent skills` lists what loads.
- `notchling delegate claude --account` runs a job on a Claude account you turned on for delegated work.
- Settings has a Delegation section with one switch per tool (Codex, Antigravity, Claude), so you can keep a tool free for your own work: agents can no longer hand it new jobs, and a job already running keeps going.
- `notchling agent` runs Notchling's own coding agent over any OpenAI-compatible endpoint (such as a local Ollama or Qwen server), with the endpoint's key taken from the Vault. It reads, edits, searches and runs commands in a sandbox, with Plan, Ask, Edits and Full modes, rules for what it may run, WebFetch, and compaction when the conversation grows long.

### Fixed

- Notchling Agent finds the real context window of an Ollama endpoint instead of assuming a small one, and `--context <tokens>` sets it by hand.
- In Chat, a conversation that lives in the Antigravity app now says its model and effort are changed in the app, instead of saying forever that Antigravity is still opening it.
- A question a subagent asks just as its main session stops waiting for questions is now handed to the main session instead of being missed.
- Turning Chrome on or off, or reloading a session, no longer waits for background commands that belong to a session process that has already ended.
- A background session that continues an earlier conversation is now recognised when it asks to reload itself, so it no longer hears that Notchling can't tell which session it is.
- After you answer a question or a permission card in Chat, the card no longer comes back for a moment before it goes away.

## [2.3.0] - 2026-12-04

### Added

- Chat shows the app version beside the ? button.
- Updating machines runs in the background, with progress in Machines, an Inbox notice when it ends, and `notchling machines update --no-wait`.
- Notchling keeps its own skills and hooks up to date after an update, unless you edited them (click Update once after installing this version).

### Fixed

- You can now select and copy text in Markdown tables in Chat replies.
- A new Codex or Antigravity session in Chat no longer shows the previous session's conversation, details and model.

## [2.2.1] - 2026-12-03

### Fixed

- The Bots board no longer says "no such table" after updating.

## [2.2.0] - 2026-12-03

### Added

- The Bots board shows each bot's schedule and latest run or skip, and flags projects that still need a repository.
- The cost guard can block as well as log: set `costGuard` to `block` and Claude Code is told no when it starts a Fable helper for anything but `[hardest]` work (or without an `up:` reason), a premium model for routine work, or a sleep loop, with a short note on what to use instead. The default stays `log`.
- Agents can open small, reproduced issues for a project and have the Builder take them at once, by an Issue policy the user sets on the Bots board: Ask (default), Small ones on their own, or Off.
- The Inbox shows a Ready to merge card for each open pull request the project's GitHub App opened, with its checks and files changed; Approve and Merge approves and squash-merges it with your own gh, and Approve all does every one at once.

### Fixed

- A long multiple-choice question fits: in the notch it wraps whole words, Vietnamese included, and its options scroll with the answer field still in reach; in Chat every option shows.
- Allow on an agent's request to turn on Bots now turns Bots on; the card used to show no words for that switch and its Allow did nothing.
- You can now set the Cost Guard to Off, Log or Block in Settings > Models & Costs, and an agent can ask you to turn on Block.
- Codex and Antigravity delegates can switch accounts after a quota hit and retry once when the tool becomes idle. Notchling remembers which accounts have hit the limit until it resets.
- Chat can submit typed answers to multi-select questions, with or without checked options.
- Manual phone pairing accepts certificate fingerprints with colons or spaces and names the field that needs correcting.
- Pictures from before a session was continued now open on the phone.
- A shell command sent with `!` while Claude Code is busy now shows as one queued message in Chat, not two.
- Removing a Background session that Claude Code keeps now says why, with its worktree and reason, in Chat and in `notchling session remove`, instead of "The request didn't go through".
- Chat's Run button now appears on a code block that is a complete one-line loop, if or case, such as a `! for n in 1 2 3; do …; done` line.

## [2.1.0] - 2026-12-02

### Added

- Maintainer bots for your repositories: the Reviewer reviews pull requests through a delegated tool and posts the result to the Inbox, the Planner turns queued issues into plans you approve on a Plan card, and the Builder builds an approved plan on its own branch and opens a pull request. Bots stay off until you turn them on; follow them on the Mac board and on the phone.
- The limit ring follows one rule for Claude Code, Codex and Antigravity: it shows the fullest window of the pool in use, with a small label saying which, and fades when the reading is over three hours old. `notchling limits --raw` prints the readings as each tool reports them.
- Chat says when a session is waiting on a startup prompt and shows the command to attach to it.

### Fixed

- Codex turns can be interrupted again when Notchling's daemon was started in the background.
- A reply typed in Chat to a Codex session counts as sent only once Codex starts the turn; if Codex exits first, the reply waits with Codex's error so you can retry it. A session already open in another Codex app is refused.
- Claude Code limit switching moves to the account whose weekly limit resets soonest, and `notchling limits` no longer reports Claude Code accounts as belonging to another organization.
- A reply sent while Claude Code is busy shows once in Chat, not twice.

## [2.0.2] - 2026-11-28

### Added

- Cost Profile picks for the code and fix roles can route work to Antigravity or Codex, updating the generated Claude Code rule and `notchling delegate-models --for`.
- Keep Finished Sessions in Settings > Chat lets you keep finished sessions in Chat's Done list and the notch's Completed tab for 1, 7 or 30 days.
- Ended Claude Code sessions on this Mac can now be resumed as background sessions from Chat and with `notchling session resume`.

### Fixed

- A message sent from Chat to a background session no longer waits forever under "Claude is replying" after the session has finished its turn.

## [2.0.1] - 2026-11-27

### Fixed

- The 2.0.0 release was built but never published, because its upload step failed. 2.0.1 is the same app, published.

## [2.0.0] - 2026-11-27

Notchling 2.0 is a new app, written in Rust, and it replaces the Swift app, which is retired. It is for Macs with Apple silicon, and it is ad hoc signed, not notarized (macOS asks you to allow it once). The big new thing is the Cluster: your own Macs and Linux machines join one cluster, and you see and answer their sessions from one place.

- Cluster: your machines join one cluster over Tailscale, and sessions on other machines show in Chat with their replies, answers and prompts.
- Add Machine over SSH installs Notchling on a Mac or Linux machine and joins it; Machines still runs your overnight workers.
- Ask: an agent can put a question to you with `notchling ask`, and your answer goes straight back to it.
- The Inbox: a bell in Chat collects what needs you, from every machine, and answering anywhere answers once.
- Standby snapshots keep a copy of your sessions on another Mac. Moving the primary to it (Move to <machine> Now) is built and stays off until the resume proof is recorded; failover is by hand.
- The Secret Vault reaches your Workers: jobs there use the secrets you allow, and only the Mac that holds the vault hands them out.
- Git branches in Chat's Details Panel: every worktree of the repository, with a Branches panel for what is working, not merged or merged.
- Chat: long sessions with pictures read fully again, and messages you send are kept and go in as soon as the session can take them.

### Added

- Search covers everything on disk: sessions and saved pages, not only the last 14 days. Settings > Search sets how far back sessions are indexed (14 days, 30 days or everything), which kinds of results show and in what order.
- Search filters: type `tool:`, `project:`, `account:`, `owner:`, `section:` or `state:` with a value, or a day or month, and the results narrow. Tab completes the value.
- Search filter chips for projects: two projects with the same folder name show their parent folder, and `project:b/app` picks one.
- Semantic Search, off by default (Settings > Search): finds sessions and pages by meaning as well as by words, with models you download on your click and keep on this Mac. Hits found only by meaning are tagged Related. Indexing runs in the background at half the CPU on power and a quarter on battery, and pauses on Low Power Mode or a hot Mac.
- Agents can search too: `notchling search`, `notchling facets` and `notchling semantic` read what the agent's own organization has from the last 14 days, with emails and tokens masked. An agent that wants a model asks for it on a card; nothing downloads without your yes.
- Clickable buttons show the pointing hand, and a disabled one keeps the arrow.
- Organizations: Settings > Organizations groups your accounts, machines and secrets. Everything starts in Personal.
- Models & Costs: one table of which model and effort each kind of work gets, with Set Up for Claude Code, Codex and Antigravity (a plan first, a backup of every file it changes, and Undo).
- `notchling models` and Refresh Models read each tool's current models, efforts and prices.
- Claude in Chrome is supported, and `/chrome` works from Chat.
- Antigravity's app sessions show in Chat, and Settings > Agents has a tab for each tool.
- Add Machine > From Tailscale… lists the machines on your tailnet, and a machine can have several addresses.
- Show in Dock (Settings) keeps the Notchling icon in the Dock; it is on by default.
- Phone chat: a reply of up to 100,000 characters reaches the phone whole, and a longer one is cut with a note instead of dropped. The phone replies with a picture from the picture viewer, and a marked-up picture is shrunk to fit the upload limit. On Android the page slides up with the keyboard.
- After an update, the phone fetches again the chats it had cut before.
- Tool versions, read only: Settings > Agents shows where the Mac's Claude Code was found, its version and how it was installed, and each worker's version against the Mac's. Machines gets a Tool Versions row on every card (same, behind, ahead, or not installed) and says when Notchling isn't running. Nothing is installed or changed on a worker.
- Tool versions, checked: a new Claude Code, Codex or Antigravity version on the Mac is checked by itself with files and flags (its version, `claude doctor`, Codex's flags and a count of transcript lines the readers can't place). The result says Partly Checked and what was not checked; workers compare with the last version that passed, and a failed version raises a notice in the inbox. Settings > Agents shows the newest version out, Update (with the Install switch on), Check Again, the soak line and Go Back to the previous checked version.
- Tool versions, workers stay: Machines gets a Self-Update Off step for each tool a worker has. One click, after a plan that shows the exact lines, turns off Claude Code's and Codex's own updating on that worker (a backup is kept beside the file, and the Mac's own settings are never written); Self-Update On takes back only what Notchling set, and the Remove alert says what is still off. The sd service files carry the same line. A worker running another version than the Mac's checked one raises a notice in the inbox and shows "Drifted" with both versions on its Tool Versions row; nothing is moved by it.
- Cluster: your own machines can join one cluster over Tailscale (Chat's footer, Cluster). Create it on one Mac, copy a join token, paste it on another machine and Allow it in the Inbox; every link is encrypted and pinned to the machine's certificate. The sheet shows each machine's role (Primary, Standby, Worker), whether it is online, its versions and load, with Can Be Master, Acting and Remove in a row's menu. Machines can add a machine as a node.
- Sessions on other machines show in Chat's sidebar with the machine's name, open with their transcript, and take your replies, answers and permission decisions; they show on the phone with the machine's name too. A machine that is offline dims its sessions and says so in the reply box.
- Run On in New Session starts a Claude Code session or a shell job on a Worker. Use a folder there, or send this repository (its unpushed commits go by git, in a branch on the Worker), and bring the work back later from the row's menu (Bring Back Branch) as a branch that is never merged for you. A shell job on a Worker shows in Chat while it runs, with its log and Stop. Codex, Antigravity and secrets on another machine come in a later version. With Allow Acting off, Stop on a Worker's shell job and Run On are refused too.
- `notchling delegate --machine <name>` hands a job to another machine's Antigravity and waits for its result.
- Automatic Failover isn't offered in v1: failover is manual. Settings > Cluster, on a Mac in a cluster, shows the Automatic Failover row saying "Not available yet" and pointing to Move to <name> Now in the cluster view and the phone's Machines popup, with no choice to make. A Standby never takes over by itself and the primary never pauses sessions ahead of a deadline. See [docs/cluster-failover.md](docs/cluster-failover.md).
- The fence hook: Install Hook also adds a hook before every tool call (`notchling hook --fence`). The daemon now writes the fence file it reads (`cluster/fence.json`), so a session that moved to another machine is denied its next tool call on the old one ("This session continues on m1"), and a Codex turn on it is interrupted. Outside a cluster the hook always lets the call through. The pause before a failover deadline isn't built yet.
- Move the primary when it can't be reached: with m5 gone, the phone's Machines popup ("Choose a Machine") and the app's Move to <name> Now on a Standby's row promote that Standby from its last set. If another machine still reaches m5 nothing moves; if none does, you confirm the risk first (Move Anyway). It is a move you start; failover itself isn't acting yet, and a move that would resume sessions is refused until the resume proof is recorded.
- Take Back and side copies: when the old primary comes back it steps down and offers Take Back or Keep m1 in its inbox; its next tool call in a moved session is denied. Work it did after the snapshot stays on it as a side copy, listed in the cluster view (Open, Hide) and never deleted or merged. A session waiting for a newer copy, with Continue From This Copy, is built but nothing raises it yet.
- Install Hook for a headless Standby: from the primary's cluster view, a node's menu now has Install Hook, which shows what will change on that machine first and installs only after you confirm, and only if that machine's Install switch is on (Turn Install On is in the same menu).
- Standby snapshots: the primary of a cluster now sends a set, a copy of its Claude Code and Codex sessions, to each Can Be Master machine at every turn end. A set holds their transcripts and session files, the inbox, the paired phones and saved pages, never your code. A machine gets sets only once it is ready: disk encryption on, the same home folder and user, enough free space, and the same Claude Code and Codex versions. The cluster view shows whether each one is ready, the age and size of its last set, and when it is behind. To leave a session out, check Keep on <machine> in its right-click menu.
- Move to <machine> Now, in a ready Standby's menu, hands the primary over to it. Sessions whose code is committed and pushed continue there; the rest keep running where they are. The sheet shows each step. It stays off until the resume proof is recorded.
- Phone continuity: when your Mac can't be reached, the phone connects on the LAN to another Can Be Master machine of its cluster, but only to the certificate your Mac listed. That machine passes your messages, answers and new sessions on to the primary. If the primary can't be reached either, it holds them and sends each one once when the primary is back. Held commands show on the phone with Cancel, and one held for over an hour asks "Still send?".
- Cluster secrets: a job on a Worker can use the vault's secrets you attach to it, or ask for one by name. Each machine has its own list of allowed names (empty by default) and an Any Secret switch (off by default), set from Secrets… on its row in the cluster sheet. Only the Mac whose Keychain holds the vault hands a secret out, and only while it is the primary. If another machine is primary, a dispatch that needs a secret is refused and says which machine holds the vault, so dispatch it again once that machine is primary. An entry marked Ask me first still waits for an Allow on the Mac or the phone. The value reaches the Worker as a private file that expires after 12 hours at the latest. It is deleted when a shell job ends. A value that arrives before its job starts waits up to 8.5 minutes. A Worker that is cut off from the cluster keeps the file until it expires. Notchling hides every value that is live on the Worker in a job's output, in what other machines read of it and in a delegate job's reply, but not everywhere: unusual encodings of a value, a repository change a job returns, and a Claude job's output just after a restart are not fully covered. Jobs on a Worker run as the same user, so one job can read another job's secret file. Notchling stops the value coming back to another machine, it does not stop that read. No screen sends a secret list with a dispatch yet: today the feature is reached through `notchling secret` inside a shell job on a Worker, or through the local API. Claude and Antigravity jobs on a Worker can't use secrets yet.
- Machines: the Cluster sheet is now the Machines sheet (Chat's footer, Machines). The cluster is its own section at the top; every machine saved in Machines that isn't in the cluster is listed under Not in the Cluster with its address, system, whether the last check reached it and when, a Check button, Join Cluster… and a menu with Remove from Machines…. Add Machine… at the bottom checks a machine over SSH and only saves it to Machines: nothing is installed on it and it doesn't join the cluster until you choose Join Cluster… on it. A member's menu has Leave Cluster….
- Add Machine over SSH: the Cluster sheet's Add Machine takes `user@host`, checks the machine and shows a plan (Worker user, Stays Awake, Git, Tailscale, Notchling installed, the service, Reaches the Primary, Joined), each step with its commands shown first. Install and Join runs it over ssh and the machine joins the cluster with no Add click: Notchling makes a one-use invite for that machine alone, which lasts 10 minutes, and the Inbox says it joined. A Mac runs the headless daemon as a system service as your user, with no app, so it stays online with nobody logged in; a Linux machine runs a user service with linger on, and Tailscale can be installed and signed in from the plan. Can Be Master is on for an added Mac only with FileVault on and the same user and home as the primary, and Acting is on by default as a visible choice. Join Cluster on a machine already in Machines, such as an overnight worker, checks and runs the node steps only and doesn't touch the worker. The Cluster sheet lists the machines in Machines that haven't joined under Not in the Cluster. When this Mac's build differs from a machine's, Update N Machines updates them one at a time (a machine running a shell job asks first). The app gets the Linux build from the release and checks it against the release's `manifest.json` (SHA-256) before it installs it; `tools/build-node.sh` is for development builds. Taking a machine out is by hand: see docs/notes/cluster.md.
- Cluster inbox: items from every machine (a secret approval on a Worker, a sign-in notice) show in one list on the primary and on every Standby, and answering one anywhere answers it once. The vault list of another machine shows as a Vault on Another Machine tab in the Secret Vault.
- Cluster logins: Workers report whether Codex and Antigravity are signed in, shown in each node row (Signed In, Signed Out, Not Installed), and a signed-out tool is refused at dispatch with a notice that says what to run on that machine. Nothing in the cluster renews a login. Sending Claude Code's long-lived login to Workers is built but switched off in this version.
- A notifications inbox: a bell in Chat (and a badge in the open notch) collects what needs you, such as a vault approval, a secret an agent asked for, or a limit notice. Answer from Chat or from the phone, and get a system notification when something new arrives.
- Agents can ask you a question with `notchling ask`. It shows as a card under its session in Chat, in the notch and in the Inbox, also on the phone, naming the agent and its branch, and your answer goes straight back to the agent that asked.
- The Details Panel's Git section now shows every worktree of the session's repository, one line each: its branch, how big its work is, and a dot where a session or subagent is working. A last row, "main and 39 branches", opens a new read-only Branches panel with Working, Not Merged and Merged tabs, a filter, and Changes, Open Session and Show in Finder on each row. Every number is against the branch's nearest base, so a lane is shown against the branch it was cut from, not against the whole history of `main`, and Changes opens against that base too. Nothing fetches: remote branches are as fresh as the last fetch, and the panel says when that was.
- Messages you send to a session are saved first and go in as soon as the session can take them, even mid-turn, in order. One waiting in the session's own queue shows as Queued in the session until the model reads it. A message that may already be in the session asks before sending again. Anything shown as Queued just before this update may need sending again.

### Fixed

- A session that can't wake (its conversation is open in another terminal or in Claude Desktop) now says so in Chat, with Claude Code's reason, and the message is tried again.
- Sessions that exited are kept for 24 hours across a restart of the daemon. A finished job no longer hides a later exit. A session that ends while the daemon is down is not recorded.
- Codex's own failure reason, such as a usage limit, is no longer replaced by a later "Error: turn failed" line. A Codex installed under nvm is found.
- A long reply from Claude Code (over 100 KB, and over 1 MB) shows in Chat and on the phone instead of being dropped or filling memory. An escaped or duplicate `type` on a line over 100 KB is still skipped.
- Search: turning sessions or pages off and on quickly no longer leaves them empty, a failed clear is tried again, and an agent can no longer confirm a guessed email by filtering on it.
- The cluster sheet showed Antigravity as Not Installed on a machine that has it, because the version check only read the old `agy 1.4.2` form and agy 1.5.9 prints just `1.5.9`. It also showed Claude Code as Unknown on a machine where you are signed in; it now says Signed In when that machine has its own Claude Code login, and shows the cluster's Worker Login (On or Off) apart from it on machines that run jobs.
- Clicking an `.html` file in Chat (a link or path in a message, or a new file in the Details Panel's Git section) now shows it as a page, with scripts off, instead of its source. The header's Page and Source buttons switch between them, and a changed file's diff still opens first, with the page one click away.
- The Artifact pages library saves again. Since the Rust app replaced the Swift one, published pages were no longer copied to `~/Library/Application Support/Notchling/pages`, reads of a saved link no longer came from the local copy, and a failed read no longer pointed at it. `notchling hook` now handles the Artifact tool's events itself, with or without the app running.
- A `!` command that waits (a login that prints a link and waits for the browser) showed no output in Chat until it ended, because Claude Code writes the output to the transcript only then. For a background job, Chat now shows what the command has printed under its row while it runs, with links you can click, and the transcript's output replaces it when the command ends.
- A background shell stopped with `TaskStop` or `KillShell` now shows as Stopped in Chat's Details Panel instead of being counted as still running.
- Stop on a background shell (a pipeline such as `( tail -f log & wait ) | grep -m1 done` included) ended nothing and said "Couldn't stop everything" for Claude Code sessions that run as `claude bg-spare` or on a Mac outside UTC: Notchling didn't recognise the session's process, so it treated the shell as an orphan whose parent was alive and left it alone. It now finds the session's process by its title and by the UTC start time Claude Code records, and Stop ends every process of the shell.
- Chat showed almost nothing of a long session that had read pictures (a Read of a .jpg writes megabytes of base64 into the transcript, which filled the part Chat reads). Pictures no longer count toward what is read, so the conversation before them is back, the Read steps finish instead of showing as running, and the notch and Search read around them too.
- A reply you sent from Chat that Claude Code had already taken no longer stays shown as Sending, Queued or Needs You. Notchling now finds the take when the transcript is full of pictures or big tool results, when the text starts with a tag or is a long paste, and when the session was continued in another folder or by `/clear`.
- The Codex tab in Accounts now shows what is left, as ChatGPT's usage page does: a 5-hour limit that is used up reads "0% left" and a week that is a third used reads "67% left", where the card used to say "100%" and "33%". The bar drains as you use it and turns red when little is left. Claude Code, Claude Desktop and Antigravity still show the share used. When ChatGPT has refused Codex because the workspace is out of credits, the card now says so under the bars, and shows a credit balance when the account has one.
- Codex sessions you started yourself no longer drop out of Chat, the notch and the phone's list when many sessions made by `notchling delegate` are newer than them. Jobs handed to Codex are no longer counted against the 30 rows shown.
- Chat's Details Panel showed a background agent as Completed after Claude sent it a follow-up message to bring it back, so a job with an agent at work listed none running. It now shows Running until the agent reports again. A command that Claude Code moved to the background after its timeout is now listed under Shells too.
- Keep Mac Awake works in the new app again: the Mac stays awake while agents work, or always, as you chose, and the menu bar choices are saved.
- Keep Mac Awake now matches the old app: the Mac is held awake only while Notchling is open, the menu bar cup is filled only while it is really held, and "Continue agents after sleep" works again, telling background agents whose reply the sleep cut off to carry on.
- Refresh in Accounts now fixes "Couldn't read limits. Its login has expired" on a Claude Code account in a lane or the main login. When no Claude Code session is running there, Refresh asks Claude Code itself to renew the login (`claude auth status`, no prompt and no model use), shows "Renewing login…" on the card, then reads the limits again. If Claude Code can't renew it, the card says to sign in again from the ⋯ menu. A cost of zero no longer reads "$-0.00".
- A background session whose terminal box held leftover text could no longer be replied to from Chat. A message Notchling typed earlier and didn't send is now cleared before the next one goes in. Any other text in the box is shown above the reply box with a Clear Box and Send button, so you can always send.

## [1.2.0] - 2026-11-07

What each new feature is for and how to use it: [docs/features.md](docs/features.md).

### Added

- Codex and Antigravity CLI sessions in Chat and in the notch, beside Claude Code's. Read them (commands, edits as diffs) and continue them: Codex turns run with `codex exec` in the workspace-write sandbox, and Antigravity CLI runs over `agy acp` with live turns, Stop, permission cards and a model, thinking and mode picker. New Session starts either kind on any of their accounts.
- Second Opinion: ask Codex or Antigravity CLI to review an edit or a reply from Chat, with the tool, model and effort you pick. The review shows under the message and is kept across launches.
- `Notchling --delegate <codex|agy> -- <prompt>` lets one agent hand a job to another tool (an image, a second model's review) and wait for the result. Generated images are copied to `--out`. The `notchling-delegate` skill teaches the agents to use it.
- Secret Vault (key button in Chat's sidebar): tokens and passwords agents use without seeing them. `Notchling --secret <name> -- <command>` passes the value in the environment and hides it in the output. Optional approval before each use, expiry reminders, and `--secret-request` for an agent to ask for a missing one.
- ⌘⇧P also searches conversations: Claude Code transcripts in every lane, Codex sessions and Antigravity titles from the last 14 days. Return opens the session in Chat.
- The phone app (Agent Console) is built into Notchling: pair a phone from the Phone button in Chat's header to read and reply to Claude Code, Codex and Antigravity sessions, answer prompts and send photos. Existing pairings and tunnel settings carry over.
- Machines (Chat sidebar): turn other Macs and Linux servers into workers that pick up GitHub issues and work on them with Claude Code overnight, then review what they left in the morning (branches to merge, questions, jobs to retry). Each setup step has a read-only Check and a Set up that runs only on a click, after showing its commands. Secrets reach the machine only over ssh's standard input, and Replace key… rotates a deploy key.
- In Chat: the session's context and account limits in the header; model and effort pickers; Stop (or Esc) to stop a turn; Edit to take a queued message back; menu commands (`/plugin`, `/mcp`…) in a terminal sheet; `!` shell commands; paths that open in Finder or in a file panel with a viewer for each type; Run on shell code blocks; pretty JSON; image and video previews; subagents and background shells (with live output and Stop) in the Details panel; a git section; and a ? button that names every part on screen.
- Codex CLI accounts: save each ChatGPT login, switch without signing in again, see Codex limits, and get notified (or switched) near the limit. Antigravity limit alerts too.
- Token cost counts Codex and Antigravity CLI use as channels beside Claude Code and Desktop.
- Search Artifacts from anywhere with ⌘⇧P (or menu bar > Search Artifacts…): a Spotlight-style box near the top of the screen. Type to filter by title, project, account or a pasted link; ↑↓ to pick, Return opens the page beside the chat, ⌘Return opens it on claude.ai, ⌘C copies its link, Esc closes.
- Move Only This Session To (the account menu in a background session's header): moves one session to another account without touching the rest. It stops the session and resumes the same conversation in the background on that account (a free account gets a lane), keeping its name, model and permission mode. The first reply there re-reads the whole conversation, since the prompt cache stays with the old account.
- Right-click a session in Chat's sidebar to Hide it, or Remove a background session (stops it and deletes it with `claude rm`, after asking).
- Chat stays on the newest message while a step or reply grows (it stopped following before), until you scroll up; scrolling up while a session works no longer snaps back, and the Latest button shows at once. Chat reopens on the same session after Notchling relaunches (an update), if it was open.
- Chat's conversation and reply box use the full window width, and replies no longer have an avatar on the left. Your short messages are bubbles the size of their text.
- After a turn ends, Chat no longer shows "Thinking…" while only a background command is still running; it says that instead.
- Chat's working row shows the time since your prompt and the tokens written, like Claude Code (47s · ↓ 2.3k tokens). Drop files or images (a screenshot's thumbnail, Photos, a browser) anywhere on a background session's conversation to add their paths to the reply; images and temporary files are kept in ~/Library/Application Support/Notchling/drops for a week, so the path still works.
- Chat starts background sessions on any account: the + beside Sessions (pick an account, then a project: the folders your sessions work in, or Add Project Folder…), or New Background Session Here in a session's account menu. A free account gets a lane; the new session opens in Chat, idle until you type.
- Chat shows each session's Claude account: in the header always, and in the sidebar while lanes are in use. Click it to switch that session's lane (or the main login) to a free saved account, or to open a new terminal session on another account. A usage-limit switch shows in the sessions it moved. Background sessions in a lane show (and take replies) too.
- Chat shows what an agent did, not just what it said: tool steps folded into one summary line (open it for each command and its output, file edits as a diff, errors in red), thinking, the task list pinned on top with progress, a footer per turn with time and model, day separators, Copy on messages and code, and a Latest button when you scroll up. A side panel (the sidebar button) shows the session's branch, model, tokens, tasks and changed files.
- Chat renders markdown: headings, lists, quotes, code blocks with Copy, and tables, including ones pasted without the `|---|` row. Links are clickable; an artifact link with a saved copy opens in a panel beside the chat (drag its edge to resize, Esc to close), so it works from any account. Text selects like any Mac text, across paragraphs and lists.
- While a Notchling window is open (Chat, Artifacts, Accounts), the app shows in the Dock and in ⌘Tab, so you can switch away and back. Clicking the Dock icon brings the window back, even when minimized.
- A Chat window (menu bar > Chat…): every Claude Code session in a sidebar, its whole conversation, and a reply box for background sessions, with slash command completion, the suggested reply, and question and permission cards. Terminal sessions are read-only there, with a button to open their terminal. Replies are typed in locally with `claude attach`, as from the notch; nothing listens on a port.
- Claude Code can find a saved Artifact by link, id or title: `Notchling --page <link | id | words>`, `Notchling --pages`, and a `notchling-pages` skill that Notchling installs with the Artifacts hook.
- Search in the Artifacts window matches artifact ids and links.
- Keep Local Copies of Artifacts, on by default: every Artifact Claude Code publishes is also saved under `~/Library/Application Support/Notchling/pages`, so it stays readable after you switch accounts (claude.ai shows a page only to the account that published it).
- Lanes (menu bar > Claude Code > Lanes): run Claude Code on several accounts at once. A lane is a config folder of its own (~/.claude-lanes/<name>) on another account, for terminal and background sessions alike; settings, hooks, skills, plugins and history stay shared. New Lane starts one on a free account in a folder you pick, Switch To moves a lane to another account mid-session, and each lane switches on its own when its account nears the limit. An account runs in one place at a time; `/status` in a lane names the lane's account.
- Claude Code can update an Artifact another saved account published, without switching: Notchling publishes it with the owning account's saved login, and the page stays that account's. It refuses when the page changed on claude.ai since the last publish from this Mac, unless the publish says `force`.
- An Artifact read in Claude Code of a page Notchling keeps is answered from the local copy, so it works from any account and never waits on claude.ai or auto mode's check. Pages it doesn't keep are read from claude.ai as before.
- An Artifacts window: search and filter every saved page by account, read it in place, and see which account owns its claude.ai link. The Artifacts menu lists the newest 12; each opens beside the chat.
- Continue Agents After Sleep, on by default: when the Mac wakes, background agents whose reply was cut off by sleep are told to continue.
- When the Account in Use Nears Its Limit: warns at 90% and 100%, and switches to the saved account with the most room at a point you set (80–99%, default 95%). After a switch, background agents stopped on the limit are restarted and told to continue.
- Limit alerts show a Notchling banner with the app icon when macOS doesn't allow the app's notifications.
- Reads the usage endpoint's `limits` list, so per-model limits and new kinds of limit show up by themselves.

### Changed

- Accounts without a 5-hour window, such as Max 20x since October 2026, show and watch only their weekly limit.
- The menu bar keeps only the account in use, Open Chat, Keep Mac Awake, Settings… and Quit. Accounts, lanes, limits, token cost, Artifacts, Machines and the other settings are in Chat (the sidebar's bottom bar and its Settings sheet), so menu paths named above now start there.
- Closing a lane keeps the copies it had set aside (`.lane-old-*`) in `~/.claude-lanes/.kept` instead of deleting them.
- Login files Notchling writes (Codex `auth.json`, the Antigravity token, a lane's `.claude.json`, `vault.json`) are readable only by you from the moment they're created.

### Fixed

- Removing an account while its limits were still loading brought it back, with its saved login gone (#7).
- A reply containing an end-of-paste escape sequence could be typed into a session as keystrokes.
- An Antigravity session whose load failed could leave a reply stuck on "sending" and never retry.
- Remove or Always Allow in the Secret Vault could empty the vault list if `vault.json` was briefly unreadable.
- New Session and Move could hang on the first background session in a new lane.
- Chat shows slash commands and what they printed (/cost, /context, /model…); Claude Code 2.1.31x logs them in a new place, so they were missing. After /clear, Chat moves to the cleared session right away instead of showing the old conversation until the job caught up.

## [1.1.0] - 2026-10-27

First public release.

### Added

- Agents in the notch, in Input, Working and Done tabs, with peeks when an agent finishes or needs you.
- Keeping the Mac awake: Off, Always On, or While Agents Are Working.
- Replies to background agents, and answers to questions and permission prompts from the notch.
- Account switching for Claude Code, Claude Desktop and Antigravity, with each account's limits.
- Claude Token Cost: today's cost in the menu, and a window with cost at API prices by day, channel, account, model and project.
- The web-swinging pet, which sits on the frontmost window's title bar when no agent is working.
- Open source under the MIT License, with a contributing guide, code of conduct and security policy.

### Fixed

- The menu bar menu no longer lags or skips items when moving between them.

[Unreleased]: https://github.com/dtthaison/notchling/compare/v2.10.0...HEAD
[2.10.0]: https://github.com/dtthaison/notchling/compare/v2.9.0...v2.10.0
[2.9.0]: https://github.com/dtthaison/notchling/compare/v2.8.0...v2.9.0
[2.8.0]: https://github.com/dtthaison/notchling/compare/v2.7.0...v2.8.0
[2.7.0]: https://github.com/dtthaison/notchling/compare/v2.6.0...v2.7.0
[2.6.0]: https://github.com/dtthaison/notchling/compare/v2.5.0...v2.6.0
[2.5.0]: https://github.com/dtthaison/notchling/compare/v2.4.0...v2.5.0
[2.4.0]: https://github.com/dtthaison/notchling/compare/v2.3.0...v2.4.0
[2.3.0]: https://github.com/dtthaison/notchling/compare/v2.2.1...v2.3.0
[2.2.1]: https://github.com/dtthaison/notchling/compare/v2.2.0...v2.2.1
[2.2.0]: https://github.com/dtthaison/notchling/compare/v2.1.0...v2.2.0
[2.1.0]: https://github.com/dtthaison/notchling/compare/v2.0.2...v2.1.0
[2.0.2]: https://github.com/dtthaison/notchling/compare/v2.0.1...v2.0.2
[2.0.1]: https://github.com/dtthaison/notchling/compare/v2.0.0...v2.0.1
[2.0.0]: https://github.com/dtthaison/notchling/compare/v1.2.0...v2.0.0
[1.2.0]: https://github.com/dtthaison/notchling/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/dtthaison/notchling/releases/tag/v1.1.0
