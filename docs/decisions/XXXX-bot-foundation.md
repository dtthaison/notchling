# XXXX: Bot foundation, one layer under every Notchling bot

## Context

Issue #341. Notchling already has a bot runtime in the engine's `bots/` and the daemon's `bots_*` files: a store, templates pinned by hash, grants that expire, triggers, leases, run records, outputs, budgets and a Dispatcher, behind the `bots` switch. It is tied to repositories: every bot is an instance of a template in a project, its writer is Claude Code (`grants.rs::WRITER_TOOL`), and its only outward action is publishing to GitHub.

The maintainer asked for bots for every user: a personal assistant that talks in Chat and on the phone, reads the web, Notion and mail, and has a soul, skills, memory and media of its own. The design is [Bot Foundation: one layer under every Notchling bot](../superpowers/specs/2026-12-09-bot-foundation-design.md), revision 5, with its explainer beside it ([html](../superpowers/specs/2026-12-09-bot-foundation-design.html)). Revision 5 folds in what the source code of two open bot projects, Orca and OpenMausBot, does and gets wrong. Phase 0's probes are in [2026-12-09-bot-foundation-probes.md](../superpowers/specs/2026-12-09-bot-foundation-probes.md).

This record keeps only what is hard to change later: layers, formats, wire fields, store layouts and the rules that keep a secret or an action from leaking. The design's section 15 has all 42 decisions; the ones marked ◆ are here.

## Decision

**Layers.** A bot is, from the outside in: surfaces (notch, Chat, Settings, Inbox, phone, `notchling` CLI), channels (one adapter trait), triggers (message, schedule, event, manual, reminder), the runtime (the existing Dispatcher and `Run` row, also for runs with no work item), the brain, the gateway, the broker, and state (the pinned definition with soul and skills, the grant, memory, media, outputs, the audit, caps). The model sits between the brain and the gateway; everything else is code. A personal bot is a bot whose project is its own bot home with no repository, so instances, triggers, grants, runs, outputs and Stop work unchanged.

**The brain is the Delegation pool (decisions 4, 31 to 33).** A bot names a Cost Profile role, never a tool. Its run asks the same picker and the same records as `notchling delegate <tool> --account auto`: the tool switches and account lists of Settings > Delegation, limits headroom, live-job caps. A bot adds filters before that pick (its optional override, its Organization, what the step needs, its own caps) and never a picker of its own. An override is a subset of what Delegation has on and can never turn on what Delegation has off. Bot runs count in the same live-job counts and stored limit hits as delegated jobs. Notchling Agent endpoints join Delegation as a fourth tool row, "Delegate to Notchling Agent", for delegated work and bots alike. A bot run uses its account for that run only and never switches the Mac's active login.

**No move between subscription accounts of one provider (decision 34).** When a bot's subscription account of a provider is held by a usage limit, that provider's other subscription accounts are not candidates for that bot. It moves to another provider or a pay-per-use endpoint the owner turned on, or it waits for the reset. A per-account mark for separately paid seats may come later as its own record. Delegated work is not changed by this record.

**A clean bot lane per Claude account (decision 42, decided by the maintainer on 2026-12-09 after phase 0).** Notchling makes one clean `CLAUDE_CONFIG_DIR` per Claude account for bots, built like today's lanes (`crates/engine/src/lanes/`, `VARIABLE = CLAUDE_CONFIG_DIR`, under `~/.claude-lanes/`). The user signs the account in there once from Accounts, so the bot lane has its own login and refresh token: it never signs out the owner's sessions, and it holds none of the owner's skills, hooks or MCP servers. Every Claude Code bot run also passes `--setting-sources user` and `--strict-mcp-config`, so no `CLAUDE.md` in a parent folder and none of the owner's rules are read, and the bot home is never inside a repository. A Claude account with no bot lane is not offered to bots. Codex and Antigravity bots use those tools' active logins only.

**The soul (decision 9).** `SOUL.md` with closed front matter (`name`, `role`, `voice`, `tone`, `languages`, `avatar`, `colour`) and a Markdown body of at most 8,000 characters, the file never over 24,000 bytes. The owner's standing rules live in the soul, never in memory. Only the owner changes it, through one card; the bot has no tool that writes or proposes it. Each applied soul is a version with its SHA-256; the last 20 are kept.

**Skills (decision 12).** Claude Code's `SKILL.md`, unchanged, with optional `references/*.md`; Notchling's own fields (source, origin, hash, version) live in the store, not in the file. Skills are always copied into the bot's library and pinned by SHA-256 over the sorted file names and contents, never linked. Text only. An install applies only the bytes whose hash the card showed. The soul's and every skill's hash are part of the definition hash checked at every run start; a change refuses the run.

**The gateway and the broker.** The model's process gets exactly one MCP server, Notchling's gateway, and no secret, no token and no other MCP server or claude.ai connector. The gateway classifies every call (`read`, `read_private`, `read_untrusted`, `write_own`, `draft`, `send`, `destroy`, `generate`, `spend`; an unnamed tool is `send`), checks the grant, writes the action ledger row and only then acts, stages a draft, raises a card or denies. Real connectors run as broker children of the daemon, one per connector per bot, each with only its own secret resolved into its environment in memory. No file in or outside the bot home holds a connector's secret. A bot run cannot call `notchling secret` or any `vault.*` op.

