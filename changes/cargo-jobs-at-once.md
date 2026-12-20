---
kind: feature
---

Checks that build with cargo now take turns on this Mac. Before, several worktrees ran cargo together and shared the cores, so each run took about three times as long and some ran out of time. Now one run goes at a time and the others wait their turn, in order. A waiting run says which worktree it waits for in `notchling checks gate status` and in the Stop hook's message, and its time limit starts only when it begins. A run whose session ended or whose worktree was removed leaves the line. Checks without cargo (guard lint, fmt, python) never wait. `notchling checks queue` shows who runs and who waits. Cargo Jobs at Once in Settings (1 to 4, default 1) sets how many run together.
