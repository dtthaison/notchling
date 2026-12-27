## `chat_ops.rs`

`chat.open_file` opens a file in the file panel of Notchling's Chat window (code with line numbers, JSON pretty-printed, JSONL as one row per line, images, Markdown, text).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `chat.open_file` | agent, acts | `{path, session?}` | `{ok: true, path, shown?}` |
| `settings.open` | agent, acts | `{key}` | `{ok: true, key, page, shown?}` |
| `inbox.open` | agent, acts | none | `{ok: true, shown?}` |

`shown: false` is in a reply only when no app follows the `chat` topic, so nothing was opened; `notchling chat open-file`, `notchling settings open` and `notchling inbox open` then say Notchling isn't running and exit 3.

`inbox.open` brings the Chat window to the front with the Inbox open, for a user who asks to see it. It takes nothing, selects no card, answers nothing and marks nothing; a second call leaves the Inbox open and clears the card selected in it. A call from another node is `forbidden`. The daemon publishes `inbox.open` on the `chat` topic with `{}`; the app takes it on its next attention tick (`mac/attention_watch.rs`), so it works while Chat is closed. With no app running nothing opens and the reply says `shown: false`. The command is `notchling inbox open [--json] [--socket <path>]` (`reads/cli.rs`). `protocol/` is unchanged.

`settings.open` opens Settings in the Chat window at the page of one setting and marks its row. `key` must be a key of the settings table (`engine::settings::spec`), else `bad_request` with the same words as `settings.get`; a key Notchling keeps for itself (no page in `engine::settings::pages`, such as `chatWindowFrame`) is `bad_request` too. `page` is the id of the page it opens (`search`, `costs`…). A call from another node is `forbidden`, as for `chat.open_file`. The daemon publishes `settings.open` on the `chat` topic with `{key}`; the app opens Settings (or uses the one open), finds the row's page and marks it. The command is `notchling settings open <key> [--json]` (`settings_cli.rs`). The phone has no Settings sheet, so `protocol/` is unchanged.

`path` must be absolute; the daemon canonicalizes it and it must end at a regular file (a link to one is followed, a folder, pipe or device is `bad_request`), and the reply and the event carry the canonical path. A call forwarded from another node (`ClientKind::Node`) is `forbidden`: it shows a file on this Mac only. `session` is accepted but the file opens in the window's one file panel. The app classifies and reads the file off the main thread (`file_panel::open_regular`: canonicalized, opened non-blocking and checked with fstat, so a pipe or device is never read). The daemon reads nothing: it publishes `chat.open_file` on the `chat` topic (app tier) with `{path, session}` and the app opens the file at its next draw. The `notchling` command is `notchling chat open-file <path> [--session <id>] [--json] [--socket <path>]` (`chat_cli.rs`); a relative path is made absolute from the current folder. Exit codes as the table in the design: 0, 1, 2, 3, 4.
