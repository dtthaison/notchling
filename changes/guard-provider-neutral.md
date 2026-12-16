---
kind: feature
---
Guard checks keep Notchling provider-neutral: a new branch on a tool name outside that tool's own files, or a new direct GitHub call outside the GitHub adapter, fails `guard lint`; today's ones are counted in a baseline that only shrinks.
