### The Inbox card where an agent asks to change a message queued for another session.
### The maintainer reviews every change to this file, in every language.

# Inbox title of a request to edit a queued message. $who is the agent asking, $name is the session the message waits for.
consent-outbox-title-edit = { $who } asks to edit a message queued for { $name }
# Inbox title of a request to remove a queued message. $who is the agent asking, $name is the session the message waits for.
consent-outbox-title-remove = { $who } asks to remove a message queued for { $name }
# Inbox title of a request to hold a queued message so it isn't sent yet. $who is the agent asking, $name is the session the message waits for.
consent-outbox-title-hold = { $who } asks to hold a message queued for { $name }
# Inbox title of a request to let a held message be sent. $who is the agent asking, $name is the session the message waits for.
consent-outbox-title-release = { $who } asks to let a held message go to { $name }
# Inbox title of a request to send a message that didn't go through again. $who is the agent asking, $name is the session.
consent-outbox-title-resend = { $who } asks to send a message to { $name } again
# Inbox title of a request to discard every message queued for a session. $who is the agent asking, $name is the session.
consent-outbox-title-discard = { $who } asks to discard the messages queued for { $name }
# Card line: the message the request is about. $name is the session it waits for, $text is its first line, cut short.
consent-outbox-message = Message to { $name }: { $text }
# Card line: what an edit changes. $old is the message now and $new the text it would become, both cut short.
consent-outbox-edit = Edit it: { $old } → { $new }
# Card line: the message would be taken out of the queue and never sent.
consent-outbox-remove = Remove it from the queue. It is never sent.
# Card line: the message would wait until someone lets it go.
consent-outbox-hold = Hold it. It waits until it is let go.
# Card line: a held message would be sent when the session is ready.
consent-outbox-release = Let it go. It is sent when the session is ready.
# Card line: a message that didn't go through would be tried again.
consent-outbox-resend = Send it again.
# Card line: every message queued for a session would be thrown away. $count is how many wait now, $name is the session and $text the first line of the first one, cut short.
consent-outbox-discard = Discard the { $count } messages queued for { $name }, starting with: { $text }
