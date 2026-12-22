---
kind: fix
---
When a daemon from a deleted copy of Notchling is still running, the app now stops it and starts its own, and if something else holds the daemon's socket it says what and what to do. The switches you had on are now remembered in your login Keychain instead of a settings file: after this update Notchling asks once which ones to turn on, and Settings says when it can't remember them. A switch turned off from anywhere stays off, with two exceptions: the app turns it back on if you turned it off with the app closed and the daemon restarted before you opened the app again, or if you quit the app while the Keychain was still waiting for your password.
