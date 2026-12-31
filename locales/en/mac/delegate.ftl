# Printed after a delegated job is retried. The account is an opaque identifier.
delegate-quota-retried = Retried once on account { $account } after hitting a quota limit.

# Appended to the quota error when no eligible account has room. The list contains opaque account identifiers.
delegate-quota-tried = Tried accounts { $accounts }.

# Printed after a delegated job picked up its own conversation on another account after a quota limit. The account is an opaque identifier.
delegate-quota-resumed = Continued the same conversation on account { $account } after hitting a quota limit.

# Sent to a delegated job whose connection dropped, when it continues in the same conversation.
delegate-continue-network = The network dropped and cut off your last turn. Continue the same task from where you stopped. Do not start over and do not redo finished steps; check the folder for what is already done.

# Sent to a delegated job that hit a quota limit and continues in its own conversation on another account.
delegate-continue-resume = Your last turn stopped because the account hit a usage limit, and this is another account. Continue the same task from where you stopped. Do not start over and do not redo finished steps; check the folder for what is already done.

# Added after the original task when a delegated job that hit a quota limit starts again on another account because its conversation could not be continued.
delegate-continue-restart = An earlier run of this task stopped at a usage limit before it finished. Its work is in the folder: look at git status and git diff first, keep what is there, and finish only what is missing.

# Added to the restart text with the end of what the earlier run said. The text is the earlier run's reply, shortened.
delegate-continue-said = What the earlier run said last: { $text }

# Added after the first prompt of a session when you hand its work to a new session on another tool. Notchling writes it, not a model.
delegate-continue-handoff = This task was started in an earlier session, and you are taking it over. Its work is in the folder: look at git status and git diff first, keep what is there, and finish only what is missing.

# Returned to a local API client when its quota report has invalid fields.
delegate-quota-invalid = The delegate quota report is invalid.

# Printed in the result of a delegated job that ended on its own after Notchling asked it to wrap up before its time limit. The reply that follows it is the job's handoff.
delegate-wrapped-up = It ended near its deadline; the reply below is its handoff.

# Printed in the result of a delegated job that has a session: the command that sends it more text. { $command } is a command, keep it as it is.
delegate-followup = Follow up with: { $command }

# Printed on stderr when a delegated job was given a task map. { $path } is the file the map was saved to.
delegate-map-saved = Task map saved to { $path }.

# Name of Codex in the delegation messages.
delegate-tool-codex = { -brand-codex }

# Name of Antigravity in the delegation messages.
delegate-tool-agy = { -brand-antigravity }

# Name of Claude in the delegation messages.
delegate-tool-claude = { -brand-claude }

# Refusal of a delegated job when the user turned the tool off. { $tool } is the tool's name.
delegate-tool-off = { $tool } is off for delegated work in Settings → Delegation.

# Note printed with a model pick or a model list that leaves out a tool the user turned off. { $tool } is the tool's name.
delegate-tool-off-note = { $tool } is off for delegated work in Settings → Delegation, so it is not picked.

# Said with the refusal, to an agent whose delegated job was refused. { $tool } is the tool's name; { $command } is a command, keep it as it is.
delegate-tool-off-ask = To turn { $tool } back on, ask the user, or request it with `{ $command }`; the user answers on a card in Notchling.

# Refusal of a delegated Claude job when its account is not on for delegated work. { $account } is the account's email.
delegate-claude-account-off = { $account } is not on for delegated work in Settings → Delegation.

# Refusal when no Claude account is on for delegated work.
delegate-claude-none-on = No Claude account is on for delegated work in Settings → Delegation.

# Refusal when --account names no saved Claude account. { $account } is what was typed.
delegate-claude-account-unknown = No saved Claude account matches { $account }.

# Refusal when the chosen Claude account needs a new login. { $account } is the account's email.
delegate-claude-account-signed-out = { $account } is signed out. Sign in to it again in Notchling.

# Refusal when a bot names a Claude account that is past the limits for bots, whose use isn't known, or that hit a limit which hasn't reset. { $account } is the account's email; { $session } and { $week } are percents.
delegate-claude-account-bots-full = { $account } has no room for a bot: bots stop at { $session }% of an account's 5 hours or { $week }% of its week, and wait while its use isn't known or a limit it hit hasn't reset.

