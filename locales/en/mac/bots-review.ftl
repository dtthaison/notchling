### The Inbox notice of the Reviewer bot: what it reviewed since the last one.

## The review digest

# Title of the Reviewer's daily Inbox notice. $count is how many pull requests it reviewed.
bots-review-digest-title = { $count ->
    [one] The Reviewer checked 1 pull request
   *[other] The Reviewer checked { $count } pull requests
}
# The line under that title: how many findings, by severity, and how many pull requests were too large. $findings, $high, $medium, $low and $large are counts.
bots-review-digest-detail = { $findings } findings ({ $high } high, { $medium } medium, { $low } low). Not reviewed (too large or failed): { $large }.
# Added after the detail line when the Reviewer posted reviews on GitHub and the newest one has a link: clicking the notice opens it. $count is how many reviews it posted.
bots-review-digest-posted-open = { $count ->
    [one] It posted 1 review on GitHub. Click to open it.
   *[other] It posted { $count } reviews on GitHub. Click to open the newest.
}
# Added after the detail line when the Reviewer posted reviews on GitHub but has no link to them. $count is how many reviews it posted.
bots-review-digest-posted = { $count ->
    [one] It posted 1 review on GitHub.
   *[other] It posted { $count } reviews on GitHub.
}

## A review that could not be posted

# Title of the Inbox notice when the Reviewer gave up posting a review on GitHub after its retries. $pull is the pull request, like owner/name#7.
bots-review-post-failed-title = The Reviewer could not post its review on { $pull }
# The line under that title. $tries is how many times it tried. $reason is a short code for what went wrong, like github_write.
bots-review-post-failed-detail = It tried { $tries } times ({ $reason }). The findings stay on the board; run the review on that pull request again to retry.
