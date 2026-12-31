---
kind: fix
---
Log In on a Claude Code account now says what it is doing and how it ended. It first lets Claude Code renew the login and reads the limits at once; only if the login is still expired does it open a sign-in page, and it refuses a sign-in as another account. When the main login and a lane both hold the account, it repairs the one that is expired, main first. An account whose place holds another account's login shows no limits that aren't its own and says who is signed in there, and an expired login of another account in a lane is never saved over yours. While the page waits you can open it again or cancel, and a row with a used-up weekly or 5-hour limit says when it resets.
