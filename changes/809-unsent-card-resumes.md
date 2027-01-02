---
kind: fix
---

Send on the "Messages Not Sent" card now works when the session is stopped: the button says Resume and Send, and one press wakes the session once and sends the messages in order. The card counts every message, and a press sends or discards only what the card showed: if the messages changed since, nothing is done and a new card comes. A message the session never read is sent; one that may already be in the session is not, and the card says so. If sending fails, or a message still waits after 30 minutes (a running turn doesn't count), the card comes back with the reason first, and you can read all of it. (#809)
