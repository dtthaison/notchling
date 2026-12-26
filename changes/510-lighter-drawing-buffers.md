---
kind: fix
---
Notchling uses less memory on Apple silicon Macs: a window no longer keeps the large buffer it smooths curves and lines in once they are drawn, about 13 MB for a window of 1,000 by 800 pixels. (Part of #510)
