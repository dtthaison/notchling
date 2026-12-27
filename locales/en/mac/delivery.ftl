### The Inbox notices of the delivery train: a batch landed, a pull request was sent back, the train was held. Also the lines of notchling delivery status that say where its checks come from.
### The maintainer reviews every change to this file, in every language.

# Title of the Inbox notice when the train moved main. $count is how many pull requests landed; $project is owner/repo.
delivery-train-landed-title = { $count ->
    [one] The train landed 1 pull request in { $project }
   *[other] The train landed { $count } pull requests in { $project }
}
# The line under that title. $list is the pull requests, like "#12, #13"; $sha is the short commit main is at now.
delivery-train-landed-detail = Now on main at { $sha }: { $list }.

# Title of the Inbox notice when the train sent a pull request back. $pr is its number; $project is owner/repo.
delivery-train-ejected-title = The train sent #{ $pr } back in { $project }
# The line under that title. $reason is why, in plain words from the train.
delivery-train-ejected-detail = { $reason }

# Title of the Inbox notice when the train stopped itself. $project is owner/repo.
delivery-train-held-title = The train is held in { $project }
# The line under that title. $reason is why it stopped, like "three builds failed in a row".
delivery-train-held-detail = { $reason }. It stays held until you resume it.

# Body of the notice when a check on main failed twice after the train landed pull requests. $reason names the check and the pull requests, like "main failed rust-test after #12 landed". The title is delivery-train-held-title.
delivery-train-broken-detail = { $reason }. The train takes it back and then goes on by itself.
# The same notice when the project's Autonomy level also went down by one.
delivery-train-broken-lowered-detail = { $reason }. The train takes it back and then goes on by itself. Autonomy went down one level: raise it again in Settings > Autonomy.

# Title of the Inbox notice when the train took a landing back. $project is owner/repo.
delivery-train-reverted-title = The train took a landing back in { $project }
# The line under that title. $list is the pull requests taken back, like "#12, #13"; $pr is the number of the revert pull request; $sha is the short commit main is at now.
delivery-train-reverted-detail = Taken back by #{ $pr }: { $list }. Now on main at { $sha }.

# Label of the button on the held notice that lets the train go on.
delivery-train-resume = Resume

# Heading above the lines in notchling delivery status that say where the required checks come from, like "  Train checks: .notchling/delivery.json".
delivery-sources-heading = Where its checks come from:
# The required checks on a pull request before it can land.
delivery-sources-pr = Pull request checks
# The required checks on a train batch.
delivery-sources-train = Train checks
# The delivery file's checks plus those of approved Checks sets. $sets is the set names, like "fast, full"; $names is the CI checks the sets add, like "guard, rust-test".
delivery-sources-from-checks = .notchling/delivery.json and Checks set { $sets } (adds { $names })
# Only the project's own delivery file.
delivery-sources-from-delivery = .notchling/delivery.json
# Why Checks adds nothing: Notchling knows no folder on this Mac for the repository with an approved Checks set.
delivery-sources-why-no-folder = no folder here with an approved Checks set
# Why Checks adds nothing: approved sets exist only in other copies of the repository, like a worktree, not its main checkout.
delivery-sources-why-no-main-checkout = no approved Checks set in the repository's main checkout
# Why Checks adds nothing: the main checkout was approved under another path to it, like a symlink. Approving it again at its real path fixes it.
delivery-sources-why-other-path = the main checkout was approved under another path
# Why Checks adds nothing: the ci part of the Checks file has a mistake; the rest of the file still works.
delivery-sources-why-ci-broken = the ci part of .notchling/checks.json is broken
# Why the delivery file is used: the folder has no Checks file.
delivery-sources-why-no-checks-file = no .notchling/checks.json
# Why the delivery file is used: the Checks file can't be read.
delivery-sources-why-checks-broken = .notchling/checks.json is broken
# Why the delivery file is used: the Checks file names no CI checks for this.
delivery-sources-why-no-ci = .notchling/checks.json names no CI checks for it
# Why the delivery file is used. $set is a Checks set name.
delivery-sources-why-not-approved = set { $set } is not approved
# Why the delivery file is used. $set is a Checks set name.
delivery-sources-why-changed = set { $set } changed since it was approved
# Why the delivery file is used. $set is a Checks set name.
delivery-sources-why-set-broken = set { $set } can't be read

