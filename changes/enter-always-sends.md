---
kind: fix
---
Enter in Chat's reply box no longer does nothing while another request is on its way. A request in one session never holds up another. A message typed while an earlier one is being sent, or right after a model change or Stop, waits and goes next. If a reply fails, it and the messages waiting behind it go back to the box. Stop works while a reply is being sent.
