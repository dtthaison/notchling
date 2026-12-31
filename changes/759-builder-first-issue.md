---
kind: fix
---
The Builder can now finish a pull request that needs a second push. After a red check it pushes its fix to the same branch, and it never replaces a commit it did not make. When the Secret Vault is off, its key is not allowed yet, or GitHub cannot be reached, the item waits with that reason and starts again by itself; this no longer counts as a failure. A stuck item goes on where it stopped when you queue its issue again. A short GitHub error no longer ends the wait for checks, one early green check is no longer enough, and restarting Notchling no longer repeats a finished review or counts a cut-off run.
