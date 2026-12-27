### The Inbox card for a pull request an agent opened: approve it and merge it.

## The card

# Title of the card. $number is the pull request number, $title is its title.
bots-merge-title = Ready to merge: #{ $number } { $title }
# Title of the card when a check failed after the user approved the pull request. $number is the pull request number, $title is its title.
bots-merge-failed-title = Check failed: #{ $number } { $title }
# The line under the title. $repo is owner/name, $checks is the checks word, $files is how many files the pull request changes, already worded.
bots-merge-detail = { $repo } · { $checks } · { $files }
# How many files a pull request changes. $count is the number.
bots-merge-files = { $count ->
    [one] 1 file changed
   *[other] { $count } files changed
}
# What the checks of the pull request are doing: all passed.
bots-merge-checks-passing = Checks passing
# Ten minutes passed and no check reported anything on the pull request.
bots-merge-checks-none = No checks reported
# Ten minutes passed, and some checks passed while others that are needed never reported.
bots-merge-checks-partial = Not every check reported
# Nothing failed that stops the merge, but these checks haven't passed: one that waits for the user's approval, or one still running after an hour. $names is one or more check names, as GitHub writes them.
bots-merge-checks-waiting = Not passed yet: { $names }
# The user approved the pull request and then these checks failed, so it can't merge. $names is one or more check names, as GitHub writes them.
bots-merge-checks-failed = Failed after you approved: { $names }
# Every check we could read passed, but GitHub or the project's settings file didn't say which checks are required, so one may be missing.
bots-merge-checks-unsure = Can't tell if every check passed
# Button on the card: approves the pull request and merges it when it can. One action, so keep it short.
bots-merge-approve = Approve and Merge
# Button on the card: opens the pull request on GitHub in the browser.
bots-merge-open = Open
# Button at the top of the Inbox. $count is how many pull requests it approves and merges, at least 2.
bots-merge-approve-all = Approve all ({ $count })
