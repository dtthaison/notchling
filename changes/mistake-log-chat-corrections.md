---
kind: feature
---
The mistake log can count the corrections you repeat in chat. When it is on for a project (off by default; an agent asks with `notchling checks corrections on <path> --reason <text>`, and you say yes on a card), Notchling looks each hour at what you typed right after an agent's turn, keeps only messages that read like a correction, and has the model of the read role sort up to 40 of them a day into short labels, like "commands go in fenced code blocks". A label that comes back 5 times in 2 sessions offers to become a check, like any other repeated mistake. Only the label is kept, never your text. `notchling checks corrections` shows the setting and today's count, and `notchling checks mistakes --source correction` lists what it found.
