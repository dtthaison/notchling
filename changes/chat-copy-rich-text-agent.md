---
kind: feature
---
Agents can read a message of a Claude Code session as Markdown or as the HTML that Copy puts on the clipboard: `notchling sessions message <session> <message> --format markdown|html --json`. It reads only sessions of the caller's own organization and masks text that is not the caller's own session.