# Heading in notchling delivery status above the required checks that no workflow of the project reports. Pull requests would wait for them forever.
delivery-unknown-checks-heading = Required checks no workflow reports:
# One such check named in the delivery file. $name is the check, like rust-affected; $field is where .notchling/delivery.json names it, like checks.pr.
delivery-unknown-checks-row = { $name } (in { $field } of .notchling/delivery.json)
# One such check added by an approved Checks set. $name is the check; $field is the role it is required for, like checks.pr.
delivery-unknown-checks-row-checks = { $name } (from the ci part of .notchling/checks.json, for { $field })
# Why a write of .notchling/delivery.json with a phase above 0 was refused. $names is the checks no workflow reports on the right event, like "rust-affected, repro".
delivery-unknown-checks-refused = With a phase above 0, pull requests would wait forever for checks no workflow reports: { $names }. Fix these names in .notchling/delivery.json, or keep the phase at 0.
# The same, for checks an approved Checks set adds. $names is the checks.
delivery-unknown-checks-refused-checks = With a phase above 0, pull requests would wait forever for checks no workflow reports: { $names }. They come from an approved Checks set: fix them in the ci part of .notchling/checks.json.
# Why a write with a phase above 0 was refused when the check names can't be checked. $why is one of the reasons below.
delivery-unverifiable-refused = The phase can't be above 0 until Notchling can check the required check names: { $why }
# Heading in notchling delivery status when the required check names can't be checked. $why is one of the reasons below.
delivery-unverifiable-status = Required check names can't be checked: { $why }
# Reason: Notchling knows no main checkout of the project.
delivery-unverifiable-no-checkout = Notchling knows no main checkout of this project. Add the project's main checkout as a Checks folder.
# Reason: the delivery file in the main checkout can't be read.
delivery-unverifiable-config-unreadable = .notchling/delivery.json in the main checkout can't be read. Fix it or switch the checkout to the default branch.
# Reason: the workflows folder can't be read.
delivery-unverifiable-workflows-unreadable = the .github/workflows folder of the main checkout can't be read.
# Reason: one workflow file can't be read. $file is its path, like .github/workflows/ci.yml.
delivery-unverifiable-workflow-unparsable = can't read workflow { $file }. Write its trigger, jobs and job names in plain block style, without flow maps, block scalars or escaped quotes.
# Reason: the main checkout is on another branch. $branch is the checkout's branch, $default the default branch.
delivery-unverifiable-not-default-branch = the main checkout is on { $branch }, not { $default }. Switch it to the default branch.
# Reason: a file the check reads was changed in the checkout and not committed. $file is its path.
delivery-unverifiable-local-changes = { $file } in the main checkout has changes that are not committed. Commit or undo them.
# Reason: git could not read the main checkout, or took too long.
delivery-unverifiable-git-failed = git couldn't read the main checkout. Check that it is a git checkout and try again.
# Reason: the checkout has no copy of the default branch from GitHub. $default is the default branch, like main.
delivery-unverifiable-no-remote-branch = the main checkout has no origin/{ $default }. Fetch it from GitHub first.
# Reason: the checkout's default branch differs from GitHub's. $default is the default branch.
delivery-unverifiable-not-pushed = the main checkout's { $default } differs from origin/{ $default }. Pull or push it first.
# A required check that can't be checked, in notchling delivery status. $name is the check, $field where it is required, like checks.pr; $why is one of the reasons below.
delivery-unsure-check-row = { $name } (in { $field }) can't be checked: { $why }
# Reason: a workflow that reports a required check runs only for some pull requests. $file is the workflow, $filter the filter, like paths.
delivery-unverifiable-filtered-trigger = { $file } reports a required check but its { $filter } filter can skip pull requests, and a skipped check waits forever. Remove the filter or require another check.

