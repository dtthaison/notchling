### The Inbox notice of the Reviewer bot: what it reviewed since the last one.

## The review digest

# Title of the Reviewer's daily Inbox notice. $count is how many pull requests it reviewed.
bots-review-digest-title = { $count ->
    [one] The Reviewer checked 1 pull request
   *[other] The Reviewer checked { $count } pull requests
}
# The line under that title: how many findings, by severity, and how many pull requests were too large. $findings, $high, $medium, $low and $large are counts.
bots-review-digest-detail = { $findings } findings ({ $high } high, { $medium } medium, { $low } low). Not reviewed (too large or failed): { $large }.
# Button on the Reviewer's notice: the findings were worth reading.
bots-review-digest-useful = Useful
# Button on the Reviewer's notice: the findings were not worth reading.
bots-review-digest-not-useful = Not useful
