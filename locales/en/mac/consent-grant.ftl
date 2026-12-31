### The Inbox card that asks you to let a Builder work on a project, to mark a machine, to skip the plan approval or to replay past issues. The maintainer reviews every change to this file, in every language.

## What a grant lets the bot do

# Names the bot a grant is for. $bot is the bot's name.
consent-grant-bot = For the bot { $bot }
# What the bot may use. $tools is a list of tool names.
consent-grant-tools = It may use { $tools }
# The grant gives the bot no tools.
consent-grant-no-tools = It uses no tools
# Where the bot may change files. $paths is a list of paths.
consent-grant-paths = It may change files in { $paths }
# The grant lets the bot change no file.
consent-grant-no-paths = It changes no files
# What the bot may run. $commands is a list of commands.
consent-grant-commands = It may run { $commands }
# The grant lets the bot run no command.
consent-grant-no-commands = It runs no commands
# The bot may reach the network.
consent-grant-network = It may use the network
# The bot has no network.
consent-grant-no-network = It has no network
# What Notchling may do on GitHub for the bot. $actions is a list of actions.
consent-grant-publish = Notchling may { $actions } for it on GitHub
# Notchling does nothing on GitHub for the bot.
consent-grant-no-publish = Notchling publishes nothing for it
# One thing Notchling may do on GitHub: push the bot's branch.
consent-grant-publish-push = push its branch
# One thing Notchling may do on GitHub: open a draft pull request.
consent-grant-publish-draft-pr = open a draft pull request
# One thing Notchling may do on GitHub: mark a pull request ready for review.
consent-grant-publish-ready = mark the pull request ready
# One thing Notchling may do on GitHub: file an issue.
consent-grant-publish-issue = file issues
# One thing Notchling may do on GitHub: file a sub-issue.
consent-grant-publish-child = file sub-issues
# One thing Notchling may do on GitHub: set a label.
consent-grant-publish-label = set labels
# One thing Notchling may do on GitHub: remove a label.
consent-grant-publish-unlabel = remove labels
# One thing Notchling may do on GitHub: write the status comment on the issue.
consent-grant-publish-comment = write a status comment
# The checks of the bot's work run on a machine marked for them, or on this Mac when there is none.
consent-grant-checks = Its checks run on a machine marked for checks, else on this Mac
# No checks run for the bot's work.
consent-grant-no-checks = No checks run for it
# The model that writes. $model, $tool and $effort name it.
consent-grant-writer = It writes with { $model } in { $tool } at { $effort }
# The model that takes over when the first one fails. $model, $tool and $effort name it.
consent-grant-step-up = When that fails, it steps up to { $model } in { $tool } at { $effort }
# When the grant ends. $date is a day such as Dec 12.
consent-grant-ends = This lasts until { $date }
# A list that was cut. $list is the names shown; $count is how many more there are.
consent-grant-more = { $list } and { $count } more

## Machine marks

# What the request does: let a machine run the Builder's checks. $node is the machine's name.
consent-grant-mark-on-checks = Marks the machine { $node } to run the Builder's checks
# What the request does: let a machine run the bots' models. $node is the machine's name.
consent-grant-mark-on-model = Marks the machine { $node } to run the bots' models
# What the request does: make a machine the one that publishes to GitHub. $node is the machine's name.
consent-grant-mark-on-publish = Marks the machine { $node } to publish to GitHub
# What the request does: stop a machine from running the Builder's checks. $node is the machine's name.
consent-grant-mark-off-checks = Stops the machine { $node } from running the Builder's checks
# What the request does: stop a machine from running the bots' models. $node is the machine's name.
consent-grant-mark-off-model = Stops the machine { $node } from running the bots' models
# What the request does: stop a machine from publishing to GitHub. $node is the machine's name.
consent-grant-mark-off-publish = Stops the machine { $node } from publishing to GitHub
# How many jobs a marked machine takes at once. $count is a number.
consent-grant-mark-at-once = { $count ->
    [one] It takes 1 job at once
   *[other] It takes { $count } jobs at once
}

## Plan shortcut and replay

# What the request does: let small plans skip your approval. $project is the project's name.
consent-grant-shortcut-on = Small plans in { $project } go to the Builder without your approval
# What the request does: make every plan wait for your approval. $project is the project's name.
consent-grant-shortcut-off = Every plan in { $project } waits for your approval
# What the request does: run the Builder on a set of past issues. $set is the set's name.
consent-grant-replay = Runs the Builder on the set { $set } of past issues. Nothing is published.
# How many past issues a replay covers. $count is a number.
consent-grant-replay-items = { $count ->
    [one] It covers 1 issue
   *[other] It covers { $count } issues
}