# Said with the refusal, to an agent whose delegated Claude job was refused. { $account } is the account's email.
delegate-claude-account-ask = To use { $account } for delegated work, ask the user to turn on Use for delegated work for it in Settings → Delegation; only the user can.

# Said with the refusal, to an agent whose delegated Claude job was refused because the account is signed out. { $account } is the account's email.
delegate-claude-account-signed-out-ask = Ask the user to sign in to { $account } again in Notchling; only the user can.

# Said with the refusal when no account is on for delegated work.
delegate-claude-none-on-ask = Ask the user to turn on Use for delegated work for a Claude account in Settings → Delegation; only the user can.

# Inbox notice, once per account per day, when agents hand jobs to a Claude account. { $account } is the account's email.
delegate-claude-notice = Agents are handing jobs to { $account } today. It is on for delegated work in Settings → Delegation.


# Refusal when every Claude account that is on for delegated work has hit its limit and none has a known reset time.
delegate-claude-all-out = Every Claude account on for delegated work is at its limit.

# Refusal when every Claude account that is on for delegated work has hit its limit. { $when } is the time the first one resets, like Wed 12:00 PM.
delegate-claude-all-out-at = Every Claude account on for delegated work is at its limit; the first resets at { $when }.

# Said with the refusal, to an agent whose delegated Claude job was refused because every account is at its limit.
delegate-claude-all-out-ask = Wait for the first reset and run the job again.

# Added to a refusal when more saved Claude accounts are off for delegated work.
delegate-claude-more = Turn on Use for delegated work for more accounts in Settings → Delegation.

# Error to an agent that follows up a delegated Claude job whose account can't be used any more. --account auto is a flag; keep it as it is.
delegate-followup-account-gone = The account this job ran on can't take it now. Pass --account auto to use another one.

# Printed on stderr when a delegated Claude job hit its limit and is run again on another account. { $from } and { $to } are the accounts' emails.
delegate-claude-retried = Claude hit its limit on { $from }; trying { $to }.

# Why a delegated job did not start: Notchling itself is closing. The job runs after Notchling opens again.
delegate-quitting = Notchling is quitting, so this job did not start.

# Printed on stderr when a delegated Antigravity job runs on a saved login that is not the active one. { $email } is the login's email.
delegate-agy-account-used = Running on the Antigravity login { $email }.

# Printed on stderr when a delegated Antigravity job hit its limit and is run again on another login. { $from } and { $to } are the logins' emails.
delegate-agy-retried = Antigravity hit its limit on { $from }; moving to { $to }.

# Printed on stderr when a delegated Antigravity job hit its limit on the login it was given and no other login is tried. { $email } is the login's email.
delegate-agy-limit-hit = Antigravity hit its limit on { $email }.

# The error of a delegated Antigravity run on another login when Notchling could not note its process, so the run was stopped.
delegate-agy-not-tracked = Antigravity was stopped: Notchling couldn't keep track of its process on this login.

# Printed on stderr when the files of a delegated Antigravity run, its conversation and logs, could not be copied out of the private home. { $error } is the reason.
delegate-agy-files-not-kept = The Antigravity run's conversation and logs were not kept: { $error }

# Refusal of delegate agy --account when no saved Antigravity login matches. { $name } is what the caller typed.
delegate-agy-unknown = No Antigravity login named { $name }.

# Refusal of delegate agy --account for a login the user turned off for delegated work. { $who } is its email.
delegate-agy-off = { $who } is off for delegated work.

# Refusal of delegate agy --account for a signed-out login. { $who } is its email.
delegate-agy-signed-out = { $who } needs to sign in to Antigravity again.

# Refusal of delegate agy --account auto when no login has room left.
delegate-agy-no-room = No Antigravity login has room for this model.

# Refusal of delegate agy --account when the picked login was removed meanwhile.
delegate-agy-gone = The chosen Antigravity login is gone.

# Refusal of delegate agy --account: the picked login is the active one.
delegate-agy-active = That login is the active one.

# Refusal of delegate agy --account: an Antigravity run may still use that login's token.
delegate-agy-in-use = Another Antigravity run may hold that login's token.

