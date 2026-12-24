---
kind: fix
---

Notchling Agent no longer forgets what you asked for when it shortens a long conversation. Your latest messages are kept word for word next to the summary. A model that answers the summary request with a tool call written as text is asked once more, and if it does it again the conversation stays as it was. Such calls from DeepSeek models now also run as tool calls in normal answers (Fixes #669).
