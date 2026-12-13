### The Bots board in Chat: what the Verifier found out about each GitHub issue of a project.

## Verdicts

# Heading of the latest issue checks of a project.
bots-verify-verdicts = Issue checks
# Shown when the project has no checked issue.
bots-verify-no-verdicts = No issue checked yet
# One checked issue. $number is the issue number, $class is a word such as Bug, $outcome is a word such as Reproduced.
bots-verify-line = #{ $number } · { $class } · { $outcome }
# Note under a checked issue that repeats an earlier one. $number is the number of that earlier issue.
bots-verify-duplicate-of = Same as #{ $number }
# Note under a checked issue that lacks details. $items is a list of what is missing, such as version, steps.
bots-verify-missing = Missing: { $items }
# Under a checked issue: the person who opened it can push to the repository.
bots-verify-reporter-collaborator = From a collaborator
# Under a checked issue: the person who opened it is not a collaborator of the repository.
bots-verify-reporter-stranger = From outside the project
# Under a checked issue: code checked the evidence, so the verdict could go out without asking.
bots-verify-confidence-high = Confident
# Under a checked issue: the verdict needs a person to look before anything goes out.
bots-verify-confidence-low = Not confident
# Under a checked issue: the bug was tried on this Mac.
bots-verify-ran-on-mac = Tried on this Mac
# Under a checked issue: where the bug was tried. $machine is a machine name.
bots-verify-ran-on = Tried on { $machine }
# Under a checked issue: the project's machine was offline, so the bug was tried on this Mac. $machine is a machine name.
bots-verify-ran-on-mac-offline = Tried on this Mac ({ $machine } was offline)

## Classes

# What kind of issue it is: something is broken.
bots-verify-class-bug = Bug
# What kind of issue it is: a new thing is asked for.
bots-verify-class-feature = Feature
# What kind of issue it is: something existing should get better.
bots-verify-class-enhancement = Enhancement
# What kind of issue it is: none of the other kinds.
bots-verify-class-other = Other

## Outcomes

# Outcome of an issue check: the same issue was reported before.
bots-verify-outcome-duplicate = Duplicate
# Outcome of an issue check: the bug happened again when tried.
bots-verify-outcome-reproduced = Reproduced
# Outcome of an issue check: the bug did not happen when tried.
bots-verify-outcome-not-reproduced = Not reproduced
# Outcome of an issue check: the issue does not say enough to try it.
bots-verify-outcome-needs-details = Needs details
# Outcome of an issue check: it was not checked.
bots-verify-outcome-unverified = Not checked
# Outcome of an issue check: it comes from someone outside the project, so no model read it; a maintainer decides.
bots-verify-outcome-needs-maintainer = Needs a maintainer
# Outcome of an issue check: the requested feature fits the goals of the project.
bots-verify-outcome-fits = Fits the goals
# Outcome of an issue check: the requested feature does not fit the goals of the project.
bots-verify-outcome-no-fit = Does not fit
# Outcome of an issue check: the issue is neither a bug nor a feature.
bots-verify-outcome-other = Not a bug or feature
# Outcome of an issue check: the check itself broke.
bots-verify-outcome-failed = Check failed