# Refusal of delegate agy --account: another job or a limits check uses that login now.
delegate-agy-busy = That login is busy with another job or a limits check.

# Refusal of delegate agy --account: this agy version was not yet checked to leave the active login alone.
delegate-agy-not-isolated = This agy version isn't proven to leave the active login alone; check that login's limits once first.

# Refusal of delegate agy --account: the saved login needs a new sign-in.
delegate-agy-sign-in = That login needs to sign in again.

# Refusal of delegate agy --account: the agy command line tool is not installed.
delegate-agy-no-agy = agy isn't installed.

# Error of a delegated Antigravity run on another login whose renewed login couldn't be saved back after the run.
delegate-agy-save-failed = Couldn’t save the private Antigravity login.

# Refusal of delegate agy --account for any other reason.
delegate-agy-not-prepared = That login couldn't be prepared.

# Sent to Antigravity in a delegated run that may edit files, after it asked to run a shell command and the run did not allow it. It is followed by a sentence telling it to carry on. Keep the tool names as they are.
delegate-shell-declined-write = Shell commands aren't allowed in this run; use the file tools (read, edit, write) instead.

# Sent to Antigravity in a read-only delegated run, after it asked to run a shell command and the run did not allow it. It is followed by a sentence telling it to carry on. Keep the tool names as they are.
delegate-shell-declined-read = Shell commands aren't allowed in this run; use the file tools (read, search) instead.

# Sent to Antigravity right after the sentence about shell commands, to make it carry on with the task.
delegate-continue-task = Continue the task.

# Sent to a delegated builder that may run commands, after the list of commands it may run. { $checks } is the project's fast checks, each a command line, joined by "; ". Keep the commands as they are.
delegate-builder-run-checks = Before you end, run the project's fast checks and fix what fails: { $checks }.

# Sent to a delegated builder that may run commands, after the checks it must run, when the project checks the Windows build. Keep std::os::unix and cfg(unix) as they are.
delegate-builder-windows = The code must build and pass on Windows too: no std::os::unix outside cfg(unix), no absolute Unix paths in tests (use a scratch folder), and run the Windows check when you change Rust files.

# Sent to a delegated builder that may run commands, at the end of its instructions. Keep git stash and CARGO_TARGET_DIR as they are.
delegate-builder-command-rules = Run one build or test command at a time, and leave CARGO_TARGET_DIR as Notchling set it: a Cargo project builds in its own folder for this worktree. Keep every path in a command inside this folder and relative to it. Never git stash, commit or push.

# Sent to a delegated builder that may run commands, right after the list of commands it may run, when that list is the project's own default. { $file } is the file the list came from, like .notchling/checks.json. Keep the file name as it is.
delegate-builder-commands-from = These commands come from { $file } in this folder.

# The reason a delegated job that was allowed to edit files failed: it asked for a shell command, was refused, and ended with no file changed.
delegate-declined-no-edits = ended without changes after a declined command

# The reason a delegated job was stopped early: the tool printed nothing (no text, tool use or tokens) for that long. { $minutes } is a whole number of minutes.
delegate-stalled = Stopped after { $minutes } min with no new output.

# Added to the result of a delegated job that went quiet on one account and was run again on another. { $first } is the first account's email or name; { $minutes } is how many minutes it was quiet; { $account } is the account the job ran on next.
delegate-stalled-retried = { $first } went quiet for { $minutes } min, so the job ran again on { $account }.

# Added to the result of a delegated job that went quiet and was not run again on another account, because Notchling couldn't stop all of its processes or couldn't take a turn with the tool or the other account. { $first } is the account it went quiet on; { $minutes } is how many minutes it was quiet.
delegate-stalled-not-retried = { $first } went quiet for { $minutes } min. The job was not run again on another account: Notchling couldn't stop all of its processes or take a turn with the tool.

# Added to the result of a delegated job that went quiet and was to run again on another account, when that account's login couldn't be prepared. { $first } is the account it went quiet on; { $minutes } is how many minutes it was quiet.
delegate-stalled-retry-failed = { $first } went quiet for { $minutes } min. The job was not run again: the other account couldn't be prepared.

# Added to the result of a delegated job whose reviewer asked for changes, when the findings were not sent back to the job because it ran on an account that is not the active one. { $account } is that account's email or name.
delegate-review-not-fixed-seat = The findings were not sent back for fixes: the job ran on { $account }, not on the active account.

