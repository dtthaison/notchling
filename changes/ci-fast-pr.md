---
kind: internal
---
Pull requests run Linux tests with cargo nextest, clippy, deny, fmt and guard; macOS and Windows run on main and in a merge group, and macOS also runs on a pull request that changes the build or the macOS system layer. Phone checks run on Linux and pass at once when the phone is untouched.
