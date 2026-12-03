### Issues that agents open for a project: the Inbox card that asks before one is queued for the Builder, and the policy picker on the Bots board.

## The card

# Title of the Inbox card for an issue an agent opened. The user decides whether the Builder may work on it.
bots-issue-card-title = Queue for the Builder?
# The line under the title. $repo is owner/name, $number is the issue number, $title is its title, $why says why it waits for the user.
bots-issue-card-detail = { $repo } #{ $number }: { $title }. { $why }
# Why the card appears: the policy of the project asks first.
bots-issue-why-ask = Your policy for this project asks first.
# Why the card appears: the issue names files that only the user changes (settings, accounts, the agent guides).
bots-issue-why-protected = It touches files only you change.
# Why the card appears: the policy allows small issues, but this one came without a reproduction.
bots-issue-why-no-repro = It has no reproduction.
# Why the card appears: the policy allows small issues, but the agent did not call this one small.
bots-issue-why-not-small = The agent did not call it small.
# Why the card appears: the policy allows small issues, but the agent that opened this one could not be identified.
bots-issue-why-unverified = The agent that opened it could not be identified.
# Why the card appears again: adding the queue label on GitHub failed.
bots-issue-why-label = The label could not be added. Try again.
# Button on the card: queues the issue for the Builder. One action, so keep it short.
bots-issue-allow = Queue It
# Button on the card: leaves the issue open and does not queue it. One action, so keep it short.
bots-issue-deny = Leave It
# Heading put above the reproduction in the issue text on GitHub.
bots-issue-repro-heading = ## Reproduction

## The policy picker

# Label of the picker on a project of the Bots board: what agents may do when they open an issue.
bots-issue-policy-title = Issues Agents Open
# Choice: every issue an agent opens waits for the user on an Inbox card. The default.
bots-issue-policy-ask = Ask
# Choice: a small issue with a reproduction is queued for the Builder at once, and any other waits on a card.
bots-issue-policy-small = Small Ones on Their Own
# Choice: agents may not open issues.
bots-issue-policy-off = Off
# Tip of the Ask choice.
bots-issue-policy-ask-tip = Every issue an agent opens waits for your answer
# Tip of the Small Ones on Their Own choice.
bots-issue-policy-small-tip = Small issues with a reproduction go to the Builder at once; the rest wait for your answer
# Tip of the Off choice.
bots-issue-policy-off-tip = Agents may not open issues