# What the mistake log says about a delegated job that ended badly. { $what } is a short code like stalled or expired; { $tool } is the tool; { $model } is the model; { $account } is the account's id; { $why } is a fixed reason from this file.
delegate-mistake-example = { $what }: { $tool }, { $model }, { $account }: { $why }

# The reason the mistake log gives for a delegated job that ran past its time limit.
delegate-mistake-expired = Ran past its time limit.

# The reason the mistake log gives for a delegated job whose project checks failed after it.
delegate-mistake-checks-failed = The project's checks failed after it.

# Last line of the result of a delegated job that ended with a reply, when the project's checks failed after it. The job still counts as done; the caller runs and fixes the checks.
delegate-needs-checks = Done. The checks are left to you.

# Sent to a delegated builder after the project's reviewer asked for changes to its work, followed by the reviewer's findings. { $round } and { $rounds } are numbers, like 1 and 3.
delegate-review-fix = The reviewer asked for changes (round { $round } of { $rounds }). Fix each finding below in this folder, run the fast checks again, and end with a short list of what you changed. Only the changes you make now are reviewed next.

# Added to the prompt of a delegated Codex builder that may write. { $commands } is the project's own check commands, separated by commas.
delegate-run-these-checks = The project's own checks are: { $commands }. Run them before you end.

# Sent to a delegated builder after the project's checks failed after its work, followed by what failed. { $round } and { $rounds } are numbers, like 1 and 3.
delegate-checks-fix = The project's checks failed (round { $round } of { $rounds }). Fix what fails below in this folder, run the fast checks again, and end with a short list of what you changed.

# Sent to a stronger model that takes over a delegated job after the builder used every round, followed by what is still wrong. { $model } is the stronger model's name.
delegate-review-escalate = The builder used every round and the work still fails. You are { $model }, a stronger model, and this is your one chance. Fix each item below in this folder, run the fast checks again, and end with a short list of what you changed.

# Line in a delegated job's result when a stronger model took over after every round of fixes. { $model } is the stronger model's name.
delegate-review-escalated = Handed to a stronger model: { $model }.

# Line in a delegated job's result when nothing more can be tried and a person must decide. The card is in the Inbox.
delegate-review-needs-person = Still failing after a stronger model. A card in the Inbox asks a person.

# Line printed by notchling delegate status when no delegated job is on record.
delegate-status-none = No delegated jobs on record.

# Heading line above the findings of the reviewer in a delegated job's result. { $by } is the reviewing model's name.
delegate-review-findings-by = Review findings from { $by }:

# Heading line above the findings of the reviewer in a delegated job's result, when the reviewing model is not known.
delegate-review-findings = Review findings:

# Line in a delegated job's result when the builder fixed the reviewer's findings. { $rounds } is a number of rounds, like 2.
delegate-review-rounds = Review rounds: { $rounds }

# Line in a delegated job's result when the reviewer still asks for changes after every round of fixes. { $rounds } is a number, like 3.
delegate-review-exhausted = The reviewer still asks for changes after { $rounds } rounds. Next: hand it to a stronger model or a person.

# Why a review was not used in a delegated job: the reviewing model is the model that wrote the code.
delegate-review-by-author = the reviewer was the model that wrote the code

# Shown below the error message. { $code } is the machine-readable error code.
delegate-error-code = Code: { $code }

# Said about the account a delegated job is picked for, with both of its limits. { $account } is the account's email or name; { $session } and { $week } are percents used, like 12.
delegate-pool-usage-both = { $account }: 5h { $session }%, week { $week }%

# Said about the account a delegated job is picked for, when only the 5-hour limit is known. { $account } is the account's email or name; { $session } is a percent used.
delegate-pool-usage-session = { $account }: 5h { $session }%

# Said about the account a delegated job is picked for, when only the weekly limit is known. { $account } is the account's email or name; { $week } is a percent used.
delegate-pool-usage-week = { $account }: week { $week }%

# Said about the account a delegated job is picked for, when no limit is known. { $account } is the account's email or name.
delegate-pool-usage-unknown = { $account }: limits not known

