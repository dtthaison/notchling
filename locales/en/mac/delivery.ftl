### The Inbox notices of the delivery train: a batch landed, a pull request was sent back, the train was held.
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
