### The Inbox card that asks you to turn on the delivery train, or to resume it after a hold.
### The maintainer reviews every change to this file, in every language.

# What the request does: turn on the train for one project. $project is owner/repo.
consent-delivery-train-on = Turn on the delivery train for { $project }. It lands approved pull requests on main until you turn it off.

# What the request does: turn on the train for every project Notchling knows.
consent-delivery-train-on-all = Turn on the delivery train for every project. It lands approved pull requests on main until you turn it off.

# What the request does: resume a held train. $project is owner/repo; $held is why it was held.
consent-delivery-train-resume = Resume the delivery train for { $project }. It was held: { $held }.

# What the request does: turn on the merge switch, so the train may merge without the maintainer. $days is how long the shadow was recorded; $seen, $agree, $disagree and $open count pull requests.
consent-delivery-merge-on = Turn on the merge switch. Pull requests with full evidence merge without you until you turn it off. In the shadow comparison, { $seen } pull requests were seen over { $days } days: { $agree } agree with what you did, { $disagree } disagree, { $open } are still open.

# Says that the numbers of the shadow comparison are for the Full Autonomy level.
consent-delivery-merge-level-full = These numbers are for the Full level.

# Says that the numbers of the shadow comparison are for the Tiered Autonomy level.
consent-delivery-merge-level-tiered = These numbers are for the Tiered level.

# One disagreement in the shadow comparison. $would is yes or no; $because lists the missing evidence; $end is what you did.
consent-delivery-merge-disagreement = Disagreement: { $project } #{ $pull }. Would have merged: { $would }. Missing: { $because }. You: { $end }.

# More disagreements than the card lists. $count is how many are not shown.
consent-delivery-merge-more = { $count } more disagreements are not shown. See notchling delivery shadow.

# What the request does: turn on one GitHub switch for a project. $project is owner/repo; $permission is the switch's name; $detail says what it allows.
consent-delivery-permission-on = Turn on the { $permission } switch for { $project }. { $detail } It stays on until you turn it off.
