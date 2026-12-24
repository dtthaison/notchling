---
kind: fix
---
Notchling uses less memory and processor time. Pictures in Chat are now read at the size they are shown, and the app keeps fewer of them. While nothing changes, delegated jobs, subagents and waiting replies no longer make Notchling look through thousands of files again and again. A session with many delegated jobs no longer keeps the processor busy while it is open. SVG, BMP and TIFF files open in the file panel at their real size, pictures over 32 MB aren't shown, an SVG drawing can no longer make Notchling read other files, and a queued `/clear` is no longer marked unsure when the new session is slow to start.
