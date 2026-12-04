# Printed after a delegated job is retried. The account is an opaque identifier.
delegate-quota-retried = Retried once on account { $account } after hitting a quota limit.

# Appended to the quota error when no eligible account has room. The list contains opaque account identifiers.
delegate-quota-tried = Tried accounts { $accounts }.

# Returned to a local API client when its quota report has invalid fields.
delegate-quota-invalid = The delegate quota report is invalid.

# Name of Codex in the delegation messages.
delegate-tool-codex = { -brand-codex }

# Name of Antigravity in the delegation messages.
delegate-tool-agy = { -brand-antigravity }

# Name of Claude in the delegation messages.
delegate-tool-claude = { -brand-claude }

# Refusal of a delegated job when the user turned the tool off. { $tool } is the tool's name.
delegate-tool-off = { $tool } is off for delegated work in Settings → Delegation.

# Note printed with a model pick or a model list that leaves out a tool the user turned off. { $tool } is the tool's name.
delegate-tool-off-note = { $tool } is off for delegated work in Settings → Delegation, so it is not picked.

# Said with the refusal, to an agent whose delegated job was refused. { $tool } is the tool's name; { $command } is a command, keep it as it is.
delegate-tool-off-ask = To turn { $tool } back on, ask the user, or request it with `{ $command }`; the user answers on a card in Notchling.
