### The Inbox card that asks you to allow a change to Semantic Search: downloading or removing a model, or changing its settings.
### The maintainer reviews every change to this file, in every language.

# What the request does: download a model for Semantic Search. $model is the model's name; $download is how many MB come down; $kept is how many MB stay on the disk.
consent-model-download = Download { $model }: { $download } MB to fetch, { $kept } MB kept on this Mac

# What the request does: delete a Semantic Search model from this Mac, its files and the search data made with it. $model is the model's name; $size is how many MB it keeps on the disk.
consent-model-remove = Remove { $model } from this Mac: { $size } MB of files and its search data

# One change on the card: Semantic Search itself goes on or off. $from and $to are consent-model-on or consent-model-off.
consent-model-search = Semantic Search: { $from } → { $to }

# One change on the card: indexing by meaning pauses or resumes. $from and $to are consent-model-running or consent-model-paused.
consent-model-indexing = Indexing by meaning: { $from } → { $to }

# One change on the card: how far back sessions are indexed. $from and $to are consent-model-range-two-weeks, consent-model-range-month or consent-model-range-all.
consent-model-range = Sessions indexed: { $from } → { $to }

# A value in consent-model-search: Semantic Search is on.
consent-model-on = on

# A value in consent-model-search: Semantic Search is off.
consent-model-off = off

# A value in consent-model-indexing: indexing runs in the background.
consent-model-running = running

# A value in consent-model-indexing: indexing is paused.
consent-model-paused = paused

# A value in consent-model-range: the last 14 days.
consent-model-range-two-weeks = the last 14 days

# A value in consent-model-range: the last 30 days.
consent-model-range-month = the last 30 days

# A value in consent-model-range: every session on disk.
consent-model-range-all = everything
