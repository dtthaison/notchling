# Rules

Every rule here has an id, a reason and a check. When a check fails, its message starts with the
rule's id. `python3 -m guard rules` runs each check on that rule's own bad example and fails
(`GUARD-RULES`) if a listed rule has no check, a check has no listed rule, or a check stays quiet
on its bad example. Run the guard from the repository root with `PYTHONPATH=tools/guard`.

To add a rule, write its check and a bad example, register a probe in `tools/guard/guard/rules.py`,
and add a row here. Changing this file is a protected change.

The rules that block a merge (`LINT-*`, `GUARD-*`) fail the `guard` job. The rules that send a pull
request to the maintainer (`ZONE`, `CASE-COLLISION`, `CAP-*`, `WEAK-*`) set the `maintainer-gate`
status; the pull request merges only after the maintainer approves its current head, or an earlier commit
when nothing protected changed since.

## Architecture lint

Existing violations sit in `tools/guard/lint-baseline.json`, which can only shrink. A new one fails.

| ID | Rule | Why | Check |
| --- | --- | --- | --- |
| LINT-NO-APPLESCRIPT | No NSAppleScript or osascript | Its notifications show Script Editor's name and icon | `python3 -m guard lint` |
| LINT-QUARANTINE-FILE | `.notchling/quarantine.json`, when the repository has one, is at most 64 KiB and a list of at most 200 entries, each with `test`, `check`, `issue` (a number), `added` and `expires` (dates), and optionally `os` and `evidence` (https links), and no other key | The merge train reads this file to skip flaky tests and to add to it through pull requests; a file it can't read stops both | `python3 -m guard lint` |
| LINT-GPUI-MACOS-ONLY | In the root `Cargo.toml` and `crates/**/Cargo.toml`, `gpui` is a dependency only under `[target.'cfg(target_os = "macos")'.dependencies]` (or its dev and build forms), never under a plain `[dependencies]` or `[workspace.dependencies]`, by any spelling: a dotted key (`gpui.workspace = true`), a quoted key, a `[dependencies.gpui]` table, or a rename (`ui = { package = "gpui" }`); the manifest is read as TOML, not matched line by line | GPUI builds only on macOS for now: Linux needs system libraries CI doesn't install yet and Windows is unverified, so a plain entry breaks the Rust matrix; the other systems get a stub `main` instead | `python3 -m guard lint` |
| LINT-LOCALE-LITERAL | In an area `tools/locale/areas.json` marks as moved, no string literal that reads as words (two letters or more and a space, or a capital then lowercase) outside tests, renders and lines that name an element id, a part name, a log or an attribute | Once an area's words live in `locales/`, a literal added later shows English to every other language | `python3 -m guard lint` |
| LINT-LOCALE-CONSENT | (A warning.) An English message in `locales/` outside `consent.ftl` whose value starts with Allow, Deny, Always Allow, Approve, Pair, Trust, Install or Sign In | Words that grant or refuse something are translated only after the maintainer reads them, and `consent.ftl` is where that happens | `python3 -m guard lint --warnings` |
| LINT-FILE-SIZE | Files stay under 1,000 lines (generated exemptions cover `crates/protocol/src/generated.rs`, `apps/flutter/lib/core/protocol/generated.dart`, `crates/locale/src/generated/` and `apps/flutter/lib/l10n/`) | Big files are hard to review and for an agent to hold whole; nobody reads or splits what a generator writes, and a mark any file could carry would be a bypass | `python3 -m guard lint` |
| LINT-FILE-SIZE-WARN | Files over 600 lines should be split (a warning, not a failure; generated files are exempt) | A nudge before a file reaches the hard limit | `python3 -m guard lint --warnings` |
| LINT-LOG-NO-TEXT | In `crates/events/src/kinds/**`, no `String`, `str`, `Value` or `Vec<u8>` in code; and no `impl … LogField for` in any `crates/**/*.rs` file except `crates/events/src/field*.rs` | A log kind holds no free text: its fields come from the closed list of types in `field.rs`, and only those implement `LogField`, so a text field does not compile and no other file can add a type that holds one | `python3 -m guard lint` |
| LINT-LOG-ONE-WRITER | No `eprintln!`, `println!`, `eprint!`, `print!`, `tracing::` or `log::` macro, and no `use tracing::` or `use log::`, in `crates/*/src/**` outside inline test modules (from a `#[cfg(test)]` line followed by `mod name {` to the end of the file), test files (`*_tests.rs`, `tests_*.rs`, `tests.rs`, `testutil.rs`, `test_support.rs`), `crates/events/`, and the files whose output is the command line's or a tool's (`clients.rs`, `pages_cli.rs`, `vault_cli.rs`, `delegate_cli.rs`, `settings_cli.rs`, `shells_cli.rs`, `machines_cli.rs`, `service.rs`, `lib.rs` and `main.rs` of `crates/notchlingd/src/`; `crates/app/src/mac/render.rs`, `mac/bench.rs` and `chat/view/list_probe_run.rs`, whose output tests read; `crates/embed/src/main.rs`, the bench's report). Today's uses are in the lint baseline, which only shrinks | One writer keeps the log typed and free of text: a stray print is an untyped, unfiltered record that skips the registry, its privacy rules and its retention | `python3 -m guard lint` |
| LINT-NO-UNBOUNDED-WAIT | In `crates/notchlingd/src/` and `crates/engine/src/`, outside test files and inline test modules: no `.recv()` (not `.recv().await`), no `.join()` with no argument, no Condvar `.wait(guard)` or `.wait_while(`, and no `UnixStream::connect`, `UnixStream::pair`, `TcpStream::connect` or `.accept()` in a file that never sets a read timeout, non-blocking mode or polls. Use `recv_timeout`, `wait_timeout` and `set_read_timeout`. A wait that may stay (an idle worker, a join at shutdown) is listed by path and line text, with its reason, in `tools/guard/unbounded-wait-allow.json` | A test helper's wait without a deadline hung a build 13 hours at 0% CPU and nothing noticed | `python3 -m guard lint` |
| LINT-CLAUDE-FILE-PARSE | In `crates/**/*.rs`, outside test files, inline test modules and `crates/engine/src/guard/` (Notchling's own file), a file that names a file Claude Code rewrites in place (`state.json`, the keys `"respawnFlags"` or `"inFlight"`, or `.join("sessions")` with `.json`) has no strict serde_json parse at all: no `serde_json::from_slice`, `from_str` or `from_reader` (also `serde_json::de::from_*`, and a bare or `de::` call when the file imports it from `serde_json`), whatever else the file uses. Read such a file with `parse_object` or `parse_leading` (`crates/engine/src/sessions/jobs.rs`); a strict parse of other data goes in a file that names none, or is listed by path and line text, with its reason, in `tools/guard/claude-file-parse-allow.json`. A helper that is handed the path by its caller is not seen | Claude Code rewrites `sessions/<pid>.json` and `jobs/<id>/state.json` in place, and a shorter rewrite can leave stray closing braces after the object; a strict parse then reads the file as missing, which a chat took for "nothing in flight" | `python3 -m guard lint` |
| LINT-TEST-REAL-STATE | In test code (files named `*_tests.rs`, `tests_*.rs`, `tests.rs`, `testutil.rs`, `test_support.rs`, anything under a `tests/` folder, and a `#[cfg(test)] mod` in other files) in `crates/**/*.rs`: no `SystemSecurity` (the real `/usr/bin/security` runner), no `Command::new` of `security`, `/usr/bin/security`, `SECURITY`, `KEYCHAIN_PROGRAM`, `ssh` or `gh`, and no `home_dir()`, `BaseDirs::new`, `UserDirs::new` or `env::var("HOME")` read within six lines of `.claude`, `.codex` or `.gemini`. Tests take a temp root and a fake runner (`MemoryKeychain`, a scripted runner). A string that only names `/usr/bin/security` (a parser test) is fine. The baseline in `tools/guard/lint-baseline.json` holds none | A test run that reaches the real Keychain, a real login, ssh, `gh` or the real `~/.claude`, `~/.codex` or `~/.gemini` can prompt, sign someone out or change their config | `python3 -m guard lint` |
| LINT-NO-COMMENTS | No comment in Rust under `crates/`, Dart under `apps/flutter/lib` and `apps/flutter/test`, Python and shell under `tools/`, or a root `.sh` file, doc comments and docstrings included. Generated files, `SAFETY:` comments, license lines and the markers `tools/strip_comments.py` keeps (`noqa`, `ignore:`, `shellcheck` and the like) stay. The same scan as `python3 tools/strip_comments.py --check`, so a change it would rewrite fails | Why code is the way it is goes in the notes, and a comment drifts from the code it describes | `python3 -m guard lint` |

## Capabilities

A new use of a powerful API sends the pull request to the maintainer, wherever the file is.

| ID | Rule | Why | Check |
| --- | --- | --- | --- |
| CAP-PROCESS | Starting a process or opening a file or app needs the maintainer | A process runs with the user's full rights | `python3 -m guard gate` |
| CAP-PTY | Opening a pty needs the maintainer | A pty drives a real terminal session | `python3 -m guard gate` |
| CAP-APPLESCRIPT | AppleScript needs the maintainer | It can control other apps | `python3 -m guard gate` |
| CAP-DYNAMIC | `dlsym`, `dlopen` and symbol renaming need the maintainer | They reach any API without naming it, which hides it from the other capability checks | `python3 -m guard gate` |
| CAP-NETWORK | Network access needs the maintainer | Data leaves the machine | `python3 -m guard gate` |
| CAP-KEYCHAIN | Keychain and keyring access need the maintainer | Logins and the Secret Vault live there | `python3 -m guard gate` |
| CAP-FILEWRITE | Writing, moving or deleting files needs the maintainer | A write can reach the user's real config or data | `python3 -m guard gate` |
| CAP-BINARY | A binary change to a code file needs the maintainer | A binary file hides its lines from review | `python3 -m guard gate` |
| CAP-OBSCURE | A line with more `*/` than any real one has needs the maintainer | It can hide code from the check that reads comments | `python3 -m guard gate` |

## Weakening tests

| ID | Rule | Why | Check |
| --- | --- | --- | --- |
| WEAK-TEST-EDIT | Editing, deleting or renaming an existing test, fixture or golden needs the maintainer | What already proves the app works is only changed on purpose | `python3 -m guard gate` |
| WEAK-SKIP | Adding a skip or a hook that changes how tests run needs the maintainer | A skipped test proves nothing | `python3 -m guard gate` |
| WEAK-UNICODE | Invisible, bidirectional or control characters need the maintainer | They make code read differently from what runs | `python3 -m guard gate` |

## The line

| ID | Rule | Why | Check |
| --- | --- | --- | --- |
| ZONE | A change outside the auto-merge zone needs the maintainer | Only named safe areas merge without him (`tools/guard/zones.json`) | `python3 -m guard gate` |
| CASE-COLLISION | A new path whose name equals another's once case is ignored is refused | A Mac checkout keeps only one of the two, so one file silently replaces the other | `python3 -m guard gate` |
| GUARD-SCHEMA-BUMP | A change that adds or removes a `CREATE` statement (table, index, view or trigger) in `crates/engine/src/store.rs` must also raise `const SCHEMA` there | `migrate` skips its batch when the database is already at `SCHEMA`, so a new table without a new number never reaches existing users (#112, 2.2.0) | `python3 -m guard gate` (a PR that changes the tables without the number needs the maintainer) |

## The guard itself

| ID | Rule | Why | Check |
| --- | --- | --- | --- |
| GUARD-CODEOWNERS | `.github/CODEOWNERS` is exactly what `zones.json` generates | The zone and the code owners must never disagree | `python3 -m guard codeowners --check` |
| GUARD-PINS | Every workflow action is pinned to a commit SHA and from an allowed repository | A tag can be moved to other code after review; a SHA can't | `python3 -m guard pins` |
| GUARD-RULESETS | The rulesets in `.github/rulesets/` say what the guard relies on, and every required check is a job | A loosened ruleset, or a check that never runs, would stop the guard from guarding | `python3 -m guard rulesets` |
| GUARD-BASELINE | The lint baseline only shrinks | A baseline that grows hides new violations | `python3 -m guard gate` (a PR whose baseline grew needs the maintainer); `python3 -m guard lint` (refuses to overwrite it) |
| GUARD-PROVIDER-GAPS | `crates/engine/src/contract/gaps.json` and `unwired.json` only shrink | A new gap or an unwired cell is a capability missing without anyone deciding it | `python3 -m guard gate` (a PR where either grew needs the maintainer) |
| GUARD-PREVIEW | A `changes/*.md` fragment that is not `kind: fix` or `kind: internal` (so `feature`, `breaking` or unreadable) and names a tool while `gaps.json` lists a gap for it in `session.new`, `turn.send`, `session.remove` or `account.manage` must contain the whole word "preview" (any case; "previews" or "previewed" do not count). The front matter is read by `tools/release/fragments.py` | A tool with open gaps in what the user meets first is a preview, and the release notes must not present it as a full provider | `python3 -m guard gate` (a PR with such a fragment needs the maintainer) |
| GUARD-AGENT-PATH | Every op in `wire.rs`'s `mod ops` is in `crates/notchlingd/tests/golden/agent-paths.json` exactly once (a command's op, or planned, user-only or internal with its fields); the planned, user-only and internal lists only shrink; every file under `docs/superpowers/specs/` (subfolders too) is named `YYYY-MM-DD-name.md`, and one dated 2026-11-21 or later has an `## Agent path` section that names a `notchling` command (in backticks or a fenced block) and an op that is in `wire.rs` or `planned`, anywhere in the section, or a line that starts `No agent path:` with an internal reason; every command of `agent-paths.json` is a row of `commands.rs` and the other way round | A feature or op without its agent path (or a decision that it has none) leaves agents with a UI they can't use | `python3 -m guard agentpaths` and `python3 -m guard gate` (a PR where planned, user-only or internal grew needs the maintainer) |
| GUARD-CLAUDE-MD | The only tracked `CLAUDE*.md` is the root `CLAUDE.md`, and it holds exactly `@AGENTS.md` | Agent instructions live in `AGENTS.md`; a second file is an instruction source nobody reviews | `python3 -m guard claudemd` |
| GUARD-FEATURE-MAP | Every folder under `crates/*/src/` is named in `docs/feature-map.md`, in full or as `src/<folder>/` in its crate's row | The map is where an agent finds a feature's code, tests and zone; a folder missing from it is code nobody can find that way | `python3 -m guard featuremap` |
| GUARD-PROTOCOL-GEN | The Rust and Dart types in `crates/protocol/src/generated.rs` and `apps/flutter/lib/core/protocol/generated.dart` are exactly what `tools/protocol/gen.py` writes from `protocol/agentconsole.v1.schema.json` | A hand-edited or stale generated file lets the Mac, the phone and the Rust app disagree about the wire | `python3 tools/protocol/gen.py --check` |
| GUARD-PROTOCOL-ADDITIVE | `protocol/agentconsole.v1.schema.json` only grows. Against the committed snapshot `protocol/agentconsole.v1.contract.json`, and against the schema at the merge-base with `origin/main` (or `main`) when git has one: no property, `$defs` entry, op (`const`), `enum` value or `oneOf`/`anyOf` variant removed or renamed, no type or other constraint changed, and no property newly `required`. Wording (`description`, `title`, `version`) may change. Adding is fine. After an addition merges, `python3 -m guard protocol --update` moves the snapshot forward; it refuses a schema that is not additive | Paired phones and older Macs read the same wire, and a removed or retyped field breaks them with no error on the Mac | `python3 -m guard protocol` (also run by `python3 -m guard lint`) |
| GUARD-LOCALE-GEN | The Rust modules in `crates/locale/src/generated/` and the other configured outputs exactly match what `tools/locale/gen.py` writes from `locales/` | A hand-edited or stale generated file lets the app show words no translator wrote | `python3 tools/locale/gen.py --check` |
| GUARD-LOCALE-SUBSET | Every `.ftl` file under `locales/` stays inside the Fluent subset the generator reads: no attributes, nested or exact-number selects, message references or functions but `NUMBER()`, one-line values | A construct the Rust runtime and the phone read differently shows different words on the Mac and the phone | `python3 tools/locale/gen.py --check` |
| GUARD-LOCALE-MATCH | A translation uses the same variables as the English message, and plural selectors only where English has them | A missing or extra variable shows a blank or a raw placeholder in the user's language | `python3 tools/locale/gen.py --check` |
| GUARD-RULES | Every rule listed here has a check that fires on its bad example, and every check is listed | A rule without a working check is only a wish | `python3 -m guard rules` |