# The reason a tool is skipped for a delegated job when every account in its pool is at its limit, signed out or not turned on.
delegate-pool-none-has-room = no account has room

# Why an Antigravity model pool can't take a delegated job: every account that could run it has used up that pool's quota, by an "Individual quota reached" reply or a full reading. Shown after the pool's name, like "Gemini Models: every account is out of quota".
delegate-pool-every-account-out = every account is out of quota

# Added to the reason an account is picked for a delegated job when it already has jobs running. { $reason } is the account and its limits; { $jobs } is a number of jobs.
delegate-pool-reason-jobs = { $reason }, { $jobs } running

# Added to the reason an account is picked for a delegated job when it was picked because its weekly limit resets before the others'. { $reason } is the account and its limits; { $when } is a time of day, or a weekday and a time, like Fri 9:00 PM.
delegate-pool-reason-week = { $reason }, week resets { $when }

# Why an Antigravity account is skipped for a Gemini job. { $account } is the account's email or name; { $jobs } is the number of Gemini jobs it already runs.
delegate-pool-capped-gemini = { $account }: { $jobs } Gemini jobs running, the most one account takes

# Why an account is skipped for a delegated job: it is past 70% used and already runs a job. { $account } is the account's email or name; { $used } is a percent; { $jobs } is a number of jobs.
delegate-pool-capped-busy = { $account }: { $used }% used with { $jobs } running, so it takes no more

# The reason a tool is skipped for a delegated job when every account with room already runs as many jobs as it takes.
delegate-pool-all-busy = every account with room is at its job limit

# Why an account is skipped for a delegated job: the user did not turn it on in Settings, Delegation. { $account } is the account's email or name.
delegate-pool-off = { $account }: turned off for delegated work

# The reason a tool is skipped for a delegated job when every one of its accounts is turned off for delegated work.
delegate-pool-all-off = every account is turned off for delegated work

# Error of a delegated Codex run that should run on another login in its own private Codex folder, when that login couldn't be put there. { $account } is the account's email or name.
delegate-codex-home-failed = Couldn’t prepare the private Codex login for { $account }.

# Error of a delegated Codex run on another login whose renewed login couldn't be saved back after the run. { $account } is the account's email or name.
delegate-codex-save-failed = Couldn’t save the renewed Codex login for { $account }.

# Error when switching the Codex account while a delegated run left a private login for it, on a system where Notchling can't read which processes use that login (it can on macOS and Linux only). Nothing changed.
delegate-codex-seat-unsupported = Notchling can’t tell on this system whether a delegated run still uses this account’s login, so the account wasn’t changed.

# Error when removing an Antigravity account while a delegated run still holds a private copy of its login. The account is still listed.
delegate-antigravity-remove-busy = A delegated job runs on this Antigravity account, so it wasn’t removed. Try again when it ends.

# Warning line of a delegated Codex run on another login in its own private Codex folder, when the small helper that keeps that login closed for exactly as long as Codex runs couldn't start. Codex then holds the login itself, so it stays closed until Codex and anything Codex started have ended. { $why } is the system's reason, in English.
delegate-codex-seat-unsupervised = The login guard for this run couldn’t start ({ $why }), so this account’s login stays closed until Codex and everything it started have ended.

# Warning line of a delegated Codex run on another login in its own private Codex folder, when the small helper that keeps that login closed lost track of Codex after it started. The login may open again once Codex ends, even if something Codex started still runs.
delegate-codex-seat-unwatched = The login guard lost track of this run, so this account’s login may open while something Codex started still runs.

# Warning line of a delegated Codex run that ran on another login in its own private Codex folder, when the conversation's file couldn't be copied back to Codex's own folder (the copy there is newer, the file is too large, or the copy failed). A later follow-up on that session may not see what this run said.
delegate-codex-session-not-copied = This run’s turns weren’t copied back to Codex’s sessions, so a follow-up may not see them.

# Why a delegated Codex or Antigravity run skipped an account: it has no room left. { $account } is the account's email or name.
delegate-seat-full = { $account } has reached its usage limit.

# Why a delegated Codex or Antigravity run or an assistant skipped an account: it can't be used now (not reachable, off for delegated work, or its login couldn't be prepared). { $account } is the account's email or name.
delegate-seat-unavailable = { $account } is unavailable for this run.

