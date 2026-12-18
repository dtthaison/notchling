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
# One such check. $name is the check, like rust-affected; $field is where .notchling/delivery.json names it, like checks.pr.
delivery-unknown-checks-row = { $name } (in { $field })
# Why a phase change was refused. $names is the checks no workflow reports, like "rust-affected, repro".
delivery-unknown-checks-refused = The phase can't be raised yet: no workflow reports { $names }, so pull requests would wait for them forever. Fix these names in .notchling/delivery.json first.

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
