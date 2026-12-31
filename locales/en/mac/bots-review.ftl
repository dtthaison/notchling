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

## The note on a run that reviewed a large pull request in parts

# $pull is the pull request number. $parts is how many parts it was reviewed in, always more than one.
bots-review-run-parts = Reviewed #{ $pull } in { $parts } parts.
# The same when some files were not reviewed. $left is the bots-review-run-files text.
bots-review-run-parts-left = Reviewed #{ $pull } in { $parts } parts; { $left }.
# A pull request reviewed in one part with some files left out. $left is the bots-review-run-files text.
bots-review-run-left = Reviewed #{ $pull }; { $left }.
# $count is how many files were left out. $why lists how many for each reason, like "2 generated, 1 too large".
bots-review-run-files = { $count ->
    [one] 1 file left out ({ $why })
   *[other] { $count } files left out ({ $why })
}
# $count is how many of the left out files are lock files.
bots-review-why-lock-file = { $count ->
    [one] 1 lock file
   *[other] { $count } lock files
}
# $count files that were not read, which the project lists as generated.
bots-review-why-generated = { $count } listed as generated
# $count files are not text.
bots-review-why-binary = { $count } binary
# $count files only changed their name.
bots-review-why-rename = { $count } renamed only
# $count files have a change too long to review.
bots-review-why-too-large = { $count } too large
# $count files did not fit in the most parts one pull request gets.
bots-review-why-no-room = { $count } past the part limit
# $count files come after the place where the diff was cut.
bots-review-why-cut = { $count } after the diff was cut
# $count files were in a part whose reply from the model could not be read.
bots-review-why-no-answer = { $count } where the reply could not be read
# Used instead of bots-review-run-files when the run note is too long. $count is how many files were left out.
bots-review-run-files-count = { $count ->
    [one] 1 file left out
   *[other] { $count } files left out
}
# Used instead of the longer reason when the run note is too long. $pull is the pull request number.
bots-review-run-too-large = #{ $pull } is too large to review.
# The pull request needs more model reviews than are left today. $pull is its number, $parts how many it needs.
bots-review-run-no-room = #{ $pull } needs { $parts } model reviews, more than are left today.

## A review that could not be posted

# Title of the Inbox notice when the Reviewer gave up posting a review on GitHub after its retries. $pull is the pull request, like owner/name#7.
bots-review-post-failed-title = The Reviewer could not post its review on { $pull }
# The line under that title. $tries is how many times it tried. $reason is a short code for what went wrong, like github_write.
bots-review-post-failed-detail = It tried { $tries } times ({ $reason }). The findings stay on the board; run the review on that pull request again to retry.
# The pull request has a change too long to read, and nothing else that could be reviewed. $pull is its number. $lines is the most changed lines and $bytes the most bytes one change may hold.
bots-review-run-change-too-large = #{ $pull } is too large to review: one change holds more than { $lines } changed lines or { $bytes } bytes, the most one review reads.

## Why the Reviewer is held: one sentence for each tool it can't use now

# One tool and why the Reviewer can't use it now. $tool is the tool's name and $why is a sentence.
bots-review-held-tool = { $tool }: { $why }
# Why: the user switched the tool off for delegated work.
bots-review-held-off = Turned off in Settings → Delegation.
# Why: the tool can't be kept from running commands, so it may not read a pull request.
bots-review-held-cant-confine = It can't review without running commands.
# Why: the tool has no model to review with, or no account of it may do delegated work.
bots-review-held-no-model = No model or account is set up to review with it.
# Why: no account may take the work until the user signs in to it again.
bots-review-held-sign-in = An account needs signing in again.
# Why: an account that may take the work ran into a usage limit that is still on record.
bots-review-held-hit = An account reached a usage limit that hasn't reset yet.

## The note on a run of the Reviewer: why it did not review, or could not