# In notchling checks ci, the role of CI checks required on a pull request.
delivery-ci-role-pr = pull request
# In notchling checks ci, the role of CI checks required on a train batch.
delivery-ci-role-train = train
# In notchling checks ci, the role of the CI check that reproduces a bug.
delivery-ci-role-repro = bug repro
# In notchling checks ci, after a row whose names Delivery adds to its required checks.
delivery-ci-used = Delivery uses it
# In notchling checks ci, after a row Delivery doesn't use. $why is a reason code, like not_approved or not_read.
delivery-ci-unused = Delivery doesn't use it: { $why }
# In notchling checks ci, when the Checks file names no CI checks.
delivery-ci-none = no CI checks named in .notchling/checks.json
# In notchling checks ci, when the Checks file can't be read. $error is what is wrong.
delivery-ci-error = .notchling/checks.json is broken: { $error }
# In notchling checks ci, when only its ci part has a mistake. $problem is what is wrong.
delivery-ci-broken = the ci part is broken, so Delivery ignores it: { $problem }
# In notchling delivery status, the Autonomy level the project's file allows. $level is Ask, Tiered or Full; $phase is a number from 0 to 4.
delivery-autonomy-repo = Autonomy from .notchling/delivery.json: { $level } (phase { $phase })
# In notchling delivery status, why the project's file still gives Ask. $why is one or more sentences.
delivery-autonomy-why = Still Ask because: { $why }
# In notchling delivery status, a tier whose changes merge with no person. $tier is T0 or T1.
delivery-autonomy-tier-alone = { $tier }: merges with no person when the evidence pack is complete
# In notchling delivery status, a tier whose changes wait for a person. $tier is T0, T1 or T2; $why is one or more sentences.
delivery-autonomy-tier-waits = { $tier }: waits for a person. { $why }
# In notchling delivery status, the evidence Notchling can't collect yet for a tier. $items is a list of evidence names.
delivery-autonomy-missing = Missing evidence: { $items }
# After notchling delivery autonomy revert: the project dropped one Autonomy level. $pr is a pull request number; $project is owner/repo; $from and $to are Ask, Tiered or Full.
delivery-autonomy-recorded = Revert of #{ $pr } recorded: { $project } went from { $from } to { $to } until you raise it again.
# After notchling delivery autonomy revert when the project is already at Ask. $pr is a pull request number; $project is owner/repo.
delivery-autonomy-already = Revert of #{ $pr } recorded: { $project } is already at Ask.
# After a dry run of notchling delivery autonomy revert. $from and $to are Ask, Tiered or Full.
delivery-autonomy-dry-run = Dry run: the level would go from { $from } to { $to }; nothing was recorded.

# Title of the Inbox card that offers to cut a Beta release after a batch landed and the smoke run passed. $version is the version, like 2.1.0; $project is owner/repo.
delivery-release-offer-title = Cut Beta { $version } for { $project }?
# The line under that title. $machine is the machine the smoke run passed on.
delivery-release-offer-detail = The train landed a batch and the smoke run passed on { $machine }. Cutting opens the release pull request; Beta goes out when it merges.
# Label of the button on that card that cuts the Beta.
delivery-release-cut = Cut Beta
# Title of the Inbox card an agent asked for to cut a Beta release. $version is the version; $project is owner/repo.
delivery-release-ask-title = An agent asks to cut Beta { $version } for { $project }
# The line under that title.
delivery-release-ask-detail = Cutting opens the release pull request; Beta goes out when it merges.
# Title of the Inbox card an agent asked for to promote a Beta to Stable. $version is the version, like 2.1.0.
delivery-release-promote-title = An agent asks to promote { $version } to Stable
# The line under that title.
delivery-release-promote-detail = The smoke run passed on the Beta build. Promoting ships it to everyone on Stable.
# Label of the button on that card that promotes the Beta to Stable.
delivery-release-promote = Promote to Stable
# The error an agent gets when it tries to record a passing smoke run by hand.
delivery-release-pass-needs-person = Only the user or a smoke run Notchling started records a pass. Run notchling release smoke run instead.

# Shown when the file that keeps the per-project GitHub switches can't be read, so every switch counts as off. $file is the file's name.
delivery-permissions-file-unreadable = The file { $file } can't be read, so every GitHub switch counts as off. Fix or remove the file to turn them on again.

# Why a switch does nothing on the forge while it is off. The text names where to turn it on.
delivery-permission-off = the switch is off: Notchling does nothing on the forge for it until the user turns it on in Settings > Autonomy
# The answer when the user is asked to turn on a switch that is on already.
delivery-switch-already-on = That switch is on already.
# The answer when the merge switch can't be turned on. $why lists what is missing.
delivery-merge-switch-not-yet = The merge switch can't be turned on yet. { $why }
# What the command prints after the user said yes on the card and the switch is on.
delivery-switch-done = Done: the user said yes and the switch is on.
# What the command prints when the switch was on before the card.
delivery-switch-nothing-to-change = Nothing to change: the switch is on already.

