## `pages_ops.rs`

E7 in the daemon: the pages library and the session index as agent-tier read ops (Milestone 5).
Reads always work, whatever the `acting` switch says; nothing here acts or writes the library
(`notchling hook` does, in its own process: `hook_pages.rs`).

| Op | Args | Reply |
| --- | --- | --- |
| `search.query` | `{text?: string, limit?: int, kind?: string, since?: number\|string, corpora?: [string], filter?: Filter, mode?: "text"|"hybrid"|"semantic"}` | `{"pages": [Page], "sessions": [Session], "indexing": bool, "indexedSince": number|null, "refreshing": bool, "disabled": [string], "dropped": [string], "truncated"?: true, "semantic"?: {"state": string, "coverage": {"chunks": int, "vectors": int}}, "settings"?: [{"id": string, "score": number}]}` (with `mode` other than `text` a row has `match`: `text`, `semantic` or `both`; a page found by its body also has `snippet` and `highlights`; an agent reply also has `organization`, `masked`, `window_days`) |
| `embed.status` | `{}` | `{"state": string, "fetch": [{"model": string, "state": "downloading"|"ready"|"failed"|"cancelled"|"absent", "bytes": int, "total": int, "error"?: string}], "models": [{"id": string, "present": bool, "verified": bool}], "corpora": [{"corpus": string, "docs": int, "chunks": int, "embedded": {model: int}}], "paused": bool, "budget": {"cpu_ms": int, "wall_ms": int, "paused": "no"|"user"|"low_power"|"thermal"}, "error": string|null, "backlog": int, "stored": int, "organization"?: string}` (`organization` only to an agent, which gets no `corpora`, `backlog` or `stored`; `verified` is always `false` for now and reserved) |
| `embed.settings` | `{docs: [{id: string, text: string}]}` | `{"stored": int}` (app tier; the app hands over its settings text to embed, at most 200 docs of 4000 characters; replaces the last set and wakes the embed worker. With a `consentId` it is instead the yes to an `embed.request_settings` card: `{on?, paused?, range?, consentId}` exactly as the card's `change.apply.args`, and the daemon writes those settings) |
| `embed.remove` | `{model: string}` | `{"removed": bool}` (app tier; cancels that model's download, drops its vectors, unloads it and deletes its folder `models/<folder>` when the manifest lists it. An agent asks with `embed.request_remove`; the app calls this with the card's `consentId` on a yes) |
| `embed.fetch` | `{model: string}` | `{"state": "downloading"}` (app tier, never an agent on its own: a download is the user's to agree to, so an agent asks with `embed.request` and the app calls this with the card's `consentId` on a yes. Answers at once; `forbidden` with `reason: "semantic_off"` and "Turn on Semantic Search first." while the switch is off; a model the manifest does not list is `bad_request`. A second call for the same model starts nothing and answers the same. One thread per model downloads the manifest's files over https to `models/<folder>/*.part`, checks size and SHA-256, renames, and for `static-mrl` converts the table with `notchling-embed convert-static` and deletes `table-f32.safetensors`; at most one `embed.changed` a second) |
| `embed.fetch.cancel` | `{model: string}` | `{"cancelled": bool}` (app tier; stops that download and keeps the `.part` file for a later resume; false when nothing was running. An agent uses `embed.request_cancel`) |
| `embed.refresh` | `{}` | `{}` (app tier; re-reads the search settings and starts an embed pass now. An agent uses `embed.request_refresh`) |
| `pages.list` | `{}` | `{"pages": [Page], "truncated": bool}` |
| `search.facets` | `{corpus: string, name: string, prefix?: string, limit?: int}` | `{"values": [{"value": string, "label": string, "count": int}], "disabled": [string], "dropped": [string]}` |
| `pages.find` | `{query: string}` | `{"pages": [Page + {"describe": string}], "truncated": bool}` |

| Event | Topic | Body | When |
| --- | --- | --- | --- |
| `embed.changed` | `embed` (app tier) | `{state, coverage, fetch}`: `state` as in `embed.status`, `coverage` its `corpora`, `fetch` one model's download row or `null` | at once when the state, the pause or the corpora change, else at most once a second; for a download, every progress line (at most one a second per model), its end, and `absent` after `embed.remove` |

`Page` (the fields of `pages.json`, plus two):

```json
{"id": "AbCdEfGhIjKlMnOpQrStUv", "title": "Cost Report", "url": "https://claude.ai/artifact/AbCd...",
 "project": "notchling", "account": "me@example.com", "updated": 1794150245.0,
 "version": "1793506664-65e3", "folder": "cost-report-1a2b3c4d", "file": "index.html",
 "source": "/w/report.html", "path": "/.../pages/cost-report-1a2b3c4d/index.html"}
```

- `id` is the last part of the claude.ai link, `null` for a page that never got a link.
- `url`, `source`, `project`, `account` and `version` are `""` when unknown.
- `updated` is seconds since 1970. Pages come newest first.
- `path` is the page's local copy, absolute; `null` when the stored folder or file name is not
  a plain name. It is what the pages window loads. `index.html` beside the folders is the
  library's own list page.

`Session`:

```json
{"key": "claude:ab12", "tool": "claude" | "codex" | "agy", "session_id": "ab12",
 "title": "Token cache work", "folder": "/w/app", "path": "/.../ab12.jsonl",
 "config_dir": "/Users/me/.claude-lanes/work" | null, "parent": null | "codex:0199a1b2",
 "modified": 1794150245.0,
 "snippet": "...the stale token cache..." | null, "highlights": [[4, 9]], "score": 61.5}
```

- `key` is Chat's row id (`claude:<id>`, `codex:<id>`, `agy:<id>`); Return on a session opens it
  with that.
- `parent` is `null` for a session. A Codex subagent's rollout is a hit of its own (its own task
  and words, none of the parent's history it was forked from) with `parent` set to the row id
  of the session that spawned it; it is not a Chat row, so a client opens `parent` instead. A
  subagent whose rollout does not name its parent is not indexed.
- `path` is `""` for Antigravity (found by title). `config_dir` is the lane's folder, `null` for
  `~/.claude`.
- `snippet` is a cut of the text around the match, `null` when only the title or folder
  matched or there was no query; `highlights` are byte ranges `[start, end)` into the snippet.

`Filter` (`search.query`): an object of optional lists `tool`, `project`, `account`, `section`, `owner`, `kind`, `state` (strings) and optional numbers `after` (inclusive) and `before` (exclusive), epoch seconds. A value matches any of its list, every name must match; a corpus without that facet matches nothing. Sessions carry `tool`, `project` (the folder) and `account` (the one active when the session started, `unknown` if none); pages carry `owner` and `project`; time is a session's `modified` and a page's `updated`. A hit has `facets`, an object of its values (an agent sees `account` and `owner` masked, and may filter by the masked value). A malformed filter is a bad request that names the field. An empty `text` with a filter lists the latest sessions that match.

`search.query`:
- `text` is split on whitespace; a page needs every word in its title, project, account or
  link (a pasted link or id finds its page); a session needs every word in its title, folder
  or text. `text` empty or missing lists the newest of each.
- Pages: words in the title first, newest first within each, then pages found only by the words in
  their body, best match first, each with a `snippet`; at most 20 (6 for an empty
  `text`), and no more than `limit`. Sessions: at most `limit` (default 30, 6 for an empty
  `text`; capped at 200). For an agent the organization cut runs on a pool of 1000
  candidates before `limit` applies, so another organization's hits never push its own out.
- The reply is the index as it is: a refresh runs in the background when the last one is 8 s
  old or more, and `indexing` says one is running, so a client asks again a moment later. The
  very first query waits up to 2 s for the first refresh.
- `corpora` (default `["pages", "sessions"]`) names what to search by category id (`sessions`, `settings`,
  `pages`, `inbox`, `actions`, `activity`, `vault`, `machines`). `disabled` lists the asked ids whose
  category is off in the `searchCategories` setting (for every caller, agents too); `dropped` lists the
  asked ids the daemon does not answer (the app answers `settings`, `inbox`, `actions`; `activity`, `vault`
  and `machines` are not built yet) and unknown ids. With Sessions off the daemon empties the sessions
  corpus of `search.db` and does not refresh it; with Pages off it empties the pages corpus.
- The daemon reads `searchIndexRange` (`14d`, `30d` or `all`, default `all`) on each query and when the
  setting is written, so a change needs no restart: a shorter range drops older sessions in the next
  pass, a longer one reads only the files it does not hold. `embed.refresh {}` (app tier, answers `{}`) re-reads
  both keys and starts a pass now. Session text is read back from `search.db` for the rows returned, never
  held in memory.
- The daemon indexes every transcript on disk by default (`searchIndexRange` is `all`), newest first and saved
  as it goes, so the first full pass can take a while and `indexedSince` (epoch seconds of the oldest
  session indexed so far, `null` once everything is indexed) tells a client how far back it reaches;
  `refreshing` is `indexing` under the plan's name. Later passes only stat the files. An agent still sees
  the last 14 days. Page bodies are indexed in the `pages` corpus of `search.db`, stamped by `updated` and
  `version`; a removed page leaves the index.

`pages.find`: the page with this link or id, else the pages holding every word (an empty query
is every page). `describe` is the text `notchling page` prints.

A reply is one line and a line is at most 1 MiB, so `pages.list` and `pages.find` stop at 1000
pages or 700 KB and say `"truncated": true`.
