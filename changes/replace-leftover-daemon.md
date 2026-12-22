---
kind: fix
---
When a daemon from a deleted copy of Notchling is still running, the app now stops it and starts its own, and if something else holds the daemon's socket it says what and what to do. The switches you had on are now remembered in your Keychain instead of a settings file: after this update Notchling asks once which ones to turn on, and Settings says when a choice couldn't be saved. A switch turned off from anywhere stays off.