# Kept on the run when the saved reviews could not be read.
bots-review-note-saved-unread = Could not check saved reviews.
# One pull request has had all its model reviews for today.
bots-review-note-pull-cap = Daily review limit reached for this pull request.
# Today's count of reviews could not be read.
bots-review-note-limit-unread = Could not check daily review limit.
# A review could not be counted against today's limit before it started.
bots-review-note-limit-unreserved = Could not reserve daily review limit.
# The findings could not be written to disk.
bots-review-note-report-unsaved = Could not save the review report.
# The review could not be added to Notchling's records.
bots-review-note-row-unsaved = Could not save the review row.
# Which repository the project uses could not be read.
bots-review-note-project-unread = Could not read the project repository.
# The project has no repository to review.
bots-review-note-no-repo = No repository is set up for this project.
# The project's repository is not written as owner/name.
bots-review-note-bad-repo = The project repository name is invalid.
# No tool has a model the Reviewer may use.
bots-review-note-no-model = No model is available to review with.
# What the Reviewer saw on its last look could not be read.
bots-review-note-state-unread = Could not read saved pull request state.
# No pull request was opened or changed since the last look.
bots-review-note-unchanged = Nothing changed on GitHub.
# The GitHub command line tool, gh, is missing. Keep "gh" as written.
bots-review-note-no-gh = The GitHub command line is not installed.
# The GitHub command line tool, gh, has no login. Keep "gh" as written.
bots-review-note-gh-signed-out = The GitHub command line is not signed in.
# GitHub answered without the list of pull requests.
bots-review-note-no-list = GitHub gave no pull request list.
# The run was stopped before it finished.
bots-review-note-cancelled = Cancelled.
# The model did not finish the review.
bots-review-note-unfinished = The review did not finish.
# The one pull request asked for could not be read.
bots-review-note-pull-unread = Could not read pull request from GitHub.
# The pull request asked for is closed.
bots-review-note-pull-closed = Pull request is closed.
# The author of the pull request, or who labeled it, is not on the trusted list.
bots-review-note-untrusted = Pull request author or label is not trusted.
# Another run is reviewing the same pull request now.
bots-review-note-busy = This pull request is already being reviewed.
# New commits arrived while the pull request was being reviewed.
bots-review-note-head-moved = The pull request head changed while reviewing.
# GitHub answered without the changes of the pull request.
bots-review-note-no-diff = GitHub gave no diff.
# GitHub takes no more requests for now.
bots-review-note-rate = GitHub rate limit reached.
# The model has no usage left for now.
bots-review-note-usage-limit = Usage limit reached.
# The model answered in a form Notchling can't read.
bots-review-note-unreadable-reply = The model reply could not be read.
# A review saved earlier could not be posted on GitHub again.
bots-review-note-repost-failed = Could not repost the saved review.
# The same, with the reason. $why is a short code for what went wrong, like github_write.
bots-review-note-repost-failed-why = Could not repost the saved review: { $why }.
# The project has had all its model reviews for today.
bots-review-note-used-up = Today's reviews are used up.
# $pull is the pull request number, $lines how many lines it changes, $limit the most one review reads.
bots-review-note-too-large-lines = #{ $pull } is too large to review ({ $lines } changed lines, the limit is { $limit }).
# $pull is the pull request number. GitHub would not send all its changes.
bots-review-note-too-large-unknown = #{ $pull } is too large to review (GitHub didn't give its whole diff).

## The note on a run that had nothing to review

# The repository has no open pull request.
bots-review-note-none-open = Nothing to review (no open pull requests).
# $skipped is the bots-review-note-open-pulls text. $why lists the reasons with their counts, like "1 bot draft, 2 untrusted authors".
bots-review-note-skipped = Nothing to review ({ $skipped } skipped: { $why }).
# $skipped is the bots-review-note-open-pulls text. Who added the label on them is not trusted.
bots-review-note-skipped-label = Nothing to review ({ $skipped } skipped: label not trusted).
# Every open pull request was reviewed or looked at before.
bots-review-note-all-seen = Nothing to review (all open pull requests already seen).
# $open is the bots-review-note-open-pulls text: their last review failed and is tried again later.
bots-review-note-waiting = Nothing to review ({ $open } waiting to retry after failure).
# Every open pull request has had all its reviews for today.
bots-review-note-all-capped = Nothing to review (daily limit reached for open pull requests).
# The run reviewed no pull request, for no reason above.
bots-review-note-nothing = Nothing reviewed in this run.
# $count pull requests are drafts a bot opened.
bots-review-note-bot-drafts = { $count ->
    [one] 1 bot draft
   *[other] { $count } bot drafts
}
# $count pull requests are from authors who are not trusted.
bots-review-note-untrusted-authors = { $count ->
    [one] 1 untrusted author
   *[other] { $count } untrusted authors
}
# $count open pull requests.
bots-review-note-open-pulls = { $count ->
    [one] 1 open pull request
   *[other] { $count } open pull requests
}

## The note on a run when GitHub would not give the list of pull requests

# The App's key or installation was not accepted.
bots-review-note-github-login = GitHub refused the App's login.
# GitHub has no such repository, or the App can't see it.
bots-review-note-github-no-repo = GitHub could not find the repository.
# $code is the HTTP status GitHub answered with.
bots-review-note-github-server = GitHub server error ({ $code }).
# No answer came from GitHub.
bots-review-note-github-down = GitHub can't be reached.
# $why is what was wrong with the answer, in English.
bots-review-note-github-unreadable = GitHub reply unreadable: { $why }
# $why is what GitHub said, in English.
bots-review-note-github-refused = GitHub refused the request: { $why }.
# $why is what was wrong with the request, in English.
bots-review-note-github-invalid = Invalid GitHub request: { $why }.
# $code is the HTTP status GitHub answered with.
bots-review-note-github-status = GitHub answered { $code }.

## The note on a run about the tools it tried, one after another

# No tool has a model to review with.
bots-review-note-tool-none = no model available to review with
# The text to send to the model could not be built.
bots-review-note-prompt-unbuilt = could not build the review prompt
# A folder for the review could not be created.
bots-review-note-folder-failed = could not create the review folder
# The text to send to the model could not be written to disk.
bots-review-note-prompt-unwritten = could not write the review prompt
# A tool that was not asked. $tool is its name, $model the model, $why a sentence.
bots-review-note-tool-skipped = { $tool } { $model } skipped: { $why }
# A tool that was asked and gave no review. $why is what went wrong.
bots-review-note-tool-failed = { $tool } { $model } failed: { $why }
# The tool that reviewed after others did not. $tool is its name, $model the model.
bots-review-note-tool-used = used { $tool } { $model }
# No tool reviewed.
bots-review-note-tool-nothing = no other tool worked
# The model answered in a form Notchling can't read.
bots-review-note-tool-unreadable = its reply could not be read
# Why a reviewing tool gave no review: the run was cancelled.
bots-review-note-tool-cancelled = cancelled
# The tool gave no answer at all.
bots-review-note-tool-silent = it did not start or gave no reply
