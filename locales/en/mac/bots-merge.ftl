### The Inbox card for a pull request an agent opened: approve it and merge it.

## The card

# Title of the card. $number is the pull request number, $title is its title.
bots-merge-title = Ready to merge: #{ $number } { $title }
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
# Everything else passed, but GitHub waits for these checks, for example one that needs the user's approval. $names is one or more check names, as GitHub writes them.
bots-merge-checks-waiting = Not passed yet: { $names }
# Button on the card: approves the pull request and merges it when it can. One action, so keep it short.
bots-merge-approve = Approve and Merge
# Button on the card: opens the pull request on GitHub in the browser.
bots-merge-open = Open
# Button at the top of the Inbox. $count is how many pull requests it approves and merges, at least 2.
bots-merge-approve-all = Approve all ({ $count })
