### Inbox notices of the Builder bot of the maintainer bots.

## Builder notices

# Title of an Inbox notice: the Builder paused an item until a limit resets. $project is the project's name.
bots-build-parked-title = The Builder paused an item in { $project }
# The line under that title: why it paused and when it goes on.
bots-build-parked-detail = A usage limit is reached. It goes on by itself when the limit resets.
# The line under that title when the Secret Vault is off or did not give the key for GitHub.
bots-build-parked-vault = It needs its GitHub key. Turn on the Secret Vault and allow the key. It tries again by itself.
# The line under that title when GitHub cannot be reached or refuses more requests for now.
bots-build-parked-network = GitHub cannot be reached now. It tries again by itself every few minutes.
# The line under that title when no machine could run the checks.
bots-build-parked-no-machine = No machine could run its checks. It tries again by itself.
# The line under that title when the machine marked for checks lacks packages that the project's main branch uses already, and this Mac can't take the checks.
bots-build-parked-old-cache = The machine that runs its checks has an old package cache. Its change is not at fault. Download the project's packages again on that machine. It tries again by itself.
# The line under that title when the checks would run on this Mac and its disk is nearly full.
bots-build-parked-low-disk = This Mac's disk is too full for its checks: they need 35 GB free. It tries again by itself.
# The line under that title when the checks would run on this Mac and its memory is nearly full.
bots-build-parked-low-memory = This Mac is short of memory, so its checks did not start. It tries again by itself.
# The line under that title when the checks ran on this Mac and were stopped twice because they took too long.
bots-build-parked-slow-here = Its checks took too long on this Mac and were stopped. It tries again by itself. A machine marked for checks is faster.
# The line under that title when files of an earlier check on this Mac cannot be removed.
bots-build-parked-leftover = Files of an earlier check on this Mac can't be removed, so no new check starts. It tries again by itself.
# The line under that title when the Builder could not save how far it got on this Mac, so it started no new run.
bots-build-parked-unsaved = It couldn't save its progress, so it started no new run. Free some disk space. It tries again by itself.
# Title of an Inbox notice: the Builder gave up on an item after its fix rounds. $project is the project's name.
bots-build-stuck-title = The Builder is stuck on an item in { $project }
# The line under that title: what to do.
bots-build-stuck-detail = It could not finish after its tries. Read in Bots what failed. To try again, take the label notchling:stuck off the issue, then remove and add notchling:queued.
# The line under that title when the bot's GitHub key was refused or does not work, three times.
bots-build-stuck-key = It could not use its GitHub key after three tries. Allow the key in the Secret Vault, and check the App id and the key. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when GitHub refused the repository to the bot, three times.
bots-build-stuck-access = GitHub refused the repository after three tries. Check that the GitHub App may write to it and that its name is still the same. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when GitHub did not let the bot read the check runs of a commit, three times. Checks is GitHub's name of the permission.
bots-build-stuck-checks = GitHub refused to show it the CI results after three tries. Give the GitHub App the permission Checks: read, and accept it for the repository. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when GitHub did not let the bot read the statuses of a commit, three times. Commit statuses is GitHub's name of the permission.
bots-build-stuck-statuses = GitHub refused to show it the CI results after three tries. Give the GitHub App the permission Commit statuses: read, and accept it for the repository. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when the change was over 400 lines or 15 files, also after the Builder was told to make it smaller.
bots-build-stuck-large = Its change is too large for one pull request, also after it was told to make it smaller. Split the issue into smaller ones. To try this one again, take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when somebody closed the Builder's pull request without merging it.
bots-build-stuck-closed = Its pull request was closed. To go on with it, reopen the pull request. To start over, edit the issue. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when the checks were stopped for taking too long, also after the Builder tried to fix it.
bots-build-stuck-slow = Its checks took too long and were stopped, also after a fix. Read in Bots which one. To try again, take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when the checks on this Mac were stopped three times for taking too long. $step says which one, for example the full check.
bots-build-stuck-slow-here = Its checks don't finish on this Mac: { $step } ran out of time. It tried three times. A machine marked for checks is faster. To try again, take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# Fills $step in the line about checks that don't finish: building the code as it was before the change.
bots-build-step-base = building the project without the change
# Fills $step in the line about checks that don't finish: the test that shows the bug, run on the code without the fix.
bots-build-step-repro-main = the test of the bug without the fix
# Fills $step in the line about checks that don't finish: the test that shows the bug, run on the code with the fix.
bots-build-step-repro-branch = the test of the bug with the fix
# Fills $step in the line about checks that don't finish: all checks of the project.
bots-build-step-full = the full check
# Fills $step in the line about checks that don't finish: the short check of a change to the documents.
bots-build-step-docs = the check of the documents
# Fills $step in the line about checks that don't finish when it isn't known which one it was.
bots-build-step-other = one of them
# The line under that title when building the project fills more than 25 GB on this Mac.
bots-build-stuck-too-big-here = Building the project takes more than 25 GB on this Mac, so its checks can't run here. Mark a machine for checks. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when the program that runs the checks failed by itself four times. The change is not at fault. Bots is the name of a view.
bots-build-stuck-runner = Its checks could not run: the program that runs them failed each time. Its change is not at fault. Read in Bots what it said. To try again, take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when the disk was too full for the checks four times.
bots-build-stuck-disk = The disk was too full for its checks each time. Free some space: a check needs 35 GB. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when the packages the project uses could not be downloaded, three times, although the network worked. Bots is the name of a view.
bots-build-stuck-fetch = The packages its checks need could not be downloaded after three tries. Read in Bots what the download said. To try again, take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when the change needs packages the checks don't have. Cargo.lock is a file name.
bots-build-stuck-packages = Its checks need packages that aren't here, for example because the change edits Cargo.lock. Checks run without the network, so they can't get them. Add the packages to the main branch yourself. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when a value from the Secret Vault is in the change or in its text, so nothing was sent to GitHub.
bots-build-stuck-secret = Its change holds a value saved in your Secret Vault, so it was not sent to GitHub. Change the issue so that the work doesn't need that value. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when the vault entry with that value is known. $entry is the name of the entry in the Secret Vault.
bots-build-stuck-secret-entry = Its change holds the value of { $entry } from your Secret Vault, so it was not sent to GitHub. If that value is an ordinary word, change it in the vault. If not, change the issue so that the work doesn't need it. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# The line under that title when the CI of the pull request did not finish in an hour, three times. CI is the automatic checks on GitHub.
bots-build-stuck-ci = The CI of its pull request reported no result within an hour, three times. Check that the repository runs CI on pull requests and that a runner is online. Then take the label notchling:stuck off the issue, if it is there, and remove and add notchling:queued.
# Title of an Inbox notice: a Builder item needs a decision. $project is the project's name.
bots-build-waiting-title = The Builder needs you on an item in { $project }
# The line under that title when the issue's title or text changed after it was queued, so the Builder stopped.
bots-build-waiting-edited = The issue was changed after it was queued. Read the new text. To build it, close the Builder's pull request if there is one, then remove and add the label notchling:queued.
# The line under that title when the issue can't be built as it is, for example because somebody else queued it or its plan can't be read. Bots is the name of a view.
bots-build-waiting-blocked = The issue can't be built as it is. Read in Bots why. To start over, take the labels notchling:queued and notchling:stuck off the issue, wait until Bots shows the item as closed, then add notchling:queued again.
# The line under that title when the plan or the change made from it is too big for one pull request. S is the smallest size a plan can have.
bots-build-waiting-too-big = The Builder makes only small changes: a plan of size S, at most 400 lines and 15 files. Ask for less in the issue, or split it. Take the label notchling:queued off, wait until Bots shows the item as closed, then add it again.
# The line under that title when the change touches a path the plan did not name as protected.
bots-build-waiting-protected = The change touches a path that needs your review. Check the plan.
# The line under that title when a test did not fail before the fix.
bots-build-waiting-repro-unclear = The new test did not fail before the fix. Check the plan.
# The line under that title when the review asked for a second round.
bots-build-waiting-review-split = The review still wants changes after one fix. Take a look.
# The line under that title when CI stayed red after one fix.
bots-build-waiting-ci-red = CI is still red after one fix. Take a look.

## The status comment

# Text of the status comment the Builder leaves on the issue when the pull request is ready for review.
bots-build-status-ready = The pull request is ready for review. The checks passed, the review found nothing to change and CI is green.

## Grant refusals

# Why the Builder's grant is refused: the writer or the step-up pick names a tool the Builder cannot run. Only Claude writes today.
bots-build-grant-writer-claude-only = The Builder can write only with Claude. Pick a Claude model for the writer and the step up.
