---
kind: internal
---
Pull requests run Linux tests with cargo nextest, clippy, deny, fmt and guard; macOS and Windows run on main after the merge. A pull request also runs macOS (on the maintainer's Mac for this repository's branches, on GitHub's runner for a fork) when it changes crates/app/, locales/, assets/, the build or code for one system, and Windows when it changes the build or Unix- or Windows-only code. Phone analysis runs on Linux, and both phone checks pass at once when the phone is untouched.
