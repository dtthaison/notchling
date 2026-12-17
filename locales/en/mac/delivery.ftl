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

# Label of the button on the held notice that lets the train go on.
delivery-train-resume = Resume

# Heading above the lines in notchling delivery status that say where each value Delivery uses came from, like "  Train checks: Checks, set full".
delivery-sources-heading = Where its checks come from:
# The required checks on a pull request before it can land.
delivery-sources-pr = Pull request checks
# The required checks on a train batch.
delivery-sources-train = Train checks
# The check that proves a bug fix starts with a failing test.
delivery-sources-repro = Bug repro check
# Tests known to fail now and then.
delivery-sources-flaky = Flaky tests
# The value came from approved Checks sets. $sets is their names, like "fast, full".
delivery-sources-from-checks = Checks, set { $sets }
# The flaky tests came from the Checks mistake log. $count is how many tests.
delivery-sources-from-ledger = { $count ->
    [one] Checks mistake log, 1 test
   *[other] Checks mistake log, { $count } tests
}
# The value came from the project's own delivery file.
delivery-sources-from-delivery = .notchling/delivery.json
# Why the delivery file is used: Notchling knows no folder on this Mac for the repository with an approved Checks set.
delivery-sources-why-no-folder = no folder here with an approved Checks set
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
# Why the quarantine file is used: the mistake log has no accepted flaky tests.
delivery-sources-why-no-flaky = no accepted flaky tests in the mistake log
