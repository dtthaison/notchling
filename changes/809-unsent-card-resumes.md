---
kind: fix
---

Send on the "Messages Not Sent" card now works when the session is stopped: the button says Resume and Send, and one press wakes the session once and sends the messages in order, with any earlier ones that were in the way. A message that may already be in the session is never sent again by this button, and the card says so. If sending fails, or a message still waits after 30 minutes, the card comes back with the reason first, and you can read all of it. (#809)
