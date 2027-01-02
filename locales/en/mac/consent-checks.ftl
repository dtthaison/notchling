### The Inbox card that asks you to approve a project's check set on this Mac.
### The maintainer reviews every change to this file, in every language.

# What the request does: approve one check set so agents may run it. $set is the set's name, like fast; $project is the project folder; $steps lists every step as "id: command", separated by semicolons; $hash is the full SHA-256 the approval is bound to.
consent-checks-approve = Approve the { $set } check set of { $project } on this Mac. Steps: { $steps }. Approval holds only for SHA-256 { $hash }; any change to the files below needs a new one.
# What the set may reach, shown after consent-checks-approve. $network is consent-checks-network-on or consent-checks-network-off; $writes lists the folders the steps may write, or consent-checks-none; $env lists the environment variables passed to the steps, or consent-checks-none; $files lists every file hashed, a script followed by its SHA-256.
consent-checks-scope = Network: { $network }. May write: { $writes }. Environment passed: { $env }. Files hashed: { $files }.
# Shown after consent-checks-scope when the set names CI checks for Delivery. $ci lists them by role, like "pr: guard, rust-test; train: rust-clippy"; pr is a pull request, train a train batch, repro a bug repro.
consent-checks-ci = CI checks named for Delivery: { $ci }. Once approved, Delivery adds the pr and train ones to the checks it requires.
# Shown after "Network:" when the set may use the network.
consent-checks-network-on = allowed
# Shown after "Network:" when the set runs with no network.
consent-checks-network-off = blocked
# Shown after "Network:" when the set may reach only servers on this Mac (localhost). A local proxy or tunnel can still forward further.
consent-checks-network-loopback = this Mac only (localhost)
# Shown after "May write:" or "Environment passed:" when the list is empty.
consent-checks-none = none
# Shown instead of the request when it is too long to show in full, so nothing that runs is hidden.
consent-checks-unshown = This request is too long to show in full here. Deny it, and approve the set in Settings > Checks, where every step is listed.
# One line of the Set up checks card: write a new .notchling/checks.json before approving its sets. $project is the project folder; $file is .notchling/checks.json; $hash is the full SHA-256 of the exact bytes written.
consent-checks-setup-write = Write { $file } in { $project }. SHA-256 { $hash }.
# One line of the Set up checks card: the command that runs a package.json script, like "npm run lint". Shown above consent-checks-setup-script-runs.
consent-checks-setup-script = { $command }
# Shown on the line below consent-checks-setup-script: what package.json runs for that script. $runs is the script text, like "eslint .".
consent-checks-setup-script-runs = { $runs }
# Appended after a cut script text on the Set up checks card. $count is how many characters were left out.
consent-checks-setup-script-more = { $count ->
    [one] and one more character
   *[other] and { $count } more characters
}
# One line of the Set up checks card, shown when a package script is missing, too large to read, or runs commands outside the known read-only check tools.
consent-checks-setup-script-unshown = A package script may run more than is shown.
# One line of the Set up checks card: turn on Gate on Stop. $project is the project folder; $set is the set the gate runs, like fast; $retries is how many times Claude Code is sent back before the gate gives up.
consent-checks-setup-gate = Turn on Gate on Stop for { $project }: the { $set } set runs each time Claude Code stops, with { $retries } retries.
# One line of the Set up checks card: turn on check-failure feedback for tools that have no Stop hook. $project is the project folder; $tools lists the tools, like codex, antigravity.
consent-checks-setup-feedback = Turn on check-failure replies for { $tools } in { $project }, so a turn ending with failing checks receives the failure.
# One line of the Set up checks card, shown when Claude Code's Stop hook is missing from its settings.
consent-checks-setup-hook = Install Claude Code's Stop hook, keeping your other hooks and a backup of settings.json.
# One line of the Set up checks card, shown when writing a new .notchling/checks.json: git worktrees only run the gate once that file is committed.
consent-checks-setup-worktrees = Commit .notchling/checks.json before using git worktrees; until then, checks do not run in worktrees.
# The card that asks you to take back what setting up checks did. $project is the project folder. The lines after it say what goes back and what stays.
consent-checks-undo = Undo the setup of checks in { $project }.
# One line of the card that undoes a setup: one thing that goes back or stays. $line is the whole sentence, written by Notchling.
consent-checks-undo-line = { $line }
# The card that asks you to turn Gate on Stop off. $project is the project folder.
consent-checks-gate-off = Turn Gate on Stop off for { $project }. Claude Code then stops without the checks passing.
# One line of the card that asks you to change Gate on Stop's settings: the retries. $project is the project folder; $to and $from are how many times the agent is sent back before the gate gives up, after and before the change.
consent-checks-gate-set-retries = Gate on Stop for { $project }: send the agent back up to { $to } times instead of { $from } before giving up.
# One line of the card that asks you to change Gate on Stop's settings. $project is the project folder.
consent-checks-gate-set-timeout-pass = Gate on Stop for { $project }: when the checks run out of time, let the agent stop instead of sending it back.
# One line of the card that asks you to change Gate on Stop's settings. $project is the project folder.
consent-checks-gate-set-timeout-block = Gate on Stop for { $project }: when the checks run out of time, send the agent back instead of letting it stop.
# One line of the card that asks you to change Gate on Stop's settings. $project is the project folder; $tool is Codex or Antigravity.
consent-checks-gate-set-feedback-off = Gate on Stop for { $project }: a { $tool } turn that ends with failing checks no longer gets the failure as a reply.
# One line of the card that asks you to change Gate on Stop's settings. $project is the project folder; $tool is Codex or Antigravity.
consent-checks-gate-set-feedback-on = Gate on Stop for { $project }: a { $tool } turn that ends with failing checks gets the failure as a reply.
# One line of the card that asks you to change Gate on Stop's settings: warm start runs the fast set early once the agent is quiet after an edit. $project is the project folder.
consent-checks-gate-set-warm-off = Gate on Stop for { $project }: turn warm start off, so the checks start only when the agent stops.
# One line of the card that asks you to change Gate on Stop's settings: warm start runs the fast set early once the agent is quiet after an edit. $project is the project folder.
consent-checks-gate-set-warm-on = Gate on Stop for { $project }: turn warm start on, so the checks start once the agent is quiet after an edit.
# The card that asks you to pause Gate on Stop for one session. $session is the session's id; $project is the project folder. The pause holds until the session is resumed or Notchling restarts.
consent-checks-gate-pause = Pause Gate on Stop for session { $session } in { $project } until it is resumed or Notchling restarts. Its turns then end without the checks passing.
# The card that asks you to let Notchling count your repeated corrections in a project's chats. $project is the project folder; $cap is the most messages a model sorts in a day.
consent-checks-corrections-on = Count your repeated corrections in { $project }'s chats. Notchling reads what you typed to agents there, and the model of the read role sorts up to { $cap } of your messages a day. Pastes, code and anything that looks like a key are left out, and each message is cut to 300 characters. Only a short label of each mistake is kept; a mistake that keeps coming back offers to become a check.
# Shown on the corrections card after consent-checks-corrections-on: who reads the messages. $reader is the tool and model the read role picks now, like Codex (gpt-6.3-astra). The messages leave this Mac for that provider.
consent-checks-corrections-reader = Your messages are sent to { $reader } to be sorted.
# Shown on the corrections card instead of consent-checks-corrections-reader when the read role has no pick yet.
consent-checks-corrections-no-reader = No model is picked for the read role yet, so nothing is sent until one is.
# Shown on the corrections card: whose chats are not read. $tools lists the tools, like Antigravity, Notchling Agent.
consent-checks-corrections-not-read = Chats in { $tools } are not read.
# The card that asks you to write a project's walkthrough map, .notchling/features.json, where there is none yet. $project is the project folder; $count is how many features it lists; $features lists their short ids, separated by commas; $hash is the SHA-256 of the exact file written.
consent-checks-features-new = { $count ->
    [one] Write .notchling/features.json for { $project } with one feature to walk: { $features }. SHA-256 { $hash }.
   *[other] Write .notchling/features.json for { $project } with { $count } features to walk: { $features }. SHA-256 { $hash }.
}
# The card that asks you to replace a project's walkthrough map, .notchling/features.json. $project is the project folder; $count is how many features the new file lists; $features lists their short ids, separated by commas; $hash is the SHA-256 of the exact file written.
consent-checks-features-replace = { $count ->
    [one] Replace .notchling/features.json in { $project } with one feature to walk: { $features }. SHA-256 { $hash }.
   *[other] Replace .notchling/features.json in { $project } with { $count } features to walk: { $features }. SHA-256 { $hash }.
}
# A line on the walkthrough map card. $count is how many steps the map's journeys spell out in all.
consent-checks-features-steps = { $count ->
    [one] Its journeys spell out one step.
   *[other] Its journeys spell out { $count } steps.
}
# The error an agent gets when Notchling can't write the walkthrough map safely on this kind of computer. Notchling writes .notchling/features.json only where it can refuse links on the way.
consent-checks-features-unsupported = Writing .notchling/features.json is not supported on this system yet.
# A line on the walkthrough map card. $count is how many journeys the map lists; $journeys lists each one, built from consent-checks-features-journey and separated by semicolons.
consent-checks-features-journeys = { $count ->
    [one] The journey to walk: { $journeys }.
   *[other] The { $count } journeys to walk: { $journeys }.
}
# One journey in that list. $feature is the feature's short id; $title is the journey's title; $count is how many steps it spells out (0 when it lists none).
consent-checks-features-journey = { $count ->
    [one] { $feature }: { $title } (one step)
   *[other] { $feature }: { $title } ({ $count } steps)
}
# A line on the walkthrough map card when no journey spells out its steps yet.
consent-checks-features-no-steps = Its journeys spell out no steps yet.
# A line on the walkthrough map card. $count is how many test targets the map names; $targets lists each one's short id and web address, separated by commas. Walkthroughs only run against these test targets.
consent-checks-features-targets = { $count ->
    [one] It runs against one test target: { $targets }.
   *[other] It runs against { $count } test targets: { $targets }.
}
# The card that asks you to turn one of a project's five rules on. $rule is the rule's name, like Done Means Proven; $project is the project's name or folder.
consent-checks-rule-on = Turn the rule { $rule } on for { $project }.
# The card that asks you to turn one of a project's five rules off. $rule is the rule's name, like Done Means Proven; $project is the project's name or folder. Agents then work without that rule.
consent-checks-rule-off = Turn the rule { $rule } off for { $project }. Agents then work without it.
# A second line on the card that turns a rule on, when the project doesn't have the bot that rule needs. $bot is the bot's short name, like verifier; $project is the project's name or folder.
consent-checks-rule-adds-bot = The bot { $bot } will be added to { $project } for this rule.
# The card on which an agent asks to turn one of a project's lessons off. A lesson is a good practice, like Format (Rust), that a setup can add to the project. $lesson is its title; $project is the project's folder.
consent-checks-lesson-off = Turn the lesson { $lesson } off for { $project }. No setup offers it there until the lesson changes.
# The card on which an agent asks to take that back. $lesson is the lesson's title; $project is the project's folder.
consent-checks-lesson-on = Turn the lesson { $lesson } on again for { $project }. Setups may offer it then. Nothing starts now.
# The second line of both cards: why the lesson is worth it. $why is one sentence.
consent-checks-lesson-why = What it is for: { $why }
# A line on the card that turns a lesson off, when a builder has finished the lesson's upgrade job and no pull request is open yet.
consent-checks-lesson-ready = The finished work stays on its branch and isn't offered.
# That line when another finished upgrade job was built on top of this one, so its branch has this work too.
consent-checks-lesson-carried = The finished work stays on its branch. Another ready upgrade is built on it, so that one's pull request still carries it.
# Footer line on the setup card with parts explaining how ticked upgrade jobs run.
consent-checks-setup-jobs-note = Jobs run one at a time, each on top of the ready ones before it, so one branch holds them all. You are asked before a pull request opens. Nothing is merged.
# Line on the setup card with parts when git could not read the project, so the card leaves the upgrade jobs out.
consent-checks-setup-jobs-unread = The project's files couldn't be read, so this card offers no jobs. Run setup again to see them.
# Title of the checks part on the setup card with parts.
consent-checks-setup-part-checks = Check before done
# Short summary of the checks part on the setup card with parts when Gate on Stop will be turned on. $set is the gate set name, like fast; $network is consent-checks-network-on, consent-checks-network-off or consent-checks-network-loopback.
consent-checks-setup-part-checks-why = Each time an agent finishes, run { $set }. Network: { $network }.
# Added to the checks part summary when additional check sets are approved alongside the gate set. $sets lists them, each written as consent-checks-setup-part-checks-also-set.
consent-checks-setup-part-checks-also = Also approves: { $sets }.
# One extra set in consent-checks-setup-part-checks-also. $set is its name, like full; $network is consent-checks-network-on, consent-checks-network-off or consent-checks-network-loopback.
consent-checks-setup-part-checks-also-set = { $set } (network: { $network })
# Short summary of the checks part when Gate on Stop is already on and only check sets need approval. $sets lists the set names; $network is consent-checks-network-on, consent-checks-network-off or consent-checks-network-loopback.
consent-checks-setup-part-checks-approve = Approves { $sets }. Network: { $network }.
# Short summary of the checks part when only Claude Code's Stop hook needs to be installed.
consent-checks-setup-part-checks-hook = Installs Claude Code's Stop hook.
# Added to the checks part summary when the card writes a new .notchling/checks.json. $file is the relative path.
consent-checks-setup-part-checks-write = Writes { $file }.
# Size badge shown after a small job part's reason on the setup card with parts.
consent-checks-setup-part-size-s = Small job
# Size badge shown after a medium job part's reason on the setup card with parts.
consent-checks-setup-part-size-m = Medium job
# Size badge shown after a large job part's reason on the setup card with parts.
consent-checks-setup-part-size-l = Large job
# One plain line shown on the Mac card after applying a setup card part without extra detail. $title is the part title; $state is its localized state word.
consent-checks-setup-part-line = { $title }: { $state }
# One plain line shown on the Mac card after applying a setup card part with a reason or error. $title is the part title; $state is its localized state word; $detail is the reason or error.
consent-checks-setup-part-line-detail = { $title }: { $state } ({ $detail })
# State word for a setup card part that finished.
consent-checks-setup-part-state-done = done
# State word for a setup card part whose builder started.
consent-checks-setup-part-state-started = started
# State word for a setup card part waiting in the queue.
consent-checks-setup-part-state-queued = queued
# State word for a setup card checks part whose first run failed so the gate stays off.
consent-checks-setup-part-state-pending = pending
# State word for a setup card part that was skipped.
consent-checks-setup-part-state-skipped = skipped
# State word for a setup card part that failed.
consent-checks-setup-part-state-failed = failed
# Reason word when a setup card part changed after the card opened.
consent-checks-setup-part-reason-stale = changed
# Reason word when a setup card job is already running, waiting or done.
consent-checks-setup-part-reason-already-taken = already running, waiting or done
# Reason shown on the Mac card when the checks part's first run failed so the gate stays off. $step is the failing step name.
consent-checks-setup-part-reason-pending-gate = { $step } failed; the gate stays off until it passes
# Job part title when the job targets a specific stack. $title is the job title; $stack is the stack name.
consent-checks-setup-job-title-stack = { $title } ({ $stack })
# Stack names shown after upgrade job titles on the setup card with parts.
consent-checks-stack-rust = Rust
consent-checks-stack-typescript = TypeScript
consent-checks-stack-python = Python
consent-checks-stack-go = Go
consent-checks-stack-dart = Dart
consent-checks-stack-swift = Swift
consent-checks-stack-c = C
# Fallback reason for an upgrade job part on the setup card with parts. $item is the item name.
consent-checks-setup-job-why-default = Fills { $item } on its own branch.
# Reason for each upgrade job item on the setup card with parts.
consent-checks-setup-job-why-agent-index = Gives agents a short map of the project.
consent-checks-setup-job-why-ci-gate = Runs the full check set on pull requests.
consent-checks-setup-job-why-dead-code = It misleads agents.
consent-checks-setup-job-why-dependency-policy = Flags risky packages and licenses.
consent-checks-setup-job-why-file-size-limit = Keeps files small enough to read; big ones only shrink.
consent-checks-setup-job-why-format = Keeps diffs clean and consistent.
consent-checks-setup-job-why-fuzz = Finds crashes on unexpected inputs.
consent-checks-setup-job-why-golden = Catches unintended output changes.
consent-checks-setup-job-why-hermetic = Keeps CI builds tied to the lockfile.
consent-checks-setup-job-why-import-boundaries = Keeps modules from tangling.
consent-checks-setup-job-why-integration = Checks parts working together.
consent-checks-setup-job-why-lint = Catches common bugs before tests run.
consent-checks-setup-job-why-mutation = Checks whether tests catch real bugs.
consent-checks-setup-job-why-property = Checks parsers against generated inputs.
consent-checks-setup-job-why-race = Finds data races in tests.
consent-checks-setup-job-why-rules = Writes the project's rules for agents.
consent-checks-setup-job-why-rules-evaluated = Checks whether an agent rule holds.
consent-checks-setup-job-why-sanitizers = Catches memory bugs in C and C++.
consent-checks-setup-job-why-strict-concurrency = Checks Swift data races at compile time.
consent-checks-setup-job-why-test-time-limit = Ends a hung test instead of waiting on it.
consent-checks-setup-job-why-toolchain-pin = Pins the compiler version CI expects.
consent-checks-setup-job-why-types = Catches type mistakes earlier.
# Title overrides for upgrade job parts on the setup card with parts.
consent-checks-setup-job-title-dead-code = Find unused code
