### Fixed English text sent to GitHub. Keep these messages in English in every language.

# $number identifies the other issue.
github-comments-duplicate = Looks like a duplicate of #{ $number }.
# $sha is the short commit hash. $test is the test name.
github-comments-reproduced = Reproduced on `{ $sha }` with `{ $test }`.
# $items lists the missing details.
github-comments-details = Thanks. To check this we need: { $items }.
# $sha is the short commit hash. $items lists the missing details.
github-comments-unconfirmed = We couldn't reproduce this on `{ $sha }`. Could you add: { $items }?
# Default request for another way to reproduce the problem.
github-comments-steps = steps or a screenshot
# $reason gives the connection to the project goals.
github-comments-fits = This fits the project's goals: { $reason }.
# Sent only after the maintainer chooses Close.
github-comments-outside = This is outside what the project plans to do.
# $login is the GitHub App login. $owner owns the repository.
github-comments-signature = Checked by `{ $login }` for `{ $owner }` (automated).

## The Reviewer's pull request review

# First line of a review with no findings.
github-comments-review-good = Looks good.
# First line of a review that asks for changes but names no finding, so it must not say the change looks good.
github-comments-review-no-place = Changes were asked for, without a named place.
# First line of a review with findings.
github-comments-review-has = Has findings.
# First line of a review with no findings when some of the changed code was not read, so it must not say the change looks good. A line saying what was not reviewed follows.
github-comments-review-partial = Reviewed in part: no problems in what was read.
# Counts of findings by severity.
github-comments-review-counts = { $high } high, { $medium } medium, { $low } low.
# $sha is the short commit hash reviewed. $model is the model that reviewed it.
github-comments-review-head = Reviewed `{ $sha }` with { $model }.
# $file is the rules file the review looked for on the base branch.
github-comments-review-no-rules = No `{ $file }` on the base branch: reviewed without the project's rules.
# $file is the rules file the review tried to read on the base branch; GitHub did not answer, so the review went ahead without it.
github-comments-review-rules-unreadable = Could not read `{ $file }` on the base branch: reviewed without the project's rules.
# Some changed files were not reviewed. $files names them, like `a.rs`, `b.png`.
github-comments-review-left = Not reviewed in full: { $files }.
# The same with more files than are named. $files names the first ones, $count is how many more there are.
github-comments-review-left-more = Not reviewed in full: { $files } and { $count } more.
# The diff was longer than the Reviewer reads. $files names the changed files it knows were not read.
github-comments-review-left-cut = Not reviewed in full because the diff was cut: { $files }, and anything after the cut.
# The diff was longer than the Reviewer reads, and no file name is known.
github-comments-review-left-cut-only = Not reviewed in full because the diff was cut.
# $sha is the earlier short commit hash. $count is how many earlier findings are gone.
github-comments-review-fixed = Fixed since `{ $sha }`: { $count }
# One fixed finding. $file and $line locate it, $claim says what it was.
github-comments-review-fixed-item = `{ $file }:{ $line }`: { $claim }
# Heading for findings that are not on a changed line.
github-comments-review-other = Not on a changed line:
# Heading for findings beyond the inline comment limit.
github-comments-review-more = More findings:
# Heading over the findings that were meant as line comments, when GitHub refused the line comments and the review lists them in its summary instead.
github-comments-review-inline = On changed lines:
# One finding in the summary. $severity is high, medium or low.
github-comments-review-item = `{ $file }:{ $line }` ({ $severity }): { $claim }
# One inline comment on a changed line. $severity is high, medium or low.
github-comments-review-comment = { $severity }: { $claim }
# Last line of every review. $login is the GitHub App login.
github-comments-review-footer = Automated review by `{ $login }`. It never approves or requests changes.

## The Verifier's repro check on a bug pull request

# Title of the check when every linked bug issue was reproduced.
github-comments-repro-pass = Bug reproduced
# Title of the check when a linked bug issue was not reproduced.
github-comments-repro-fail = Bug not reproduced
# One linked issue in the check summary. $number is the issue number, $outcome what the Verifier found.
github-comments-repro-item = Issue #{ $number }: { $outcome }
# Title of the check when the pull request closes no issue, so there is no bug to reproduce.
github-comments-repro-none = No linked issue
# Title of the check when the issues the pull request closes are not bugs.
github-comments-repro-no-bug = No linked bug issue
# Title of the check when the pull request closes more bug issues than the Verifier checks at once.
github-comments-repro-too-many = Too many linked issues to check
# Title of the check when the pull request fixes a bug but changes or adds no test file.
github-comments-repro-no-test = The bug fix has no test in it
# Title of the check when the change was too large to read to the end, so no test could be looked for.
github-comments-repro-cut = The change is too large to look for a test
# Title of the check when a linked bug issue is closed and the Verifier never judged it.
github-comments-repro-no-verdict = A linked bug has no verdict
# What the check summary says after a linked issue the Verifier has not judged.
github-comments-repro-unjudged = no verdict
# Title of the check when the pull request links an issue number that GitHub has no issue for.
github-comments-repro-missing = A linked issue was not found
# What the check summary says after an issue number GitHub has no issue for.
github-comments-repro-unfound = not found
# Last line of the check summary. $run is the Notchling run id that checked it.
github-comments-repro-run = Checked by the Verifier in run { $run }.
