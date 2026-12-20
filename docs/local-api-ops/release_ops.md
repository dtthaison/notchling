## `release_ops.rs`

The release path after a batch lands: the smoke record, cutting a Beta and promoting it to Stable. One group (`ReleaseOps`) over a `Runner` (`tools/release/release.py` in the daemon, a fake in tests) and `Cards` (the Inbox in the daemon, a fake in tests). Nothing here publishes from a test.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `release.smoke.record` | agent | `{version, result: pass\|fail, machine, build?: beta\|main, project?}` | `{recorded, offered}`; keeps one smoke record (`build` defaults to `beta`). A passing `main` record for a project the train landed a batch in, with the release switch on, raises the Inbox card Cut Beta once and sets `offered`. |
| `release.smoke.status` | agent | `{version?}` | `{switchOn, records, canPromote?, why?}`; newest first. With `version`, `canPromote` says whether the newest Beta-build record for it passed, and `why` is `no_smoke_record` or `smoke_failed`. |
| `release.cut` | agent | `{version, project}` | `{asked, id, version, project}`; refused with `switch_off` while the release switch is off. It raises an Inbox card and cuts nothing: only the user pressing Cut Beta runs `tools/release/release.py <version> --push --open-pr`, and the press is refused again if the switch went off since. |
| `release.promote` | agent | `{version}` | `{promoted, version, smoke, output}`; refused with `switch_off`, `no_smoke_record` or `smoke_failed`. A pass on the `main` build never counts. The Stable step itself has no runner on this Mac yet, so the daemon's runner refuses it with a plain message. |
| `release.switch.on` | app | `{}` | `{on: true}`; only the user turns it on. |
| `release.switch.off` | agent | `{}` | `{on: false, changed}`; any agent may. |

The record lives in the `daemon/release-smoke` doc (`crates/engine/src/release/smoke.rs`, newest 200 kept). The switch, like the daemon's other switches, is off at every start. `notchling release smoke run` is not an op: it builds the arguments of `notchling dispatch <machine> --tool shell --command "sh tools/release/smoke.sh <version>"`, so the user says yes on dispatch's card. The batch landed event is the train's `Notices::landed`, fanned out to the Inbox notice and to `ReleaseOps`, which remembers the project until a passing `main` smoke record arrives.
