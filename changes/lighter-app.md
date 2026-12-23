---
kind: fix
---
Notchling uses less memory and processor time. Pictures in Chat are now read at the size they are shown, and the app keeps fewer of them. While nothing changes, delegated jobs, subagents and waiting replies no longer make Notchling look through thousands of files again and again. SVG, BMP and TIFF files open in the file panel at their real size, pictures over 32 MB and very large SVG drawings aren't shown, and a queued `/clear` is no longer marked unsure when the new session is slow to start.