# Why a delegated Codex or Antigravity run or an assistant skipped an account: its login has expired. { $account } is the account's email or name.
delegate-seat-signed-out = { $account } needs to sign in again.

# Line in a delegated run's result listing the accounts it ran on, in order. { $accounts } is a comma-separated list of account emails or names.
delegate-seat-attempts = Accounts used in order: { $accounts }.

# Line in a delegated run's result for one account it skipped. { $reason } is one of the reasons above, as a full sentence.
delegate-seat-skipped = Skipped account. { $reason }

# Name of Notchling's own coding agent in the delegation messages.
delegate-agent-title = Notchling Agent

# Refusal of a job delegated to Notchling Agent when no saved endpoint has the name given. { $endpoint } is what was typed; the commands are commands, keep them as they are.
delegate-agent-no-endpoint = No saved Agent endpoint is named { $endpoint }. See `notchling agent endpoint list`, or add one with `notchling agent endpoint add`.

# Refusal of the agent.reviewed op when the caller is not a Notchling Agent session of its own, or names another session. Only the reviewer log of a session writes its own rows in the Audit.
delegate-agent-review-own-session = A review is recorded only by the Notchling Agent session it belongs to.

# Error when a job for Notchling Agent names no endpoint.
delegate-agent-needs-endpoint = Name the Agent endpoint with --endpoint <name>.

# Error when a job for Notchling Agent names no model.
delegate-agent-needs-model = Name the model with --model <model>.

# Error when a job for Notchling Agent has no prompt after the -- that ends the options.
delegate-agent-needs-prompt = Put the prompt after --.

# Error when an option of a job for Notchling Agent has no value. { $flag } is the option, keep it as it is.
delegate-agent-needs-value = { $flag } needs a value.

# Error when the time limit of a job for Notchling Agent is not a whole number of seconds above 0.
delegate-agent-bad-timeout = --timeout needs a whole number of seconds above 0.

# Error when a job for Notchling Agent gets an option it doesn't take. { $flag } is what was typed.
delegate-agent-unknown-flag = notchling delegate agent doesn't take { $flag }.

# Error when the folder of a job for Notchling Agent doesn't exist. { $folder } is a path.
delegate-agent-no-folder = No folder at { $folder }.

# Error when Notchling Agent ended without printing its result.
delegate-agent-no-result = Notchling Agent ended without a result.

# Error when Notchling Agent ended with an error and said nothing about it. { $code } is the exit status number.
delegate-agent-exited = Notchling Agent exited with status { $code }.

# Error when a job for Notchling Agent stopped because it needed something it may not do in this job. { $what } is a list of the commands or tools it was refused.
delegate-agent-denied = It needed something it may not do in this job: { $what }

# Note printed with a model pick when the Cost Profile names an Agent endpoint that is no longer saved. { $endpoint } is the endpoint's name.
delegate-agent-endpoint-gone = The Cost Profile names the Agent endpoint { $endpoint }, which is not saved, so it is not picked.

# Error when the model override file can't be read as JSON, so an Agent pick can't be saved in it. { $file } is a path.
delegate-agent-pick-bad-file = { $file } isn't valid JSON; fix or remove it first.

# Error when an Agent pick names a role that doesn't exist. { $role } is what was typed.
delegate-agent-pick-bad-role = { $role } isn't a role. Roles: read, code, fix, judge, hardest, review, image.

# Printed after an Agent endpoint and model were picked for a role. { $pick } is the role and the command it picks, keep it as it is.
delegate-agent-picked = Picked { $pick }

# Printed after the Agent pick for a role was removed. { $role } is the role's name.
delegate-agent-unpicked = Removed the Agent pick for { $role }.

# What the mistake log says about a failure of Notchling itself, not of the project. { $what } is a short code like fd_exhausted or hung_builder; { $area } is where it happened, like the daemon or a tool name; { $why } is a fixed reason from this file.
delegate-own-failure-example = { $what }: { $area }: { $why }

# The reason the mistake log gives when the daemon ran out of file descriptors and held off new connections.
delegate-own-fd-exhausted = Notchling ran out of file descriptors and held off new connections.

