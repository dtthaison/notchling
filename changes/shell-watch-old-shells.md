---
kind: fix
---
Stopping a stuck background shell from its card and listing or stopping shells from an agent now find shells that started long before the recent transcript window, using the shell watcher's own cached list instead of rereading full conversations. The watcher also keeps tracking open shells after a file touch or brief missing transcript, avoids rereading unchanged earlier continued-session files, and reads only newly appended bytes on each pass.
