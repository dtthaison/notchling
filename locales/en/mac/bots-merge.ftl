### The Inbox card for a pull request an agent opened: approve it and merge it.

## The card

# Title of the card. $number is the pull request number, $title is its title.
bots-merge-title = Ready to merge: #{ $number } { $title }
# The line under the title. $repo is owner/name, $checks is the checks word, $files is how many files the pull request changes, already worded.
bots-merge-detail = { $repo } · { $checks } · { $files }
# The line under the title when checks fail. $repo is owner/name, $names lists the checks that failed, $files is how many files it changes, already worded.
bots-merge-detail-failing = { $repo } · Failing: { $names } · { $files }
# How many files a pull request changes. $count is the number.
bots-merge-files = { $count ->
    [one] 1 file changed
   *[other] { $count } files changed
}
# What the checks of the pull request are doing: all passed.
bots-merge-checks-passing = Checks passing
# What the checks of the pull request are doing: some still run, or none has started.
bots-merge-checks-running = Checks running
# What the checks of the pull request are doing: one or more failed.
bots-merge-checks-failing = Checks failing
# Button on the card: approves the pull request and merges it when it can. One action, so keep it short.
bots-merge-approve = Approve and Merge
# Button on the card: opens the pull request on GitHub in the browser.
bots-merge-open = Open
# Button at the top of the Inbox. $count is how many pull requests it approves and merges, at least 2.
bots-merge-approve-all = Approve all ({ $count })