# First line of notchling delivery budget when the project has no token budget. $project is owner/repo.
delivery-budget-none = { $project } has no token budget set.
# First line of notchling delivery budget when the project has a budget. $project is owner/repo.
delivery-budget-head = Token budget for { $project } (UTC days, weeks from Monday):
# Name of the daily token cap in notchling delivery budget.
delivery-budget-label-daily-tokens = daily tokens
# Name of the weekly token cap in notchling delivery budget.
delivery-budget-label-weekly-tokens = weekly tokens
# Name of the daily dollar cap in notchling delivery budget.
delivery-budget-label-daily-dollars = daily dollars
# Name of the weekly dollar cap in notchling delivery budget.
delivery-budget-label-weekly-dollars = weekly dollars
# One cap line in notchling delivery budget. $label is the cap's name, $amount its size.
delivery-budget-cap = {"  "}{ $label }: { $amount }
# What the project's agent work spent. All four values are already formatted.
delivery-budget-spent-line = Spent today: { $day_tokens } tokens, ${ $day_dollars }. This week: { $week_tokens } tokens, ${ $week_dollars }.
# Last line of notchling delivery budget when the spend is unknown.
delivery-budget-unreadable = The spend can't be read yet: merges are held as budget.
# Last line of notchling delivery budget when the budget is spent. $resets is a unix time.
delivery-budget-held = The budget is spent; it resets at { $resets } (unix time). New work started by bots or the merge train waits and merges are held as budget; work you start by hand only warns.
# Last line of notchling delivery budget when the budget is not spent.
delivery-budget-not-spent = The budget is not spent.

# Why a card to turn on a switch no longer fits: the switch is on already.
delivery-still-switch-on = the switch is on already
# Why a card to turn on a switch no longer fits: the switch is not one Notchling has.
delivery-still-switch-unknown = that switch does not exist
# In notchling delivery shadow, why a pull request's review doesn't count: no review of its newest commit that says which model made it.
delivery-review-gap-none = no review of this head that names its model
# Same place: the review found something that isn't fixed.
delivery-review-gap-findings = the review has open findings
# Same place: Notchling doesn't know which model wrote the code.
delivery-review-gap-author = the author's model isn't known
# Same place: one model both wrote and reviewed the code.
delivery-review-gap-same = the reviewer's model is the author's
# In notchling delivery shadow, one line per open pull request. $project is owner/repo; $pr is its number; $reviewer and $author are model names.
delivery-review-line = { $project } #{ $pr }: reviewed by { $reviewer }, written by { $author }
# The same line when the review doesn't count. $why is one of the delivery-review-gap reasons.
delivery-review-line-missing = { $project } #{ $pr }: reviewed by { $reviewer }, written by { $author }. Not counted: { $why }
# In those lines, in place of the reviewer's model when there is no review.
delivery-review-nobody = nobody
# In those lines, in place of the author's model when Notchling doesn't know it.
delivery-review-unknown = unknown

# Why a pull request was not judged, shown after its number: a new commit arrived while its files were read. It is tried again.
delivery-head-moved = the head moved while the files were read

# In notchling delivery shadow, why the last look at a project was not complete: the GitHub App lacks permissions.
delivery-shadow-needs-checks = the App needs the Checks and Commit statuses permissions (read)
# Same place. GitHub refused to give the App a token. Contents, Issues, Pull requests, Checks and Commit statuses are names of permissions on GitHub.
delivery-shadow-app-needs-results = The GitHub App needs read access to Contents, Issues, Pull requests, Checks and Commit statuses.
# Same place. Contents, Issues and Pull requests are names of permissions on GitHub.
delivery-shadow-app-needs-basics = The GitHub App needs read access to Contents, Issues and Pull requests.
# In notchling delivery status, under a project. $why is why the last look at it was not complete.
delivery-shadow-status = the last shadow pass was not complete: { $why }
# Same place. $why is why.
delivery-shadow-checks-unreadable = the check runs can't be read: { $why }
# Same place. $why is the error.
delivery-shadow-branch-unreadable = the default branch can't be read: { $why }
# Same place. $file is a file name; $why is the error.
delivery-shadow-file-unreadable = { $file } can't be read: { $why }
# Same place. $file is a file name.
delivery-shadow-file-broken = { $file } is broken
# Same place. $file is a file name; deliveryAppId and deliveryAppKey are keys in it and stay as they are.
delivery-shadow-no-app = there is no GitHub App: set up your organization's App, or put deliveryAppId and deliveryAppKey in { $file }
# Same place. $seconds is a number.
delivery-shadow-too-long = the pass took more than { $seconds } seconds
# Same place. $most is a number.
delivery-shadow-too-many = more than { $most } pull requests are open: only the first { $most } were judged
# The end of a list of errors that was cut. $more is how many are not shown.
delivery-shadow-more = { $more } more
# In notchling delivery shadow, shown while nothing is recorded yet. Secret Vault is a name.
delivery-shadow-hint = Nothing is recorded yet. While the daemon runs with the bots and the Secret Vault on, it reads each project that has a delivery file and a GitHub App once every ten minutes and records its open pull requests that are not drafts.
