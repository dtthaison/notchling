---
kind: fix
---

On Windows, a permission rule of Notchling Agent that names a path, such as Read(secrets/**), now matches, and "always" for an edit covers only the folder of that file. An "always" saved there before may name the whole project as Edit(**), and now works: remove it if you didn't mean that.