# The reason the mistake log gives when a delegated builder stopped answering and Notchling could not end all of its processes.
delegate-own-hung-builder = A builder stopped answering and Notchling could not end all of its processes.

# The reason the mistake log gives when a delegated job was ended by Notchling's time limit.
delegate-own-killed-by-alarm = Notchling's time limit ended the job.

# Added to the result of a delegated job that went quiet and had no other account with room, so it ran again on another tool. { $first } is the account it went quiet on; { $minutes } is how many minutes it was quiet; { $tool } is the tool the job ran on next.
delegate-stalled-moved-tool = { $first } went quiet for { $minutes } min and no other account had room, so the job ran again on { $tool }.

# Error when Auto mode has no model to review its calls with. { $page } is the name of a Settings page; { $pick } and { $flag } are commands or flags, keep them as they are.
delegate-agent-reviewer-nothing = No reviewer model resolves: pick one in Settings > { $page }, give the read role a Notchling Agent pick with { $pick }, or pass { $flag }.

# Printed when the Auto mode reviewer can't answer. { $error } is the reason.
delegate-agent-reviewer-error = The reviewer: { $error }

# Printed when a Notchling Agent session starts and the sandbox can't hold some of the user's deny rules for files. { $rules } lists them as written, for example Read(secret/**). "Ask" means the user is asked before a command runs.
delegate-agent-deny-rules = The sandbox can't enforce { $rules }, so commands here ask first.

# Printed when a Notchling Agent session starts and looking for the files the deny rules cover took too long.
delegate-agent-deny-scan = Looking for the files your deny rules cover took too long, so commands here ask first.

# Printed when a Notchling Agent session starts and the deny rules cover too many folders for the sandbox.
delegate-agent-deny-size = Your deny rules cover too many folders for the sandbox, so commands here ask first.

# Printed when a Notchling Agent session starts and macOS refuses the sandbox rules made from the deny rules.
delegate-agent-deny-sandbox = The sandbox didn't accept your deny rules, so commands here ask first.

# Shown in square brackets after a command on a permission card and in the terminal, for example: curl https://example.com [with the network]. The command runs in the sandbox, which has no network in this session, and this one call gets it.
delegate-agent-network-mark = with the network

# Added to the reason on a permission card, and shown in square brackets after the command in the terminal, when a command asks to run without the sandbox or with the network and the same command has already run inside the sandbox. Steps are the parts of that command; allowing it runs them all again.
delegate-agent-already-ran = It already ran in the sandbox, so some steps may be done.

# In the terminal while a delegated Claude Code job waits for the network. It continues by itself.
delegate-network-waiting = The connection dropped. Continuing the job once the network is back.

# Note printed by `notchling delegate-models` when a review goes to Claude because Codex and Antigravity can't be used.
delegate-claude-reviews = { -brand-claude } reviews because the other tools can't.

# Same as delegate-claude-reviews, where Notchling doesn't know which model wrote the code. { $first } is the model picked, { $second } the one to use when { $first } wrote the code; both are model names.
delegate-claude-reviews-or = { -brand-claude } reviews because the other tools can't. Code written by { $first } goes to { $second } instead.

# Printed after delegate-claude-reviews when the role is a final review or a review for secrets, which Opus takes first. Opus is a model name.
delegate-claude-reviews-final = Final and secrets reviews try Opus first.

# Printed after delegate-claude-reviews when the Cost Profile writes code with the model that would have reviewed it, or fixes bugs with Opus on a final or secrets review, so another model reviews. { $writer } is the model that writes code, { $reviewer } the one picked to review; both are model names.
delegate-claude-reviews-not-writer = The Cost Profile also writes code with { $writer }, so { $reviewer } goes first.

# Added to "no model for …" when a review can't go to Claude because the Cost Profile has Claude switched off.
delegate-review-cost-off = { -brand-claude } is off in the Cost Profile. Turn it on in Settings → Models & Costs.

# Added to "no model for …" when each Claude model that could review also wrote the code.
delegate-review-all-wrote = Every { -brand-claude } model wrote this code, so none of them can review it.

# Added to "no model for …" when a review has nobody to go to.
delegate-review-switch-on = Turn on { -brand-codex }, { -brand-antigravity } or a { -brand-claude } account for delegated work in Settings → Delegation.