**Taint (decision 16).** Reading outside text (a web page, a mail body, a shared document, a received file) taints the run; reading private data marks it private. A run that is both tainted and private is denied every web request to a host outside the grant's list, and every `send` needs a card whatever grants exist. Marks travel with the text into episodes, recall and media and mark any later run that reads them. A tainted run cannot propose a skill or write memory without a card.

**Vault ownership and shares (decisions 25 to 30).** A Vault entry belongs to the owner, to one bot or to an Organization. A share is a use rule on the entry (entry, bot, connector, machines, end time, the card that allowed it), never a copy of the value. A bot never hands a secret or a reference to another bot. A value for a bot is typed by the owner in the Vault's form on the Mac, never in a chat or a channel. Every value a run can reach is masked in everything the run writes.

**Media caps (decision 18).** Content-addressed blobs per bot, never shared between bots, type read from the bytes. Per item: 25 MB an image, 50 MB audio, 500 MB a video, 100 MB a file; 5 GB a bot; 30 days unless pinned. Executables are refused. `ai_generated` is set by the gateway from the tool's class and is never cleared.

**Phone media (decision 24).** `agentconsole.v1` gains, additively, an optional `media` list on a message or output and the optional ops `media.thumb`, `media.get` (chunks of at most 256 KB with the total size and SHA-256) and `media.list`. An older phone ignores them and sees the text.

**Replay (decision 36).** Replay is decided from protocol state, never from error text. A turn is `before-accept`, `after-accept` or `unknown`, and `unknown` counts as after; only a `before-accept` turn may be sent again. A lost session is never replaced by an empty one in silence: it is rebuilt from Notchling's own transcript within about half the brain's context window, and the conversation says so. A session records a config hash (Notchling's frame, the soul version, the generated instruction files, the skill index, the model and effort); a different hash rebuilds it. A limit in the middle of a turn stops the turn; there is no move mid-work.

**Permission ceilings (decisions 37 to 39).** A child run never exceeds its parent's grant, and a pending grant change never travels. A run started by an event, a terminal, a remote machine or an agent runs at the floor: reads and drafts only. Upkeep runs in `tool-free` or `read-only`, enforced in code. A move to another brain never widens a grant or loosens a sandbox. Approving a send is the user's alone. New and imported bots start with no grants and every trigger off.

**Store layout.** A bot home is `<data>/bots/homes/<organization>/<bot>/`, not `<data>/bots/<organization>/<bot>/` as the design's section 2 drew it: `<data>/bots/` already holds `clones`, `replays`, `publish` and `git-home`, and an Organization could carry one of those names. A bot's `organization` is the Organization's id (`Personal` is read as `personal`), the same id an agent's session carries, so the two are compared like with like and one bot has one home on a case-insensitive disk; an agent whose session has no known organization is refused. What a run must not change lives outside the home: the memory store, its change log and the conversation's turns in `<data>/bot-history/<organization>/<bot>/` (`core.json`, `changes.jsonl`, `turns.jsonl`), and the installed hash, soul versions and the paused flag in the bot store (`bot_personal` and `bot_souls`, keyed by organization id and bot).

**Personal bots have their own table, not instance rows (departs from decision 2).** Decision 2 made a personal bot an instance whose project is its bot home, so triggers, grants, runs and Stop would work unchanged. A `kind` column on `bot_instances` was tried and dropped: every keyed project path (upsert, triggers, levels, grants) would need its own filter and a missed one reaches a personal bot; an install could convert a project row that has the same key; and an older build that opens the database sees no `kind` column, so it lists personal bots as active project bots and its Stop All and resume flip them. Schema 20 therefore adds `bot_personal` (organization, bot, installed hash, installed time and owner, paused) and `bot_souls`. No project path can name these rows and an older build cannot see them. Runs, triggers and grants for personal bots get their own keys when those phases arrive.

## Consequences

- `docs/goals.md` gains one In-scope line for bots.
- The phone protocol, the soul and skill formats and the media store layout become stable contracts, changed only by adding.
- The daemon gains a gateway and a broker; a new bot after that is a folder of text and settings from closed lists.
- Bots on Codex or Antigravity can use only those tools' active logins, because Delegation reaches another Codex or Antigravity login by switching the active one, which a bot never does.
- Bots on Claude Code can use a Claude account only once the user has signed it in to its bot lane, one sign-in per account from Accounts. The bot pick drops every account with no bot lane, so a new account serves delegated work at once but bots only after that sign-in.
- A bot lane is one more login per account that Notchling keeps: it appears in Accounts, its token is never refreshed by Notchling, and its limits are the account's own, so bot runs and the owner's sessions share one headroom.
- A bot home lives in Notchling's data folder, never inside a repository; a bot run that would start inside one is refused.
- A bot run waits more often than a delegated job, because of decision 34.
- The bot output store already keeps images and video with smaller caps (10 MB, 200 MB) and shorter retention (14 and 7 days) than the media store; the media store replaces those caps for personal bots in phase 5.
- Built in phases 0 to 6 (design section 14). Phase 0 is this record, the probes and the corrections to the design.

## Status

Accepted by the maintainer on 2026-12-09 (all 41 decisions as recommended). Decision 42, the clean bot lane, was decided by the maintainer the same day after the phase 0 probes.

## Date

2026-12-09
