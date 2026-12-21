### The six GitHub switches per project: what each lets Notchling's own App or bots do on the forge, the refusal when one is off, and the card that asks the user to turn one on.

## Refusal

# Why an action on the forge was refused. $permission is the switch's name (issues, comment, push, pr, merge or release), $project is owner/repo.
github-permissions-off = The { $permission } switch is off for { $project }. Turn it on in Settings > Autonomy.

## Switch names and what they allow

# Name of the switch that lets the App open and change issues.
github-permissions-issues-title = Open Issues
# What the issues switch allows.
github-permissions-issues-detail = The App may open, label and close issues.
# Name of the switch that lets the App comment.
github-permissions-comment-title = Comment
# What the comment switch allows.
github-permissions-comment-detail = The App may comment on issues and pull requests, and review them.
# Name of the switch that lets the App push branches.
github-permissions-push-title = Push Branches
# What the push switch allows.
github-permissions-push-detail = The App may push agent branches.
# Name of the switch that lets the App open pull requests.
github-permissions-pr-title = Open Pull Requests
# What the pr switch allows.
github-permissions-pr-detail = The App may open and update pull requests.
# Name of the switch that lets the App merge.
github-permissions-merge-title = Merge
# What the merge switch allows.
github-permissions-merge-detail = The App may merge pull requests that have full evidence.
# Name of the switch that lets the App release.
github-permissions-release-title = Release
# What the release switch allows.
github-permissions-release-detail = The App may publish a release.

## Words people may search for

# Search words for the switches page.
github-permissions-search = permission switch github issues comment push pull request merge release

## Card

# The card's title line. $project is owner/repo.
github-permissions-ask-title = Turn on a GitHub switch for { $project }

## Refusal without a project name (an error that has no room for one)

# Why an action on the forge was refused: the issues switch is off.
github-permissions-off-issues = The issues switch is off. Turn it on in Settings > Autonomy.
# Why an action on the forge was refused: the comment switch is off.
github-permissions-off-comment = The comment switch is off. Turn it on in Settings > Autonomy.
# Why an action on the forge was refused: the push switch is off.
github-permissions-off-push = The push switch is off. Turn it on in Settings > Autonomy.
# Why an action on the forge was refused: the pr switch is off.
github-permissions-off-pr = The pr switch is off. Turn it on in Settings > Autonomy.
# Why an action on the forge was refused: the merge switch is off.
github-permissions-off-merge = The merge switch is off. Turn it on in Settings > Autonomy.
# Why an action on the forge was refused: the release switch is off.
github-permissions-off-release = The release switch is off. Turn it on in Settings > Autonomy.

# Why a write to the forge was refused: Notchling has no switch that covers it.
github-permissions-off-unmapped = That write to GitHub is not one Notchling allows.
