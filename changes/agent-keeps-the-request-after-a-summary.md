---
kind: fix
---

Notchling Agent no longer forgets what you asked for when it shortens a long conversation. Your first request and your latest messages are kept word for word next to the summary, as far as the model's window allows, with known secrets masked. A model that answers the summary request with a tool call written as text is asked once more, and if it does it again the conversation stays as it was and no new summary is tried in that turn. Such calls from DeepSeek models now also run as tool calls in normal answers. A call written as text that was cut off before its end is never run, and one quoted in code is only text (Fixes #669).
