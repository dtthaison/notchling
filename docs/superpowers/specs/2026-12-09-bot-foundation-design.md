# Bot Foundation: one layer under every Notchling bot

Design only, 2026-12-09. No code, settings, issue or pull request was changed.

**Revision 2, 2026-12-09.** The maintainer asked: "how about the skills, memory, soul, artifact, storage image video for the bot?" Sections 3 to 6 are new (soul, skills, memory, media and pages). Section 7 places the lessons of `docs/local/2026-12-09-notebook-agent-lessons.md`. The format, the agent path, the surfaces, the Assistant, the phases and the decisions are updated to match.

**Revision 5, 2026-12-09.** Lessons from the source code of Orca and OpenMausBot (OMB) are folded into each section and listed in section 16. Every `path:line` marked "Orca" or "OMB" is quoted from `docs/local/2026-12-09-orca-source-notes.md` or `docs/local/2026-12-09-OpenMausBot-source-notes.md`; I did not open those repositories myself. Where those notes contradict `docs/local/2026-12-09-orca-mausbot-deep-research.md`, the code notes win.

It builds on `docs/local/2026-11-29-notchbot-research.md` (the research) and `docs/local/2026-11-29-notchling-maintainer-bots-design.md` (the dev-bots design), and on what is in the code today.

**How claims are marked.** Unmarked claims about the code come from files I opened in this pass: `crates/engine/src/bots/{mod,model,grants,trigger}.rs`, `crates/notchlingd/src/bots_ops.rs`, `docs/agent-paths.md`, `protocol/README.md`, `crates/agent/AGENTS.md`, `docs/notes/{overview,daemon,inbox,ask}.md`, `docs/goals.md`. **(not read)** marks a part I could not open in this job (no search tool, no commands): the `claude_mcp` and `agent_mcp` ops, `bots/store.rs`, `bots_dispatch.rs`, the delegation and limits notes, `ARCHITECTURE.md`, `docs/decisions/`. Phase 0 checks each of those. New module and op names are proposals.

**Phase 0, 2026-12-09.** Phase 0 read the parts marked (not read) and corrected this text in place; each correction is marked **(phase 0)** and names the file it comes from. The probes are in `2026-12-09-bot-foundation-probes.md` beside this file, and the decision record is `docs/decisions/XXXX-bot-foundation.md`.

Revision 2 also opened `crates/AGENTS.md` and `crates/embed/AGENTS.md` (the embedding helper: Granite 97M multilingual, `notchling-embed serve` with a `query` and an `index` lane, off by default, never on workers). **(not read)** in revision 2: the engine's search and semantic modules and the hybrid search design, the pages store behind the `notchling-pages` skill and the Artifact page hooks, how replies carry pictures (`docs/notes/replies.md`), the cluster's job results path, how `notchling delegate` makes images, the muse and Google Flow tools' terms, and how each brain loads skills from its config folder.

## Summary

**Notchling already has a bot runtime. It is tied to repositories.** The engine's `bots/` has a store, templates pinned by hash, grants that expire, triggers, leases, run records, outputs, budgets and a Dispatcher, behind the `bots` switch, with `notchling bot …`, `work …` and `outputs` commands. Every bot is an instance of a template *in a project*, its writer must be Claude Code (`grants.rs::WRITER_TOOL`), and its only outward action is publishing to GitHub.

The foundation keeps that runtime and adds five things it lacks:

1. **A bot that is not about a repository.** A personal bot has a *bot home* instead of a checkout.
2. **Conversation.** A message is a trigger. A bot talks in Chat and on the phone, and later in other chat apps through a channel adapter.
3. **The brain is the Delegation pool.** A bot names a role. The same picker as `notchling delegate --account auto` picks the tool and account with room. No bot is tied to one tool, and there is no second pool.
4. **A tool gateway.** Every tool call from a bot (web, Notion, Gmail, any MCP server) passes one Notchling process that checks the grant, writes the audit row and only then acts. Secrets go to narrow tool processes, never to the model's process.
5. **Action approvals.** Sends are drafts first. A card shows the exact payload. Standing grants are narrow, expire and are enforced by the gateway.

Revision 2 adds what makes a bot more than a runtime:

6. **A soul.** `SOUL.md` says who the bot is: name, role, voice, languages, boundaries, avatar and colour. It is versioned and pinned. The owner changes it by chatting; the bot never does (section 3).
7. **Skills.** A library per bot, loaded in steps: the name and description first, the full `SKILL.md` when it matches. The same format as Claude Code, text only, pinned by hash (section 4).
8. **Memory in four parts.** The two always-loaded files, episodes (summaries of past conversations and runs), searchable recall on the Mac's own embedding model, and a journal that code writes (section 5).
9. **A media store.** Images, video, audio and files a bot makes or receives: content-addressed, with thumbnails, caps, provenance and an AI-generated label. Generators are tools behind the gateway. An output can become a page (section 6).

The soul says who it is. Memory says what it knows. The grant says what it may do. Only the grant is enforced by code, and only the owner widens it.

After that, a new bot is a folder of text and settings from closed lists. No new daemon code.

## 1. Layers and boundaries

```text
Surfaces     notch · Chat · Settings · Inbox · phone · notchling CLI · (later) Telegram, Zalo, Slack
Channels     adapter: who is speaking, text in, text out, cards out
Triggers     message · schedule · event · manual · reminder        skip checks cost nothing
Runtime      Dispatcher: run record, lease, recipe, reconcile, park, stop
Brain        pool pick: Claude Code · Codex · Antigravity · Notchling Agent (endpoints)
Gateway      one MCP server per run: classify, check grant, audit, then act or ask
Broker       narrow tool processes: web, Notion, Gmail … each with only its own Vault secret
State        definition (pinned): soul, skills · grant · memory · media · outputs · audit · caps
```

The model sits between Brain and Gateway. Everything above and below it is code.

| Layer | What it does | Owner | Exists today | New |
|---|---|---|---|---|
| **Definition and store** | What a bot is; which version is installed; who may change it | engine `bots/store.rs`, `templates.rs`, `model.rs`; daemon `bots_ops.rs` | Instances per project (`Instance`: bot, project, organization, level, follow, template id, version, hash). `bots.install` and `bots.level.set` are app tier. Agents use `bots.propose` | Format 2 fields (brain, tools, channels, memory, actions). Personal scope (bot home). Hash check at every run start. Change and remove by request |
| **Runtime** | One run record per run; leases; fixed recipes; reconcile after a restart; park on a limit with one resume | engine `bots/machine.rs`, `leases.rs`, `run_sessions.rs`, `progress.rs`; daemon `bots_dispatch.rs`, `bots_bind.rs` | `Run` (machine, tool, model, `idem_key`, outcome: pass, issues, blocked, interrupted, parked, failed, offline). Catch-up merges missed fires. Overlap skips | Runs with no work item (a chat turn, a routine). A `turn` recipe and a `routine` recipe |
| **Brain pool** | Pick tool, model and effort for a step | engine `delegate/`, `limits/`, `catalog/` (roles), `bots/budget.rs`, `placement.rs`; new `bots/brain.rs` | Cost Profile roles, `delegate.quota_status`, `limits.summary`, each tool can be turned off for delegated work (#133), Notchling Agent over endpoints. **(phase 0)** The switches are the settings `delegateCodex`, `delegateAgy`, `delegateClaude` (`delegate/switches.rs`); the account lists are `delegateClaudeAccounts`, `delegateCodexAccounts`, `delegateAgyAccounts`; the one ranking is `delegate/pool.rs::rank` (drop signed out, off, past 85% `FULL_AT` or holding a stored hit; cap at 2 live Gemini jobs an Antigravity account and 1 live job past 70% `BUSY_AT`; then most room, sooner reset, active login, list order); the pool is read with `delegate.quota_status {pool: true}` (`docs/local-api-ops.md`, Delegate quota) | Bots call Delegation's own picker and ledger. An optional per-bot override (a subset). A "Delegate to Notchling Agent" row in Delegation. A `BrainDriver` trait per tool (start, resume, stop, typed limit signal). The writer is no longer fixed to Claude Code |
| **Tools and MCP** | What a bot can call, and where secrets go | new engine `bots/tools.rs` (manifest, action classes); new daemon `bots_gateway.rs`, `bots_broker.rs` | `vault.use` puts a secret into one command's environment after approval. The Agent crate has WebFetch with a network guard and a Seatbelt sandbox. **(phase 0)** `claude.mcp.list` (agent, read), `claude.mcp.request` (agent) → `claude.mcp.add`, `.remove`, `.login` (app) manage Claude Code's own MCP servers with presets and a pty sign-in (`crates/engine/src/claude_mcp/`, `notchlingd/src/claude_mcp_ops.rs`); `agent.mcp.list` (agent, read), `agent.mcp.request` (agent) → `agent.mcp.set`, `.remove` (app) manage Notchling Agent's MCP servers, whose secrets are Vault names (`agent_mcp_ops.rs`, `agent_vault.rs`). Both write a tool's own config; neither is a gateway, so the gateway is new | The gateway and the broker (below). A tool manifest per connector |
| **Soul** | Who the bot is: name, role, voice, languages, boundaries, avatar, colour | new engine `bots/soul.rs`; daemon `bots_ops.rs` | Format 1 has no identity beyond a name and a title | `SOUL.md`, versions, the soul card (section 3) |
| **Skills** | How the bot does a kind of task | new engine `bots/skills.rs`; new daemon `bots_skills_ops.rs` | Templates pin their files by hash | A library per bot, four sources, loading in steps, an Organization library (section 4) |
| **Memory** | What the bot knows, per bot | new engine `bots/memory/` (`core.rs`, `episodes.rs`, `recall.rs`, `journal.rs`); new daemon `bots_memory_ops.rs`; the `embed` crate and the engine's search | The embedding helper and hybrid search exist for the owner's own search. No bot memory in `bots/mod.rs` | Core files, episodes, recall, journal (section 5) |
| **Media** | Images, video, audio and files a bot makes or receives | new engine `bots/media/` (`store.rs`, `thumbs.rs`, `provenance.rs`, `retention.rs`); new daemon `bots_media_ops.rs`; `platform` for previews | **(phase 0)** Outputs are not only text: the output store already keeps kinds `image` and `video`, typed from the bytes (`bots/outputs_scan.rs::sniff`), with width, height and duration (`outputs_media.rs::probe`), a 480 px preview made by `/usr/bin/sips`, caps of 10 MB an image and 200 MB a video, and retention of 14 and 7 days (`outputs_keep.rs`); the phone's `WorkOutput` has `mime` and `size`. Replies carry pictures to a session as file paths after the text (`drops::with_attachments`, `docs/notes/replies.md`) | The blob store, thumbnails, generators, chunked fetch for the phone, pages (section 6) |
| **Triggers** | When a bot starts | engine `bots/trigger.rs` | `Cron` with time zone, `OneOff`, `Event`, `Manual`; at most 10 a bot; at most once an hour; active hours; budget share | `Message` kind. Skip probes. A reminder list. `stale_after` |
| **Channels** | Carry text and cards between the owner and a bot | new engine `bots/channels/` (`mod.rs` trait, `chat.rs`, `phone.rs`) | Chat's session view, the bridge's `session.message`, Inbox pushes | The adapter trait. Later adapters as their own files |
| **Approvals** | The owner's yes, ahead of time or at the moment | engine `consent/`, `bots/grants.rs`, `requests.rs`, `inbox/`, `ask/`; daemon `consent_ops.rs`, `inbox_ops.rs` | Consent requests, grant cards with an end time, renewal 2 days before (`RENEW_BEFORE_MS`), a closed list of publish actions, first answer wins | Action classes, action cards with the payload, drafts, scoped standing grants, the taint rule, denial counters |
| **Outputs** | What a run made | engine `bots/outputs*.rs` (`OutputStore`) | One store on the Mac, kinds, pin, remove by request, the phone's `output.get` | Kinds `brief`, `triage`, `draft`, `sent`, `page`. An output may name media ids |
| **Stop and Stop All** | A stop that does not ask the model | daemon `bots_ops.rs` (`bots.stop`), `bots_ports.rs` (`ProjectStop`), the `bots` switch | `notchling bot stop --project <p>` and `stop all`; `work.stop` on the phone needs only the bridge. **(phase 0)** `bots.stop {project}` already sets the instance's `paused`, cancels its live runs and drops its parked resumes; a paused instance never resumes until the app resumes it, and the Dispatcher checks `store.paused` before every step (`docs/local-api-ops.md`, `bots_dispatch_hold.rs::permitted`). So Pause per bot extends this flag rather than adding one | Stop one bot by name. The gateway and broker children die with the run |
| **Audit** | What happened, with no text | engine `logs/`, `activity/`, `bots/publish_ledger.rs`; `events` crate | Sealed Audit, Activity rows, `bot.*` kinds with ids and counts only | An action ledger: one row before every tool call that changes anything |
| **Cost caps** | A ceiling per bot | engine `bots/budget.rs`, `cost.rs`, `build_caps.rs` | Runs a day, turns, minutes, share of the plan window; `bots.cost`, `work.cost` | Token caps for endpoint brains. Caps on chat turns |

### Runtime

- **A run is the unit.** A chat turn, a routine fire and a build step are all runs. Each has an id, a trigger, an idempotency key, the brain that served it, the grant it ran under, its cards and its outcome. This is the existing `Run` row with `item` empty.
- **Reconcile after a restart.** As today: the `bots` switch is off at every start. One Inbox card turns bots on. Then every `running` run is checked: process tree alive or not. A dead one is `interrupted`. A chat turn that was interrupted is not re-run; the conversation shows "Stopped by a restart" and the owner sends again. A routine interrupted before its prompt was accepted runs once more if it is not stale. One interrupted later is not run again by itself: its next fire runs, and the digest says so.
- **Park on a limit.** A typed limit signal from the driver parks the run with the reset time. One notice per reset window. One resume at the reset. A bot never switches the Mac's main login. The exact rules are in "Resume, replay and usage limits" below; where they differ from this line, they win.
- **Fresh session per routine run. One resumed session per conversation.** A conversation starts a new session after 24 hours idle, on New Chat, or when it nears its context budget; it then starts from memory and a short summary output.

### Resume, replay and usage limits

Revision 5, from the two source notes.

**Resume and replay**

- **Replay is decided from protocol state, never from error text.** Each turn is `before-accept`, `after-accept` or `unknown`, and `unknown` counts as after. Only a `before-accept` turn may be sent again. **Once the prompt was accepted, it is never replayed**, even with no output: the brain may already have acted (OMB `server/resume-recovery.ts:1-24, 37-42`; Orca never resends the user's prompt, `…/recovery/structured-agent-session-restart-resume-runner.ts:1`, and never retries an unconfirmed send, `…/structured-agent-session-usage-limit-send.ts:107-111`).
- **Events are held back until the model's first activity.** The turn's ack and its events reach Chat, the phone or a channel only then. A refusal before any work is "nothing happened": the turn can start elsewhere with nothing half-shown (OMB `server/drivers/claude-auth-recovery.ts:23-60`).
- **After a restart**, an interrupted turn stays interrupted. When the owner sends again or taps Continue, the first line is Notchling's own: "Notchling restarted. Check whether your last action finished; do not repeat it." (Orca `src/shared/agent-session/lifecycle/stopping/agent-session-restart-continuation.ts:6-27`). The action ledger's idempotency key blocks a double send in any case.
- **A lost CLI session is never replaced by an empty one in silence** (Orca refuses with a typed `savedConversationMissing`, `src/main/claude/sdk-transport/claude-stream-json-exit-error.ts:14-29`). Notchling **rebuilds**: a new session starts from Notchling's own transcript of the conversation, inside a **byte budget** of about half the brain's context window, newest first, with the last episode in place of what was cut. The conversation says: "Started a new session. Results of earlier tool calls did not carry over." (OMB `server/resume-recovery.ts:44-61`, `server/host/resume-check.ts:11-45`; Orca caps its catch-up at 16 MiB and 3 tries, `…/structured-agent-session-replacement-catch-up.ts:64-65`).
- **A config hash decides resume or rebuild.** The session records a hash of Notchling's frame, the soul version, the generated instruction files, the skill index, and the role's model and effort. A different hash at the next turn means the session is stale and is rebuilt the same way. **So a change to the soul or the rules forces a rebuilt session** and takes effect at once, not whenever the old session happens to end (OMB `server/host/resume-check.ts:48-66`).

**Usage limits**

- **A typed signal first, text last.** Both projects read the provider's structured limit frame and fall back to a text match (Orca `src/main/claude/structured/journal/claude-usage-limits.ts:96-160`; OMB `server/drivers/claude-limits.ts:19-44`). The `BrainDriver`'s typed limit signal is that.
- **Holds survive a restart.** A hold is per account, and per model window where the provider has one, with its reset time. It is a row in the delegation ledger. **(phase 0)** There is no single ledger today: a hold is a stored delegate hit (`delegate.quota`, `delegate/quota_switch.rs::ModelQuota` with its pool and `expiresAt`, listed in `limits.summary` `hits[]`), and live jobs are the daemon's Claude job records plus the `delegations` records of Codex and Antigravity jobs. A bot hold reuses the stored hit; a move needs a new record. A move is a row too (OMB `server/host/limit-takeover.ts:115-136`, `server/limit-failover.ts:95-124`).
- **Switch before the turn when a hold is known, never after a refusal mid-work.** The pick reads the holds, so the next turn starts on another choice with no refused turn first (OMB `server/host/limit-takeover.ts:344-352`).
- **A limit in the middle of a turn stops the turn.** There is no move mid-work (OMB `server/host/continue-after-limit.ts:1-9`). Orca does move mid-turn, on the whole host, and re-checks nothing (`src/main/providers/accounts/automatic-account-switch.ts:115-140, 240-283`).
- **"Continue by itself" is opt-in per bot, off by default.** It schedules **one** run at the reset. **(phase 0)** Notchling has no continue-after-limit by that name. What exists: the bot Dispatcher parks a run as `Parked(Resume)` and the `LimitReset` event moves it back (`bots/machine.rs`); a delegated job that hits a limit is continued by `delegate/continue_run.rs` (Codex and Antigravity resume the same session with a fixed continue line; Claude Code restarts with the original prompt plus what was already said, which a bot must not copy, since it replays an accepted prompt); `session.continue` moves a conversation to another account, model or tool on request; `continueAfterSleep` resumes after the Mac wakes (`notchlingd/src/wake_loop.rs`). "Continue by itself" builds on the Dispatcher's park and `LimitReset`. That run sends Notchling's own line ("Continue where you left off"), never the owner's prompt again. It is dropped when more than 24 hours overdue (Orca `src/shared/native-chat/transcript/continuation/native-chat-usage-limit-cut.ts:36-50`).
- **The conversation says what moved**: "Claude (work) hit its limit until 14:00. Codex took over." Before the first turn after the reset: "The limit has reset. Back on Claude (work)." **The run goes back to the first choice after the reset**, unless the owner moved it by hand (OMB `server/limit-failover.ts:45-53, 126-142`).
- **A bot with no chosen backup waits.** With `use = "delegation"` the backups are what the owner has on in Delegation. With an override they are only the override's rows; one row means wait. Nothing the owner did not pick is ever tried (OMB `server/host/limit-takeover.ts:196-199`).
- **A move re-runs every check**: the tool and account switches, the Organization, the serve filter, the bot's caps, **the spend cap**, and the grant. OMB re-checks readiness, approval level, tools and model (`server/host/limit-takeover.ts:174-193`); a spend re-check was not seen in its code, so Notchling adds it. **A move never carries Full access and never widens a grant**: a move that would need a wider grant or a looser sandbox than the bot has is refused, not approved and not downgraded.
- **Never a host-global account switch.** Orca commits an automatic switch for the whole host (`src/main/runtime/agent-session/installation/automatic-switch-host-adapters.ts:151`). A bot's run uses its account for that run only, as a delegated job does, never by switching the Mac's active login.
- **Between two subscription accounts of one provider**: decision 34 ◆ (recommended: no).

### Brain pool

Revision 4, 2026-12-09. The maintainer said: "the pool brain same idea with delegation in notchling". So: **a bot's brain is the Delegation pool. There is no second system**, no second list, no second picker and no second ledger.

**What Settings > Delegation holds today** (as the maintainer showed it): a switch per tool (Delegate to Codex, to Antigravity, to Claude); "Use for delegated work", the Claude accounts, each with a switch and up and down arrows, and Auto tries them in that order; "Codex accounts for delegated work" and "Antigravity accounts for delegated work", a switch per account, where at least one stays on. **(phase 0)** The code agrees: the settings `delegateCodex`, `delegateAgy`, `delegateClaude` and `delegateClaudeAccounts`, `delegateCodexAccounts`, `delegateAgyAccounts` (an empty or unset Codex or Antigravity list means every account), ranked by `delegate/pool.rs::rank` (see the table in section 1). **A Claude Code job runs on any account through that account's own config folder; a Codex or Antigravity job runs on the active login, and another login is reachable only by switching the active one** (the pool row's `active: false`, under the limit mode Notify and Switch; `docs/local-api-ops.md`). The bot op names below are proposals.

**The same pick, by the same code.** A bot run asks exactly what `notchling delegate <tool> --account auto` asks:

1. **The tool's switch** in Delegation is on, and the tool is installed.
2. **The account list and its order** for that tool.
3. **Limits headroom** on each account.
4. **Caps and score**: live jobs per account and per tool (#301, #324, #332).

The model and effort come from the role, as `notchling delegate-models --for <role>` gives them. A bot still names only a **role** from the Cost Profile (`read`, `judge`, …). Which tool is tried first is the role's pick, then the role's next tools, as delegated work chooses today.

**A bot adds filters before the pick, never a picker of its own.** A candidate must: be in the bot's override, if it has one; belong to the bot's Organization; be able to serve the step (it accepts the gateway as its only MCP server, and supports pictures or a sandbox when the step needs them); and leave room in the bot's own caps. If decision 34 is taken as recommended, there is one more filter: once a provider's subscription account is held by a limit, that provider's other subscription accounts are not candidates for this bot. A resume after a park follows "Resume, replay and usage limits" above.

**Default: a bot uses Delegation's pool as set in Settings**, as it is at the start of each run. Change Delegation and every such bot follows.

**Per-bot override, optional.** The bot's page has a Brain tab with the same shape as Settings > Delegation: a switch per tool, and under each the account list with switches and arrows.

- Each list is a **subset** of what is on in Delegation, in the bot's own order.
- **A bot can never turn on a tool or an account that Delegation has off.** Such a row is shown dimmed with "Off in Delegation". Turning it off in Delegation removes it from every bot at once; turning it on again brings back the bot's own choice.
- An override only narrows, so it applies at once. Going back to "Use Delegation" is wider: from an agent it is a request.
- At least one tool and one account stay on in an override.

**Notchling Agent endpoints join the same pool** as a fourth tool row, **"Delegate to Notchling Agent"**, with the endpoint list ordered and switchable like the Claude accounts. This extends Settings > Delegation itself, for delegated work and not only for bots: `notchling delegate agent --account auto` picks an endpoint the same way. An endpoint's headroom is its token budget for the day, and money when the catalog has a price, in place of plan windows.

**Bot runs count in the delegation ledger and caps.** **(phase 0)** "The ledger" means the records the pool already counts: the daemon's Claude job records and the `delegations` records, whose live rows give `jobs` and `geminiJobs` per account. A bot run is a row in those records, with its source `bot:<name>`, and it counts in live jobs per account and per tool. Bots and delegated work share one headroom, so neither oversubscribes an account. **When no account passes, the run parks**, as delegated work waits: the same typed reason, one notice per reset window, one resume.

A run uses its picked account for that run only and never switches the Mac's main login. **(phase 0)** That is stricter than delegated work: a delegated Codex or Antigravity job may need a login switch first. So a bot's Codex and Antigravity candidates are only those tools' active logins (a pool row with `active: false` is dropped for bots), and only Claude Code accounts and Notchling Agent endpoints are reachable per run.

**Decision 42: a clean bot lane per Claude account.** A Claude Code bot run never uses the account's own lane, which holds the owner's skills, hooks and MCP servers. Notchling makes one clean `CLAUDE_CONFIG_DIR` per Claude account for bots, built like today's lanes (`crates/engine/src/lanes/`, under `~/.claude-lanes/`), and the user signs the account in there once from Accounts. That login has its own refresh token, so a bot run never signs out the owner's sessions. Every run passes `--setting-sources user --strict-mcp-config`, and the bot home sits in Notchling's data folder, never inside a repository. The bot's skills and generated `CLAUDE.md` are laid out for that run only.

Consequences: the bot pick adds one filter before Delegation's pick, **a Claude account with no bot lane is not offered to bots**, and the Brain tab shows such a row dimmed with "Sign in for bots" opening Accounts. Accounts shows each account's bot lane and its sign-in state. Notchling never refreshes the bot lane's token, as with every login. Bot runs and the owner's sessions on one account share that account's limits, as before. Codex and Antigravity bots use their active login only. Each brain is the vendor's unmodified CLI, run for its owner in the bot home, or Notchling Agent over an endpoint the owner added. Notchling reads no CLI token, as today.

| Feature | Command | Op (tier) | Consent |
|---|---|---|---|
| Which pool a bot uses, the last pick and why | `notchling bot brain <bot>` | `bots.brain.get` (agent) | none |
| Use Delegation's pool | `notchling bot brain <bot> --use-delegation` | `bots.brain.request` (agent) → `bots.brain.apply` (app) | request |
| Override | `notchling bot brain <bot> --tool <t> --accounts <a,b> [--tool …]` | `bots.brain.request` (agent) → `bots.brain.apply` (app) | request; refused if it names anything Delegation has off |

Owner: the engine's `delegate/` (the one picker and ledger, now also called by `bots/`), `limits/`, `catalog/`; a thin `bots/brain.rs` for the filters and the override; the Delegation settings page gains the Notchling Agent row.

### Tools, MCP and secrets

```text
brain process (model)                 notchlingd                      broker children
  tools: Read/Write in bot home  ──▶  gateway (stdio MCP)   ──▶       notion-mcp   env: NOTION_TOKEN
  MCP: "notchling" only                1 classify the call            gmail-mcp    env: its own login
  no secret, no other MCP              2 check grant, taint, caps     web fetch    no secret
                                       3 write the audit row
                                       4 act · stage a draft · raise a card · deny
```

- **One MCP server reaches the model: Notchling's gateway.** The bot's tool config lists only `notchling bot-gateway` (stdio, a child of the brain, talking to the daemon over the local socket). The daemon knows which run is calling from the kernel, the way Ask finds the asker. The run is given no token.
- **The real connectors run behind the broker**, as children of the daemon, one process per connector per bot. Each gets only its own secret, as a Vault reference resolved into that process's environment. The definition holds the reference (`vault:notion-assistant`), never a value.
- **Every tool has a class**, from a manifest Notchling ships or the owner approved on the tool's card:

| Class | Example | Rule |
|---|---|---|
| `read` | Web search, read a Notion page | Runs if the grant lists the tool |
| `read_private` | Read mail, read a private Notion database | Runs if granted. Marks the run **private** |
| `read_untrusted` | A web page, an email body, a shared document | Runs if granted. Marks the run **tainted** |
| `write_own` | The bot's own scratch folder, a reminder | Runs inside caps |
| `draft` | Create a Gmail draft, a Notion draft page | Runs if granted. Listed in the digest |
| `send` | Send mail, post, share, invite | A card with the payload, or a matching standing grant |
| `destroy` | Delete, archive in bulk, empty | Always a card. Never a standing grant |
| `generate` | Make an image, a video clip or speech with a generator | Runs if granted and inside the generation caps. Over a cap it is `spend` |
| `spend` | Anything that costs money beyond a cap | Always a card. Never a standing grant |

  A tool the manifest does not name is `send`. An unreadable payload is denied, not asked about.
- **The taint rule (the lethal trifecta, in code).** Once a run is tainted *and* private, the gateway denies every web request to a host outside the grant's list, and every `send` needs a card whatever grants exist. This is not a prompt rule. It closes "an email told the bot to fetch `evil.example/?q=<your data>`".
- **The brain's own tools.** Shell is off for personal bots in v1. File tools are confined to the bot home's `work/` folder by the tool's own sandbox and permission rules (written from the grant, prompts off, everything else denied, never answered).
- **No claude.ai connectors inside a bot.** They would give the model's own process Gmail and Notion with no gateway in between, so "asks before sending" could not be enforced.

### Memory

Section 5 has the full design. In short:

- **Core, always loaded**: `USER.md` (1,375 characters) and `MEMORY.md` (2,200 characters), as a frozen snapshot at the start of a run.
- **On demand**: episodes (summaries of past conversations and runs) and recall (a search over them), through gateway tools.
- **A journal** of what the bot did, written by code.
- **Preferences and facts only, never rules, never a secret.** Writes are staged. What came from outside text keeps its mark wherever it goes.
- **Per bot, on the Mac only.** No bot reads another bot's memory.

### Triggers

| Kind | Start | Today |
|---|---|---|
| Message | The owner writes to the bot in a channel | New |
| Schedule | Cron with a time zone, or one time | Exists (at most once an hour) |
| Event | From Notchling's own list: a session ended, a limit reset, a file in a watched folder | Exists as `Event { name }` |
| Manual | `notchling bot run`, or Run Now | Exists |
| Reminder | A row the bot added through `reminders.add`; it posts a notice and runs no model | New |

Before a model wakes, code runs the trigger's **skip probes**: limits have room, the last run is not still going, and a probe from a closed list, for example `gmail.unread > 0`, which the broker answers with no model. A routine older than its `stale_after` (a morning brief at 3 pm) is dropped, not caught up.

- **Dedupe per (bot, event key), not per trigger.** Two triggers of one bot that match the same event start one run, which names both. Orca keys on the automation, so two automations on one message run twice (`src/main/automations/automation-trigger-runs.ts:173, 191`).
- **One inbound message starts at most one run.** A message that is also a trigger's event is handled in the run it already started.
- **One progress message per run, owned by the run.** The run opens it, updates it and closes it on every outcome: done, failed, parked, stopped, restart. Nothing else writes it, so none is left behind.
- **Catch-up runs only the newest missed fire**, and only inside `stale_after` (OMB `server/routine-catch-up.ts:1-22`).
- There are no webhooks in this design. If one is added, it is signed, deduped by delivery id and rate-limited (OMB `server/webhooks.ts:41-57, 98-108`); Orca's are unsigned by default.

### Channels

```text
trait Channel
  id()                      "chat", "phone", "telegram"
  owner_of(inbound)         Some(owner) or None; None is dropped and counted
  receive()                 inbound text and files, each with a dedupe key
  say(conversation, text)   the bot's reply, streamed or whole
  card(item)                where a card can be shown here; else "Open Notchling"
  limits()                  message size, edit support, rate
```

- **Chat and the phone are almost free.** A conversation is an ordinary session in the bot home, so Chat and the phone render it with today's code. The reply box of a bot conversation calls `bots.say` instead of typing into a terminal. Cards are Inbox and Ask cards.
- **A later channel is one file plus one connector.** It polls the app's official bot API from the Mac (an outbound long poll). No webhook, no relay, no port. Its bot token is a Vault reference used by a broker process.
- **Owner only.** Pairing a channel is like pairing a phone: the owner sends a one-time code from that app, and Notchling stores the sender id. Any other sender is dropped. Nobody else can spend the owner's plan.
- **What goes out to a channel is the owner's own data leaving the Mac**, so each outside channel has a line on its card and in `privacy.md`: "Replies and cards are sent to Telegram". Action cards on an outside channel show a title and a button, never the payload, unless the owner turned that on for that channel.

### Approvals

- **Three ways to act.** (1) The grant already covers it (reads, drafts, own files). (2) A standing grant for one narrow action matches. (3) A card.
- **A standing grant is one line the gateway can test**: tool, class, target pattern, end time. "Send mail to `*@workflow.com.vn` until 23 Dec." "Add rows to Notion database *Tasks* until 23 Dec." There is no "always allow everything in Gmail". At most 14 days for anything that changes outside state.
- **An action card shows what will happen, not what the model says**: the tool, the target, the exact payload (to, subject, body), which run and trigger asked, and whether the run was tainted. Answers: **Allow Once**, **Allow in This Chat**, **Always for This Target** (opens the standing-grant line with an end date; Mac only), **Edit**, **Deny**.
- **The initiator matters.** A run the owner started by a message may ask with a card. A run a routine or an agent started stages every `send` as a draft and lists it in the digest; nothing is sent while nobody is watching.
- **A card that times out pauses the action.** The run ends with the draft kept. Three denials in a row, or 20 in a day, pause the bot.
- **A child run gets its parent's grant as a ceiling.** A run that another run started (a routine step, a delegated task, a judge, an upkeep job) can never do more than what started it, and a pending, unconfirmed change of grant never travels (Orca `…/orchestration/worker/start/worker-chat-permission.ts:17-45`; OMB `server/host/spawn-level.ts:36-51`).
- **Outside triggers get a floor.** A run started by an event, a webhook, a terminal, a remote machine or an agent runs at the floor: reads and drafts only, and never more than the bot's grant. Orca's terminal and remote workers inherit nothing and its event and webhook runs get the bot's full mode (`…/worker-start-method.ts:79-81`, `src/main/automations/bot-automation-launch.ts:296-318`); that gap is closed here in code.
- **Two modes enforced in code for upkeep jobs.** `read-only`: no writes, no sends, no MCP beyond reads. `tool-free`: no tool at all; the reply is parsed by code. Episode summaries and memory tidy-up run `tool-free`; a look-around runs `read-only`. A tool call in either mode stops the run (Orca's Look-around and Tidy-up, `src/main/bots/bot-look-around-policy.ts:26-160`).
- **Approving a send is the user's alone** (`USER_ONLY`). No agent-tier op approves an action card.
- **Idempotency.** Each approved action has a key (run, tool, payload hash). The broker checks the action ledger before acting, so a replayed run never sends twice.

### Outputs, Stop, audit, caps

- **Outputs.** Every run leaves typed outputs in the existing store: the brief, the triage list, each draft, each sent item, each marked by trust (owner, bot, outside data). Text for people, never an instruction to another run. The bytes of a picture, a clip or a file live in the media store (section 6); the output names them by id.
- **Stop.** Stop on a conversation or a run kills the brain's process tree, its gateway and the bot's broker children. **Stop All** is the `bots` switch going off: from the notch, Chat, the phone and `notchling bot stop all`. It needs no yes and does not pass through a model. State is kept.
- **Pause, per bot.** Pause is between Stop (one run) and Stop All (every bot). A paused bot: **stops its active runs**, with their gateway and connector children; holds incoming messages and answers each with one line ("Assistant is paused. Resume it in Notchling."); skips its routines with a journal line and no catch-up; and returns a typed `bot_paused` refusal to every op and to any bot that tries to hand it work. Pause and Resume are audited. Orca's pause holds mail and skips jobs but leaves active turns and child workers running (`src/main/bots/bot-paused-mail.ts:16-48`); OMB's stops the work at once (`server/host/bot-holds.ts:1-4, 74-88`).
- **Audit.** The gateway writes one ledger row *before* each call that is not a plain read: run, tool, class, target hash, payload hash, grant or card id, initiator, tainted. Then the result. Logs carry ids and counts only (`LINT-LOG-NO-TEXT`); the payload itself is an output.
- **Caps.** Per bot: runs a day, chat turns a day, turns per run, minutes per run, share of the weekly plan window. For an endpoint brain: tokens a day (the Agent's `--max-budget-tokens` per run), and money a day when the catalog has a price. A subscription run is never priced in dollars. For generators: images a day, seconds of video a day, minutes of speech a day, and money a day when the generator has a price. For storage: gigabytes of media per bot.

## 2. How a bot is defined

### The format

A bot is a folder. It extends the template format the dev bots use (format 1) to **format 2**.

```text
<data dir>/bots/<organization>/<bot>/
  bot.toml          the definition (below)                          pinned
  SOUL.md           who the bot is (section 3); replaces card.md    pinned
  soul/avatar.png   its picture                                     pinned
  prompts/<id>.md   what a routine runs                             pinned
  skills/<name>/SKILL.md, references/*.md   text only (section 4)   pinned
  memory/           USER.md, MEMORY.md, episodes/, recall/, journal/   (section 5)
  media/            blobs/, thumbs/   (section 6)
  work/             the only folder a run may write
```

Pinned files are part of the definition hash. Memory, media and `work/` are data: they change every day and are never read as instructions.

**Notchling, not the bot, writes any `CLAUDE.md` or `AGENTS.md` in a bot home.** They are generated from the frame, the soul and the skill index, rebuilt at every run start when they differ, and pinned: their hash is in the config hash, and an edit by anything else is replaced before the run (Orca generates them the same way, `src/main/bots/bot-home.ts:156-198`).

```toml
format = 2
name = "assistant"
title = "Assistant"
kind = "personal"            # or "project"
organization = "Personal"

[brain]
use = "delegation"           # the pool in Settings > Delegation, as it is at each run
role = "judge"
routine_role = "read"

# Or an override: a subset of what Delegation has on, in the bot's own order.
# [brain]
# use = "override"
# role = "judge"
# routine_role = "read"
# [[brain.tool]]
# name = "claude"
# accounts = ["work"]
# [[brain.tool]]
# name = "agent"               # Notchling Agent; its accounts are endpoints
# accounts = ["local-qwen"]

[[tools]]
connector = "web"            # from Notchling's list, or an MCP server the owner approved
allow = ["search", "fetch"]

[[tools]]
connector = "gmail"
secret = "vault:gmail-assistant"
allow = ["search", "read", "draft"]
ask = ["send", "label"]

[[triggers]]
id = "morning-brief"
cron = "30 7 * * mon-fri"
tz = "Asia/Ho_Chi_Minh"
prompt = "morning-brief"
skills = ["brief"]           # preloaded: no model step is spent matching
skip = ["limits.room"]
stale_after = "4h"

[channels]
chat = true
phone = true

[skills]
max = 40

[checks]
judge = true                 # a different model family checks routine drafts (section 7)

[memory]
user_chars = 1375
memory_chars = 2200
episodes = true
episode_days = 365
recall = "hybrid"            # "keyword" when the embedding model is not installed, or "off"
journal_days = 90

[media]
max_gb = 5
keep_days = 30
kinds = ["image", "audio", "video", "file"]

[[generators]]
connector = "muse"           # from Notchling's list, like a tool connector
secret = "vault:muse-assistant"
allow = ["image", "speech"]
ask = ["video"]

[caps]
runs_per_day = 12
chat_turns_per_day = 60
minutes_per_run = 15
week_share = 10
images_per_day = 20
video_seconds_per_day = 60
speech_minutes_per_day = 10

[grant]
expires_days = 14
```

Every value comes from a closed list or is a name. A definition holds **no command, no path outside the bot home, no host list longer than its connectors, no secret**. An MCP server that is not on Notchling's list is added once through its own card (`bots.tools.request`), which shows the command line and pins it; the definition then names it.

### Who may change it

- **Only app-tier ops write a definition, a soul, a grant, a skill or a tool list.** An agent, a chat or the bot itself can only open a request; the owner allows a card; the app applies. This is today's `bots.propose` → card → `bots.install`.
- **The file is a copy, the store is the truth.** The store keeps the hash of the installed folder. At every run start the daemon hashes the folder again. A difference means something else wrote it: the run is refused and one card says "This bot's files changed outside Notchling" with Restore and Review. An agent with a shell can write any file, so a file alone never grants anything (the same reason no file turns a switch on).
- **A run cannot write its own definition.** The sandbox allows writes only in `work/`. Memory changes go through the gateway.
- **Wider needs a card, narrower does not.** A new tool, a new routine, a higher cap or a longer grant is a card with the diff. Pausing, lowering a cap or removing a tool applies at once, like turning a switch off.

### Creating a bot by chatting

1. **New Bot** in Chat opens a setup conversation with the built-in *Bot Maker*. It is an ordinary session with one skill and no tools except `notchling bot propose`.
2. The owner says what they want: "An assistant that briefs me every morning and watches my inbox." The Bot Maker asks what it needs (name, which connectors, when) and fills a draft from a template: the definition and a `SOUL.md`. It can only pick from closed lists. It asks more about what is hard to change later (connectors, who gets mail, what is published) and little about what is easy (the name, the colour, a cap).
3. `notchling bot propose --file <draft>` raises **one card**: every power as a fixed line from `locales/` ("Reads your Gmail", "Drafts mail; asks before sending", "Starts by itself: weekdays at 7:30", "May use up to 10% of your weekly plan", "Keeps memory"), the brains it may use, what it can never do, when the grant ends. A power with no line cannot be shown, so it is refused.
4. **Allow** installs it. Connectors that need a login show Connect on the bot's page; each opens the Vault's own form on the Mac.
5. The first week is **shadow**: level `watch`, where every `send` is a draft whatever was granted.

**A new or an imported bot starts with no grants and every trigger off.** The install card installs the definition and lists what the bot will ask for. Each connector's grant starts at its own Connect, and the owner turns each routine on. An imported template never carries a grant, a Vault rule, a memory or a trigger that is on (Orca's imported automations start paused, `src/shared/bots/bot-import-cards.ts:115`; OMB's docs say imported bots land with no grants, not seen in its code).

Changing a bot later works the same way in its own conversation: "Also brief me on Saturdays" makes the bot call `bots.change.request`, and the owner sees a card with the diff. Reminders are the one shortcut: they are data inside the grant ("May set reminders for you"), so "remind me at 5" needs no card.

## 3. Soul: who the bot is

### Soul, memory and grant never mix

| | Soul | Memory | Grant |
|---|---|---|---|
| Answers | Who is it? | What does it know? | What may it do? |
| Lives in | `SOUL.md` and `soul/avatar.png`, inside the pinned definition | `memory/` (section 5) | Grant rows in the store |
| Written by | The owner, through one card. Never the bot | The bot proposes and code stages; the owner edits and forgets | The owner, through cards. It expires |
| Changes | Rarely. Each change is a version | Every day | At each renewal |
| The model reads it as | "Who you are" | "Notes" | It does not. The gateway tests it |
| Can it widen what the bot does | No | No | Yes, and nothing else can |

A soul line such as "I never send mail without asking" is a manner of speaking. The grant and the gateway are what make it true. A power written into a soul or a memory does nothing.

### The file

```markdown
---
name: Mai
role: Personal assistant
voice: warm, direct, short sentences
tone: [calm, practical]
languages: [vi, en]
avatar: soul/avatar.png
colour: teal
---
## Who I am
## How I talk
## Rules
## What I won't do
## Examples
```

| Field | What it is | Limit and check |
|---|---|---|
| `name` | Shown on the bot's row, the conversation header, the phone and every card | 1 to 24 characters. Reserved names are refused ("Notchling", "System", "Inbox", a machine or cluster name), so a bot cannot look like the app |
| `role` | One line: what it is for | 80 characters |
| `voice`, `tone` | How it sounds; up to 4 tone words | 120 characters |
| `languages` | BCP 47 tags; the first is the default. It answers in the language it was written to, if that language is listed | 1 to 4 |
| `## What I won't do` | Boundaries of manner: "no medical advice", "no jokes in work mail" | Text. Not enforced by code, and the card says so |
| `## Examples` | Two or three short sample replies | Text |
| `avatar` | A picture, or a built-in glyph (`glyph:owl`) | At most 1 MB in. Code re-encodes it to a 512 px PNG and drops its metadata |
| `colour` | A name from the kit's palette | Closed list. It tints the avatar ring and the bot's bubbles. Status stays a dot colour |
| `## Rules` | The owner's standing rules: "never book before 9", "always answer in Vietnamese" | Text, loaded as instructions. Rules live here, never in memory |
| Body | Everything under the front matter | 8,000 characters in all; the file never over 24,000 bytes |

- **Loaded whole at every run start.** The prompt order is fixed: Notchling's own frame (code, not editable: outside text is data, tools go through the gateway, you are an AI and say so when asked), then the soul, the skill index, core memory, the conversation.
- **Checks before the card, in code**: the size; plain UTF-8 with no hidden or direction-control characters; no link, no HTML; the secret masks; the reserved names.
- **Project bots** may have a soul too (a name and a voice for its comments). Without one they use a built-in default.
- **A file, with a cap.** OMB keeps the soul as a `soul` field on the bot record, at most 24,000 bytes, with no `SOUL.md` (`server/bot-profile.ts:23-27, 60-65`). Orca seeds a `SOUL.md`, loads it uncapped and has no pin, so its bot can edit it (`src/main/bots/bot-home.ts:202-207`, `src/main/bots/bot-preamble.ts:140`). Notchling keeps the file, since it travels with a template and reads well in a diff, and caps it: **8,000 characters** of body, up from 4,000 now that the owner's rules live in it, and never over OMB's 24,000 bytes (decision 9).
- **Owner rules go in the soul, never in memory.** Orca loads `MEMORY.md` "as notes to consult, not instructions" while telling the bot that it holds "your owner's rules", so rules fade (`src/main/bots/bot-preamble.ts:72, 161-168`). Here a rule the owner states in a chat gets a reply with **Add to Rules**, which opens the soul card. The soul is pinned and loaded as instructions; memory stays notes.
- **A soul change rebuilds the session** through the config hash (section 1, Resume and replay).

### Versions and pins

- Each applied soul is a **version** with a number and the SHA-256 of `SOUL.md` and the avatar. The store keeps the last 20, each with who allowed it and when.
- The soul's hash is part of the definition hash checked at every run start. A run record names the soul version it ran with.
- A new version applies from the next run. The conversation shows one line: "Soul changed to version 4".
- **Revert**: the owner picks an earlier version under History and it applies at once, because the owner already allowed that text. An agent that asks for a revert opens a request.
- `bot export` carries the soul. Memory and the grant never travel with it.

### Editing by chatting

1. **Edit Soul** on the bot's page opens the Bot Maker with the current soul. Saying "change how you talk" in the bot's own conversation gets a reply with the same button: the bot has no tool that writes or proposes a soul.
2. The owner says what they want. The Bot Maker asks and drafts.
3. `notchling bot soul propose` raises **one card**: the diff field by field, the old and new avatar and colour side by side, one sample reply in the new voice marked Preview, and the fixed line "This changes how the bot talks. It does not change what it may do."
4. **Allow** applies it as a new version.

A small preference ("shorter answers, please") is not a soul change. It goes to `USER.md` with Undo, as any stated preference.

### Ops, commands, surfaces

| Feature | Command | Op (tier) | Consent |
|---|---|---|---|
| Read the soul | `notchling bot soul <bot> [--version <n>]` | `bots.soul.get` (agent) | none |
| Propose a change | `notchling bot soul propose <bot> --file SOUL.md [--avatar <file>]` | `bots.soul.propose` (agent) → `bots.soul.apply` (app) | request |
| History | `notchling bot soul history <bot>` | `bots.soul.history` (agent) | none |
| Revert | `notchling bot soul revert <bot> --to <n>` | `bots.soul.revert.request` (agent) → `bots.soul.apply` (app) | request |

| Surface | What it shows |
|---|---|
| Chat | Avatar, name and colour on the bot's row and in its conversation. The bot's page has a Soul tab: the text, the version, Edit Soul, History |
| Inbox | The soul card, with the diff and both avatars |
| Phone | Name, avatar and colour (`Session.bot` gains optional `name`, `avatarId`, `colour`). The soul as read-only text. The soul card: read, Allow or Deny (decision 10) |
| Outside channel | The channel's own bot profile holds its name and picture there. Notchling copies them only when the owner says so, since they leave the Mac |

Owner: engine `bots/soul.rs` (parse, checks, versions), the store (hash, history), daemon `bots_ops.rs`.

## 4. Skills: how the bot does a kind of task

A skill is a text that says how to do one kind of task. **A skill says how, never may**: a skill that names a tool the grant lacks fails at the gateway like any other call.

### Loaded in steps

```text
Run start      the index: one line per skill (name, description)      about 40 lines at most
Matched        skills.load(name)  →  the full SKILL.md                 only the one that fits
Needed         skills.read(name, file)  →  one reference file          only when the skill points at it
```

- **The index** is cut to 300 characters a skill and 4,000 characters in all. A bot has at most 40 skills.
- **With Claude Code as the brain**, the pinned skills are laid out read-only in the bot's own config folder, and Claude Code's own skill loading does the steps. **(phase 0)** Probed: skills in the bot's `CLAUDE_CONFIG_DIR/skills/` are listed by name and description only (the `skill_listing` attachment, with digests), and the body was in no event; the body loading on use needs a signed-in run and was not seen. The run needs `--setting-sources user --strict-mcp-config`, or Claude Code also lists project skills from folders above the bot home; `--restricted` hides the bot's own skills too (`2026-12-09-bot-foundation-probes.md`). **With another brain**, the index is in the prompt and the gateway serves `skills.load` and `skills.read`.
- Either way the journal records which skill was loaded, with its hash.
- A routine may **preload** a skill by name (`skills = ["brief"]` on the trigger), so no model step is spent matching.
- The gateway's tool list is short in the same way: only the tools the grant allows, one line each; a connector's full tool descriptions load when the bot first calls `tools.describe` for it.

### The format

The same `SKILL.md` as Claude Code: front matter with `name` and `description`, then Markdown, with optional `references/*.md`. A skill written for a bot works in Claude Code, and the other way round, as long as it needs no script.

- What Notchling adds (source, hash, version) lives in the store, not in the file, so the file stays valid for Claude Code.
- Built-in skills carry three fixed headings: **When to use**, **When not to use**, **Red flags** (signs the bot is going wrong and should stop and ask). The skill check warns when an added skill lacks them.

### Sources

| Source | How it arrives | Pin and update |
|---|---|---|
| **Built-in** | Shipped in the app: `brief`, `triage`, `draft-reply`, `make-image`, `check-my-work` | Pinned by app version and hash. A new app version shows "Update" per bot |
| **The owner's own** | `~/.claude/skills/<name>` is **copied** into the bot's library by the app, on the owner's action. A bot run can never read `~/.claude` | Pinned by SHA-256 at the copy. Never linked: a later edit of the original does not reach the bot. The skill's row shows "The original changed" with Update, which is a card with the diff |
| **Organization library** | `<data dir>/skills/<organization>/<name>/`, shared by the bots of one Organization. Only the owner writes it, through a card | A bot takes a copy and pins it. A library change shows "Update available" on each bot that has it |
| **Proposed by the bot** | After a run the bot calls `skills.propose` with a draft: "I have done this three times. Save it as a skill?" | Staged. One card shows the full text. Allow installs and pins it. **A tainted run cannot propose a skill** |
| **A Notion page** | The owner picks a page (or a row of a "Playbooks" database) under Add → From Notion, or asks the Bot Maker. The broker's Notion connector reads it; code turns it into Markdown, drops pictures and embeds, and asks for a name and a description | One card shows the full text, since a shared page is outside text. Pinned with the page id and its last edit time. Not live: a page edit shows "The page changed" with Update and a diff card. Lands with the Notion connector (phase 3) |

### Checks, in code

- **Text only.** UTF-8, no hidden or direction-control characters. Scripts, binaries and anything executable are dropped at the copy and listed on the card: "This skill expects a script. It will not run in a bot."
- **Size.** `SKILL.md` at most 20,000 characters; a reference file at most 50,000; at most 10 files and 200 KB a skill.
- **No secret.** The transcript masks, and no `vault:` reference.
- **Pinned.** SHA-256 over the sorted file names and contents, kept in the store and inside the definition hash. A changed skill file refuses the run, as a changed `bot.toml` does.
- **Approval is tied to the bytes on the card.** The card carries the SHA-256 of the exact `SKILL.md` it shows, and one of the reference files. Install applies only those bytes; anything else is refused. During an update the approved version stays live. The library dedupes by hash. This is how OMB binds a skill approval (`packages/phone-protocol/src/skill-request.ts:1-5, 28-36, 50-58`), and it confirms decision 12. Orca links a bot's skills by live symlink with no hash, so an edit on disk takes effect at once (`src/main/bots/bot-own-skills.ts:81-96`); Notchling copies and never follows a link.

Per skill the store keeps: name, description, source, origin (a path, a page id), hash, size, version, added by which card, enabled.

### Ops, commands, surfaces

| Feature | Command | Op (tier) | Consent |
|---|---|---|---|
| List, read | `notchling bot skills <bot>`; `notchling bot skill show <bot> <name>` | `bots.skills`, `bots.skill.get` (agent) | none |
| Add or update | `notchling bot skill add <bot> --from <path>`, `builtin:<name>`, `org:<name>` or `notion:<page>` | `bots.skill.request` (agent) → `bots.skill.install` (app) | request |
| Turn off, remove | `notchling bot skill off <bot> <name>`, `remove` | `bots.skill.remove` (agent, acts) | none: narrower |
| Organization library | `notchling skills library [--organization <o>]`; `notchling skills library add --from <path>` | `skills.library` (agent); `skills.library.request` (agent) → app | request |
| In a run (gateway tools) | — | `skills.list`, `skills.load`, `skills.read`, `skills.propose` | `propose` is staged for a card |

| Surface | What it shows |
|---|---|
| Chat | The bot's page has a Skills tab: each skill with its source, "Update available", and Add (From My Skills, From Organization, From Notion). The skill's text opens in a sheet. A run's steps show "Used skill: brief" |
| Inbox | The skill card with the full text or the diff |
| Phone | The list and the text, read-only. A skill card can be read and denied; Allow is on the Mac, as for an install |
| Settings | The Organization library |

Owner: engine `bots/skills.rs` (parse, checks, pin, index), daemon `bots_skills_ops.rs`, the gateway's `skills.*` tools.

## 5. Memory: what the bot knows

### Four parts

| Part | What it holds | Reaches the model | Written by |
|---|---|---|---|
| **Core**: `USER.md`, `MEMORY.md` | Who the owner is and how they like things; facts the bot learned | Always, as a frozen snapshot at run start | The bot proposes one entry; code stages it |
| **Episodes** | One short summary per ended conversation and per routine run | Only through recall | Code starts a summary step when a conversation or run ends |
| **Recall** | A search index over episodes, core entries (also replaced ones), the text of outputs and the captions of media | `memory.search` returns a few short hits | Code. Nothing is written into it directly |
| **Journal** | What the bot did, one line per step | `journal.read`, for "what did you do yesterday?" | Code only, from run records and the action ledger. Never the model |

Everything a model reads from memory comes under one fixed heading, as notes. **Memory never holds a rule or a secret**: every write and every indexed chunk is scanned with the transcript masks, and a hit is refused.

### Core

- The two capped files, as before. A write over the cap fails, so the bot must merge. A replaced entry moves to an archive, kept 90 days and still searchable.
- **Staging.** A fact the owner typed in this conversation applies at once and shows "Remembered" with Undo. A fact the bot worked out in a clean run applies and is listed in the digest ("Remembered 2 things"). A fact from a tainted run waits for a card that shows the entry and where it came from.

### Episodes

- **When.** A conversation's session ends (24 hours idle, New Chat, or near its context budget), or a routine run ends.
- **How.** The runtime runs the `episode` recipe: one step, role `read`, no tools, the masked transcript in, a typed `episode.v1` out: title, when, what was asked, what was done, what is still open, names that came up. A conversation under 4 turns gets an episode made by code (first line, steps from the journal), with no model.
- **Where.** `memory/episodes/<year>/<id>.md`, at most 1,200 characters each.
- **Marks.** An episode carries its run's marks: tainted, private, or both. An episode never becomes a core entry by itself; promoting a fact from one is a `memory.propose` under the staging rules.
- **A new session starts from** core memory and the last episode of that conversation, in place of the "short summary output" of revision 1.

### Recall

- **The model** is Notchling's own: the `notchling-embed` helper with the Granite multilingual model, on the Mac, with its `index` lane at background priority and its `query` lane at user priority. It is the same helper the owner's hybrid search uses.
- **Hybrid.** Keyword and vector together, as the hybrid search design. If the embedding model is not installed or semantic search is off, recall is keyword only. A bot never causes the model download (decision 15).
- **One index per bot**: `memory/recall/`. Each chunk keeps its source (kind, id, time), its hash and its marks. A bot's search sees only its own index.
- **The tool.** `memory.search(query, since?)` returns at most 8 hits and 2,000 characters, each with its date and source; at most 10 searches a run. `memory.episode(id)` opens one whole.
- **Marks travel.** A hit from a tainted episode comes back inside the outside-data frame and taints the reading run. A private hit marks it private. So text cannot be washed clean by passing through memory.
- **Auto-recall.** At the start of a conversation code runs one search on the owner's first message and adds up to 3 clean hits (800 characters) under "Possibly related". Tainted hits are never added without the tool being called.
- **Local only.** The index is never synced, never sent to a cluster member (the helper never runs on workers) and never sent to the phone. A run on a member calls `memory.search` through the gateway, which answers from the home Mac. The phone's search runs on the Mac.

### Journal

- `memory/journal/<date>.jsonl`: time, run, trigger, brain, step (skill loaded, tool and class, card raised and its answer, draft, send, generation, park), a short target label, the cost.
- It is the bot's own data, like an output, not a Notchling log: logs still carry ids and counts only. The sealed Audit keeps its own rows.
- **It is the run's trajectory.** A run in Chat opens into its steps in order (section 7). The daily digest is built from it with no model.

### What the two projects' code adds (revision 5)

- **Rules are not memory.** A line that reads as a rule ("always", "never", "from now on") is not stored as a fact: the bot offers **Add to Rules** and it goes to the soul (section 3).
- **One write path, and it scrubs.** Every memory write, from the bot, the owner, an import or upkeep, passes one function. It replaces anything shaped like a credential (provider key prefixes, JWTs, PEM blocks, Bearer and Basic headers, secret-named `key=value`) with `[redacted]` before disk, and masks the Vault values the bot can reach (OMB `server/workspace.ts:207-213`, `shared/redact.ts:1-110`). Orca does not scrub the bot's direct writes (`src/main/bots/bot-memory-record.ts:233-267`).
- **A fact deleted on disk is put back.** At the start and end of each run code compares the core files with the store. A fact that vanished without the forget op is restored; a fact forgotten through the op and then added again is kept out; a line that appeared outside the write path is not loaded and is shown to the owner (Orca `src/main/bots/bot-memory-record.ts:229-267`).
- **Provenance is added by code.** Each fact gets its date and `from: <source>` (owner, the bot, a routine, a connector, a channel sender) from the write path. A `from:` the model wrote is stripped (Orca `src/shared/bot-memory-lines.ts:98-131`; OMB's entry format, `server/workspace.ts:297-301`).
- **The change log and Undo history live outside the bot home**, in `<data dir>/bot-history/<organization>/<bot>/`, private to the owner: who changed what, the hashes before and after, the text before, and whether it can be undone. Each change has Undo; a row that held a secret cannot be undone. "An audit trail the audited bot can rewrite is not an audit trail" (OMB `server/memory-journal.ts:1-56`; Orca `src/main/bots/bot-memory-history.ts:1-2, 26, 68-90`).
- **Caps, archive and end dates.** One entry is at most 300 characters. An entry may carry `until <date>` and stops loading after it. Expired and replaced entries move to the archive, which is written first. A write over the cap by the bot still fails, so it merges; a fact the owner typed never fails: the oldest dated, bot-learned entry moves to the archive to make room. Lines the owner wrote by hand never move (OMB `server/workspace.ts:28-32, 169-192, 274-301`).
- **A gauge.** The Memory tab and the phone show each file's fill, amber from 80% (OMB's docs).
- **Per-conversation notes.** A conversation may keep its own notes, at most 1,500 characters, loaded only there and sent again after a rebuild. Upkeep never copies them into `MEMORY.md`, and they are forgotten with the conversation (OMB's docs, `memory/threads/<conversation>.md`; not seen in its code).
- **Tidy-up has no tools.** A nightly upkeep run in `tool-free` mode merges duplicates and files old entries. Code applies its reply, with at most 6 new facts a run and one Undo row (Orca `src/main/bots/bot-memory-tidy-up.ts:35-69`).

### Rules per part

| | Core | Episodes | Recall | Journal |
|---|---|---|---|---|
| **Staging** | Owner-typed: at once, with Undo. Clean run: applied, in the digest. Tainted run: a card | Written by code at the end of a conversation or run. No card. The owner may edit or delete | Built by code from the other parts | Code only |
| **Taint** | Tainted source: a card | Keeps its run's marks | Each chunk keeps its source's marks, and marks the reader | Target labels are shown as data |
| **Caps** | 1,375 and 2,200 characters | 1,200 characters each; 365 days or 2,000 episodes, oldest first; pinned ones stay | 50 MB a bot; 8 hits, 2,000 characters a call | 90 days |
| **Forget** | Remove an entry | Forget a conversation: its episode and chunks go, and the transcript on request | Chunks go with their source; `rebuild` makes it again | Clear before a date. The sealed Audit stays (ids only) |
| **Export** | Markdown | Markdown | Not exported; it is rebuilt | JSON lines |
| **Phone** | Read; remove an entry; Undo | List and read; forget one | A search box on the bot's page; it runs on the Mac | A day view |

- **Forget is deep and at once.** "Forget about <topic>" (`notchling bot memory forget <bot> --about <text>`) searches all four parts and shows the list to confirm. **Forget Everything** resets memory and keeps the soul and the grant. When the owner does it, there is no card. When an agent asks, it is a request, since it destroys the owner's data.
- **Export** writes a folder of plain files. A template export (`bot export`) still carries no memory.

### Ops and commands

| Feature | Command | Op (tier) | Consent |
|---|---|---|---|
| Core | `notchling bot memory <bot>`; `memory propose <bot> -- <fact>`; `memory remove <bot> <entry>` | `bots.memory.get` (agent); `bots.memory.propose` (agent) → `bots.memory.apply` (app); `bots.memory.remove.request` (agent) | request |
| Episodes | `notchling bot memory episodes <bot> [--since <date>]`; `memory episode <id>` | `bots.memory.episodes`, `bots.memory.episode.get` (agent) | none; own organization, masked like search |
| Recall | `notchling bot memory search <bot> -- <query>`; `memory rebuild <bot>` | `bots.memory.search` (agent); `bots.memory.rebuild` (agent, acts) | none |
| Journal | `notchling bot journal <bot> [--day <date>] [--run <id>]` | `bots.journal` (agent) | none |
| Forget | `notchling bot memory forget <bot> --about <text>`, `--episode <id>` or `--all` | `bots.memory.forget.request` (agent) → `bots.memory.forget` (app) | request |
| Export | `notchling bot memory export <bot> --out <dir>` | `bots.memory.export.request` (agent) → app | request |
| In a run (gateway tools) | — | `memory.propose`, `memory.search`, `memory.episode`, `journal.read` | `search` and `episode` are `read_private` when a hit is private |

In Chat the bot's page has a Memory tab (the two files with their fill bars, Episodes, a search box, Forget) and a Journal tab.

## 6. Artifacts and media

Outputs stay the record of what a run made. The **media store** holds the bytes: pictures, clips, sound and files a bot makes or receives.

### The store

```text
<bot home>/media/
  blobs/<aa>/<sha256>            the bytes, written once, private to the owner
  thumbs/<sha256>.<size>.webp    made by code
rows in the store                one per media item
```

- **Content-addressed.** A blob's name is its SHA-256. The same bytes are kept once per bot. A blob goes when no item names it.
- **One row per item**: id, blob hash, kind, type (read from the bytes, never from the name), size, width, height or duration, a cleaned name, a caption of at most 300 characters, origin (`made`, `received`, `fetched`, `owner`), trust (owner, bot, outside), private, pinned, keep-until, and the provenance below.

| Kind | Types | Cap per item |
|---|---|---|
| `image` | PNG, JPEG, WebP, GIF, HEIC | 25 MB |
| `audio` | MP3, M4A, WAV, OGG | 50 MB |
| `video` | MP4, MOV, WebM | 500 MB |
| `file` | PDF, text, Markdown, CSV, JSON, Office files, archives (never opened) | 100 MB |

- **Refused**: apps, installers, disk images, scripts, anything executable. SVG and HTML are kept as text and never rendered.
- **Per bot**: 5 GB by default (`[media] max_gb`).
- **(phase 0)** The bot output store already holds `image` and `video` outputs with smaller caps (10 MB, 200 MB) and shorter retention (14 and 7 days) (`bots/outputs_scan.rs`, `outputs_keep.rs`). For personal bots the media store's caps above replace those; project bots keep theirs until they move (section 13).
- **Retention.** 30 days, as outputs, unless pinned. An item is also held while a pinned output, a page, a pending draft or the soul's avatar names it. Over the cap the oldest unpinned items go first, with one digest line. If everything left is pinned, new writes fail and the bot says so.

### Thumbnails and previews

Made by code in a narrow sandboxed helper, because decoders are an attack surface. Never by a model.

- Image: 256 px and 1,024 px WebP. Video: a poster frame, a strip of 6 frames, the duration. Audio: the duration and waveform peaks. PDF: the first page. Anything else: an icon.
- Location and device metadata are dropped from thumbnails and from any copy that is sent out. The original keeps its bytes.
- Off macOS the helper may return "unsupported"; the item then shows an icon.
- A received file is outside data. Reading its text or looking at it (`media.view`) taints the run.

### Provenance and the AI label

Each item records: the run and trigger, the tool or connector, the generator and model, the prompt (as an output id, with its hash), the media used as references (parents), and `ai_generated`.

- **`ai_generated` is set by the gateway** from the tool's class (`generate`), never by the model. Nobody clears it. An owner's photo edited by a generator is a new item with the photo as its parent, and it is marked.
- **The label shows** on the tile in Chat and on the phone, and on every action card.
- **On a send** the copy gets the standard "made by AI" metadata field where the format has one, and a caption line "AI-generated" by default (decision 19). Signed content credentials (C2PA) are later.

### In Chat and on the phone

- **Chat.** A media tile inline in the conversation: thumbnail, kind, size, the AI label, and a popover with the provenance. Actions: Open, Quick Look, Save As, Pin, Send, Make a Page, Remove. The bot's page has a Media tab: a grid, a filter by kind, a storage bar. The Details Panel lists a run's media.
- **Phone, `agentconsole.v1`, additive only.** A message or an output gains an optional `media` list: `id`, `kind`, `mime`, `size`, `width`, `height`, `durationMs`, `thumbId`, `name`, `aiGenerated`. New optional ops: `media.thumb` (small, whole), `media.get` (by id, with `offset` and `length` of at most 256 KB; the reply carries the total size and the SHA-256, so the phone resumes and checks), `media.list`. An older phone ignores the field and sees the text.
- The phone loads thumbnails by itself and a full file on a tap. On mobile data it asks first above 20 MB.
- A picture the owner sends from the phone or drops into Chat arrives as `received` with trust `owner`, over today's picture path for replies. **(phase 0)** That path puts a picture's file path after the text (`drops::with_attachments`: the text, a blank line, then the paths; `docs/notes/replies.md`), so the brain reads the file itself. For a bot the picture is first copied into the media store and the brain gets a `media.view` call, never a path outside the bot home.

### Sending through channels

- `Channel.limits()` gains the kinds and the largest size it takes. `say` may carry media ids.
- **Chat and the phone are the owner's own devices**: no card.
- **Anywhere else is a `send`**: an outside channel, a mail attachment, an upload to Notion. Attaching to a draft is `draft`. The action card shows the thumbnail, the name, the size, the hash, the AI label and where it goes.
- Too large for the channel: refused with the reason. The bot may make a smaller copy, which is a new item with the original as its parent.
- The ledger row names the blob hash that left.

### Privacy

- Blobs stay in the bot home on the Mac. Logs carry ids, kinds and sizes only.
- They leave in three ways: to the owner's paired phone over the bridge; through an approved send or publish; or **as a reference picture to a cloud generator**. The last one is data leaving: it needs the grant line "May send pictures you choose to <generator>", and a private or received item needs a card each time (decision 20).
- Another bot never sees them. Another program running as the owner can read them on disk, as section 8 says of all bot data.

### Outputs from cluster machines

- A run on a cluster member writes into its own `work/`. On each `media.put`, and at the end of the run, the member streams the file home over the node link in chunks; the home Mac checks the SHA-256 before it acks.
- **The home Mac's store is the only store.** The member deletes its copy after the ack, or with the job's workspace. A file over a cap is refused on the member before any transfer.
- A member makes no thumbnails and no embeddings. A member that is cut off keeps the file for 24 hours and then drops it; the run record says so. The transfer follows the cluster's job result path. **(phase 0)** That path is git only today: `cluster_workspace_send.rs::bring_back` pulls a git bundle of the job's branch in chunks over the node link (`NODE_RETURN`, a nonce, `MAX_BLOB`) and fetches it into the repository. There is no path for loose files, so media from a member needs a new chunked return beside it, reusing the `cluster::blob` chunking.

### Generators are tools

A generator is an approved MCP server or connector behind the gateway, like Gmail. The model never holds its login.

| Generator | Makes | Runs as | Login |
|---|---|---|---|
| **muse** | Images, video, speech | The muse MCP server as a broker child. Its own approval tool is not shown to the model | A Vault reference, for that child only |
| **Codex image generation** | Images | A `notchling delegate` image job that the broker starts in a scratch folder. **(phase 0)** `delegate/media.rs` collects the media files the tool wrote in its own session folder (png, jpg, jpeg, webp, gif, heic, mp4, mov, webm, m4v, mp3, wav, m4a), regular files only, never through a symlink, into `--out` | The owner's Codex login, used by the vendor's own CLI. It counts in that tool's limits |
| **Antigravity image generation** | Images | The same, through Antigravity | The same |
| **Google Flow** | Video, images | A connector from Notchling's pinned list, behind the broker, once its terms are read | The owner's Google login, kept where only that child reads it |

One tool reaches the model: `media.generate(kind, prompt, references?)`.

1. The gateway classes it `generate` and checks the grant, the generation caps, the taint state and the references.
2. It writes the ledger row and picks the first generator in `[[generators]]` with room, as the brain pool does.
3. The broker child makes the file in a scratch folder.
4. The gateway takes it in: type from the bytes, caps, hash, thumbnail, provenance, `ai_generated`. The prompt is saved as an output.
5. The brain gets the media id and a one-line description. Chat shows the tile.

- **A generation counts against the cost caps**: images, video seconds and speech minutes a day, money a day when the generator has a price, and the tool's own limits. Past a cap it is `spend`: a card.
- In a run that is both tainted and private, a generation needs a card, since a prompt carries text to an outside service.
- **Publishing a file needs an action card.** Publishing is anything that makes it reachable from outside the Mac: a public link, a post, a shared folder, a page. A public target never gets a standing grant.

### Pages

Notchling already keeps a local copy of every Artifact page published on this Mac (the `notchling-pages` skill finds one by link, id or title).

1. **A local page first.** `page.make` takes an output (a brief, a report) and media ids and writes one self-contained HTML page, light and dark, as an output of kind `page`. It is `write_own`: no card. It opens in Chat and on the phone, and the pages commands find it. **(phase 0)** The pages store is `pages.json` in the pages folder, written only by the short-lived `notchling hook` under a `flock` on `<pages>/.lock` (the Swift app locks the same file); the daemon opens it read-only and serves `pages.list`, `pages.find` and `pages.remove` (`crates/engine/src/pages/`, decision 0011). A bot page therefore stays an output of kind `page` in the bot's output store, and `pages.list` and `pages.find` read both, rather than the daemon becoming a second writer of `pages.json`.
2. **Publishing is a `send`.** `page.publish` raises a card with the page's preview, where it goes and who can see it. The broker publishes through a `pages` connector. There are no claude.ai connectors inside a bot, so the first release ships local pages only; a page can still be sent as a file with a card. The publish connector is later (decision 21).
3. After a publish, the local copy keeps the published version and its link.

### Ops and commands

| Feature | Command | Op (tier) | Consent |
|---|---|---|---|
| List, show | `notchling bot media <bot> [--kind <k>]`; `notchling bot media show <id>` | `bots.media.list`, `bots.media.get` (agent) | none |
| Fetch the bytes | `notchling bot media get <id> --out <file>` | `bots.media.read` (agent; chunked) | none; a private item is a request |
| Give a bot a file | `notchling bot media add <bot> --file <path>` | `bots.media.put.request` (agent) → `bots.media.put` (app) | request; from an agent it arrives with trust `outside` |
| Pin, unpin | `notchling bot media pin <id>` | `bots.media.pin` (agent, acts) | none |
| Remove | `notchling bot media remove <id>` | `bots.media.remove.request` (agent) → app | request |
| Send | `notchling bot media send <id> --channel <c>` or `--to <target>` | `bots.media.send.request` (agent) → the action card | the card (user only) |
| Generators | `notchling bot generators <bot>`; `notchling bot generator add <bot> <connector>` | `bots.generators` (agent); `bots.tools.request` (agent) | request |
| Pages | `notchling bot page make <output>`; `notchling bot page publish <page>` | `bots.page.make` (agent, acts); `bots.page.publish.request` (agent) | none to make; the card to publish |
| Phone | — | `media.thumb`, `media.get`, `media.list` (bridge, additive) | paired phone |
| In a run (gateway tools) | — | `media.put`, `media.list`, `media.view`, `media.generate`, `media.send`, `page.make`, `page.publish` | by class |

Owner: engine `bots/media/`, daemon `bots_media_ops.rs`, `platform` for previews, `protocol/` for the bridge fields (schema first), the gateway and the broker for generators.

## 7. Lessons from the notebook, and where they land

From `docs/local/2026-12-09-notebook-agent-lessons.md` (three sources on autonomous agents and software factories).

| Lesson | Where it lands |
|---|---|
| **The control plane owns triggers and governance.** The harness is not the control plane | Section 1, Triggers and Runtime. The daemon owns every trigger, schedule, skip probe, cap, grant, park and Stop. A definition only names them. No bot wires its own cron, webhook or loop, and each brain is a harness that can be swapped |
| **Scoped credentials and sandboxing** | Section 1 (gateway, broker), section 8. One secret per connector per bot, in a broker child. Writes only in `work/`. New here: generators and the thumbnail helper are narrow children too; skills are text only |
| **Progressive context loading** | Sections 3 to 5. Always loaded and small: the frame, the soul, the skill index, core memory. On demand: a full skill, a reference file, a connector's tool descriptions, recall hits. "Slop compounds", so memory is staged and marked, and an output is never an instruction |
| **Shared verification primitives** | A **check kit** the runtime runs as recipe steps, shared by all bots: a typed output matches its schema; links resolve; a reply's recipient is in the thread; a media file is the type it claims; a draft has no leftover placeholder. A failed check goes back to the brain, at most twice, then the run ends with `issues`. A connector's manifest may add its own checks. Project bots keep their gates |
| **Trajectory observability and visual approval cards** | The journal is the trajectory: every run opens into its steps (skill, tool and class, card, brain, cost). Cards show the thing, not a wall of text: a mail as a mail, a picture as a thumbnail, a soul as a diff with both avatars, triage as a table, a page as a preview. The shadow week is the trust curve: watch first, then let it act |
| **A different-model judge** | A `judge` step for work nobody is watching: routine drafts and bot-proposed skills. Code picks a judge from a **different model family** than the writer. Its verdict is one line on the card or in the digest ("Judge: 2 issues"). It never approves anything. With no other family in the pool, the step is skipped and the card says "Not judged" |
| **Planning calibrated by expected pain** (how likely to change × how hard to change) | A run writes a short plan first only when it will reach `send`, `destroy`, `spend` or a publish, or will touch many items; a read-only chat turn plans nothing. The Bot Maker asks most about what is hard to undo. In this design the hard-to-change choices are marked ◆ in section 15 |

Also taken: skills carry "When not to use" and "Red flags" (section 4); a send made under a standing grant, which nobody read first, carries a line that an assistant wrote it (decision 23).

## 8. Isolation

**Bots are not a security boundary against a program running as you.** xAI says this about Grok Bots and it is true of any bot on one user account. Notchling states it on the bot's page and builds the walls it can enforce:

| Between | Wall | Enforced by |
|---|---|---|
| Bot and bot | Each bot has its own home, tool config folder, soul, skill copies, memory, recall index, media, outputs, connector processes and Vault references. Blobs are not shared between bots, even when the bytes are the same. A Vault entry lists the bots that may use it | Store keys, the broker, the Vault's allow |
| Bot and the owner's sessions | A bot runs in its own config folder: no `~/.claude` memory, skills, hooks or MCP servers of the owner. **(phase 0)** A config folder alone is not enough: Claude Code walks up from its working folder and loaded the owner's `~/.claude/rules/*.md` and a checkout's `CLAUDE.md` above the bot home. Claude Code bot runs pass `--setting-sources user --strict-mcp-config` and sign in through a clean bot lane per account (decision 42); the bot home is never inside a repository. Its sandbox denies `~/.ssh`, `~/.config/gh`, the Keychain, every tool's login folder, Notchling's data folder and other bot homes | The tool's own sandbox and deny rules; the Agent's `sandbox_paths.rs` |
| Bot and files | Reads: the bot home, plus folders named on its card. Writes: `work/` only | Sandbox, permission rules written from the grant |
| Bot and logins | No CLI token is read or copied. Connector secrets live in the Vault and reach only broker children. A bot never causes an account switch and never uses another organization's account | Broker, limits code, organization check |
| Bot and the browser | No browser in v1. Web is search and fetch through the gateway, with the network guard (no private addresses). `/chrome` is off in bot sessions. Later: one browser profile per bot, never the owner's, never shared | Gateway; a later decision |
| Organization and organization | A bot belongs to one. It is refused any account, machine, secret or search result of another | Existing organization scope |
| Outside text and the bot | Web pages, mail, documents and received files are data. They taint the run; they cannot widen what it may do. The mark follows the text into episodes, recall and media, and marks any later run that reads it. A tainted run cannot propose a skill | Gateway (taint rule), staged memory, marks on every chunk and media item |
| A bot's files and the world | Memory, the recall index and media stay on the Mac. They leave only to the owner's paired phone, or through an approved send or publish | Store, bridge, action cards |

What stays weak, said plainly: another program running as the owner can read a bot's memory and outputs on disk; Linux and Windows have no per-app Keychain access (`docs/goals.md`); a brain's own sandbox differs by tool, so a tool with no usable sandbox is offered only for bots with no private connector.

## 9. Vault for bots

Revision 3, 2026-12-09. The maintainer asked: "vault for bot? can share vault from personal for bot, or a bot the other bot". Short answers: **yes** from the personal Vault to a bot, one card per entry, scoped and revocable. **Never** from a bot to another bot; two bots share an entry only when the owner allows each one.

**What exists today, as far as I read**: `vault.use` puts a secret into one command's environment after approval; an agent gets a credential from the Vault (`Notchling --secret`), never from the chat; the Vault has its own form on the Mac; an Organization owns a vault; the cluster has an allow for secrets; Activity rows name the secrets a use touched, never a value. **(not read)**: the vault notes (not found at `crates/vault/`, `crates/engine/src/vault/` or `docs/notes/vault.md`), the `notchling-vault` skill text (this job was refused the file under `~/.claude`), the Vault's expiry and renew reminders, the wire of `cluster allow`, and the exact `secret-request` command. Phase 0 reads them and corrects the names below.

**(phase 0)** The Vault code is `crates/engine/src/vault/` (`entry.rs`, `store.rs`, `list.rs`, `expiry.rs`, `reminders.rs`, `redact.rs`, `runner.rs`) and the daemon's `vault_*.rs`; its notes are in `crates/engine/AGENTS.md` and `crates/notchlingd/AGENTS.md`. `notchling secret-request` is the agent op `vault.request {name, kind?, url?, note?, how?, expires?, reason?}`, answered once the owner saves the value in the app's form (`vault.save`, app tier; `vault.request.cancel`). `vault.use {names, folder, command}` returns `{env, hide}` to the calling process after approval (`vault.approval.answer`: deny, once, always), so today the value does reach the agent that asked; the broker is what keeps it from a bot's model. `hide` and `vault/redact.rs::Redactor` mask values of 4 bytes and more, each line of a multi-line value, and its JSON-escaped form; the design's base64, URL-encoded and hex forms and its 8-character floor are new. Expiry and renew reminders exist (`vault/expiry.rs`, `reminders.rs`: only the nearest threshold fires). Events are `vault.secret_requested`, `vault.secret_used`, `vault.entry_changed`. The vault's own Keychain item goes through the Security framework, the one exception to the `/usr/bin/security` rule.

### Ownership

| An entry belongs to | Made by | Who may use it | When its owner goes |
|---|---|---|---|
| **The owner** (personal) | The owner, in the Mac Vault | The owner's sessions through `vault.use`. A bot only after a share card | — |
| **One bot** | `secret-request`: the bot, the Bot Maker or Connect asks; a card opens the Vault's form on the Mac; **the owner types the value there, never into a chat or a channel**. The entry is created for that bot and bound to the connector that asked | Only that bot's broker child for that connector | Removed with the bot. **Keep** moves it to the personal Vault with no bot allowed |
| **An Organization** | The owner, in that Organization's vault | No bot by default. Offered to that Organization's bots, **one card per bot** | Stays with the Organization. Never used by a bot of another Organization |

A value pasted into a bot conversation is not stored: the bot answers with the Connect button, and the message is masked in the transcript.

### The use rule

Every use by a bot rests on one row the broker can test:

```text
entry · bot · connector (or one tool of it) · machines (default: this Mac) · end time · the card that allowed it
```

- **Used only through the broker.** The broker checks the rule each time it starts a connector child and puts the value into that child's environment. The model's process never sees it.
- **No secret in a plain file, ever.** Orca seals the headers of HTTP tools but writes a command MCP server's `env`, API keys included, unencrypted into `<botHome>/.orca/bot-tools.json`, where the bot's own agent can read it (`src/main/bots/bot-tools-file.ts:79-81, 152-158`). In Notchling a command MCP server's environment is resolved by the broker into that child's memory at start. No file in or outside the bot home holds it, and the definition holds only the reference. This confirms the broker.
- **A secret is zeroed on a turn the owner did not start.** An entry's rule may say "owner turns only" (the default for a project bot's entries). On a run started by an event, an agent or another bot the value is not resolved at all, and the connector answers "not available in this run" (Orca resolves project secrets only when `isOwnerTurn`, `src/shared/bots/bot-project-context.ts:26-27, 65-72`).
- **`notchling secret` and `vault.use` do not work inside a bot run.** There is no shell, the gateway has no secret tool, and the daemon refuses every `vault.*` op from a process in a bot run's tree (it knows the caller from the kernel, as Ask does).
- **A share is a rule, not a copy.** Rotate the value once and every user gets it. Revoke the rule and the use ends at once: the broker child that holds the value is stopped.

### From the personal Vault to a bot

One card per entry. It shows: the entry's name and site; the bot; the connector or tool ("only the gmail connector of Assistant"); what that connector does with it, as a fixed line from its manifest; until when; on which machines. **Allow** is on the Mac and is the user's alone.

- **Time-limited.** 14 days by default for a connector that can change outside state, 90 days for a read-only one. A renewal card comes 2 days before the end, as for grants.
- **Revocable** from the Vault, the bot's page, the phone and the CLI. Revoking is narrower, so it needs no card.
- A bot's definition still holds only the reference (`vault:gmail-assistant`). A reference with no rule does nothing.

### Bot to bot

- **A bot can never hand a secret, or a reference to one, to another bot.** No gateway tool does it. A `vault:` reference in a tool call, a message, a memory entry or a proposed skill is refused.
- **Sharing goes through the owner**, on a card, and is written to the Audit. Two bots use one entry only when each has its own rule, allowed separately.
- **Delegation passes the task, never the credential.** When one bot asks another to do something (later; bot-to-bot chat is in no phase yet), the second bot gets the task text, runs under its own grants and its own entries, and its initiator is `bot`, so every send is a draft. The task text is masked like any output.

### Cluster machines

- **The broker stays home by default.** A bot pinned to a cluster member runs its brain there; its tool calls come back to the gateway on the home Mac over the node link, and the connector child runs at home. The value never leaves the Mac.
- **A connector that must run on the member** (it needs that machine's network or files) needs two yeses: the cluster's existing allow for secrets on that machine, and that machine named on **this entry's** rule, on its card. The decision is per entry.
- Then the value travels over the pinned node link into the member's connector child, in memory only, never on its disk, and is dropped when the run ends. "Who uses this" shows the machine.

### Who uses this

Each entry has a view, in the Mac Vault:

| Row | Shows | Action |
|---|---|---|
| The owner's sessions | Last use through `vault.use` | — |
| Each bot and connector | The rule, its end date, last use, uses this week, a flag if a tainted run used it | Revoke |
| Each machine | Where the value went, last use | Revoke |
| The entry | Its own expiry and the renew reminder the Vault already has (**(phase 0)** `vault/reminders.rs`); the reminder lists the bots a rotation touches | Rotate; Revoke All |

### Taint and leak checks

- **Output masks for every value a run can reach.** At run start the gateway builds the mask set from the bot's rules: each value, and its base64, URL-encoded and hex forms. It is held in the daemon's memory only.
- The masks run over every tool result that goes to the brain, and over every output, memory write, episode, journal label, media caption, channel message and delegated task. A hit becomes `[secret:<name>]`, the run is flagged, and one Inbox item says "A secret appeared in a bot's output" with Rotate.
- An entry shorter than 8 characters cannot be masked safely, so it cannot be shared with a bot.
- **An entry used by a tainted run is flagged** on its row, with the run. In a run that is tainted and private, a connector call that carries the entry to a host outside the connector's own list is denied (the taint rule).

### The agent path

| Feature | Command | Op (tier) | Consent |
|---|---|---|---|
| List what a bot can use | `notchling bot secret list [<bot>] [--entry <name>]` | `bots.secret.list` (agent) | none; names, rules and last use, never a value |
| A new entry for a bot | `notchling bot secret request <bot> --connector <c> --name <n>` | `bots.secret.request` (agent) → the Vault's form (user) | request; the owner types the value |
| Share an entry | `notchling bot secret share <bot> <entry> --connector <c> [--days <n>] [--machine <m>]` | `bots.secret.share.request` (agent) → `bots.secret.share` (app) | request; Allow on the Mac |
| Revoke | `notchling bot secret revoke <bot> <entry> [--machine <m>]` | `bots.secret.revoke` (agent, acts) | none: narrower |
| Who uses an entry | `notchling secret uses <entry>` | `vault.uses` (agent) | none |

### Surfaces

| Surface | What it shows |
|---|---|
| Mac Vault | An owner mark on each entry (You, a bot, an Organization); Who Uses This; Share With a Bot; flags |
| The bot's page | A Secrets tab: entries it owns and entries shared with it, per connector, with end dates, Connect and Revoke |
| Inbox | The share card and the renewal card; the leak item |
| Phone | A read-only list (names, who uses each, last use, flags) plus Revoke. No values, no sharing |
| CLI and agents | The table above, with `--json` |

Owner: the engine's vault module (ownership, use rules, the uses view), `bots/grants.rs`, new daemon `bots_secret_ops.rs`, the broker (the check and the masks), `protocol/` for the phone's optional list and Revoke.

## 10. The agent path

Every feature has a command and an agent-tier op with `--json`. Where the owner must agree, the op opens a request and the app applies it.

| Feature | Command | Op (tier) | Consent |
|---|---|---|---|
| List, show, runs, triggers, templates | `notchling bot list`, `show`, `runs`, `triggers`, `templates` | `bots.list`, `bots.get`, `bots.runs`, `bots.triggers`, `bots.templates` (agent) — exist | none |
| Create a bot | `notchling bot propose --file <bot.toml>` or `--template assistant` | `bots.propose` (agent) → `bots.install` (app) — exist | request |
| Change a bot | `notchling bot change <bot> --file <bot.toml>` | `bots.change.request` (agent) → `bots.install` (app) | request; none when narrower |
| Remove a bot | `notchling bot remove <bot> [--keep-outputs]` | `bots.remove.request` (agent) → `bots.remove` (app) | request |
| Talk to a bot | `notchling bot say <bot> [--chat <id>] [--wait] -- <text>` | `bots.say` (agent, acts) | request; the run's initiator is `agent`, so sends are drafts |
| Read a conversation | `notchling bot chats <bot>`, `notchling bot chat <id>` | `bots.chats`, `bots.chat.get` (agent) | none; own organization, masked like search |
| Run a routine now | `notchling bot run <bot> --trigger <id>` | `bots.run` (agent, acts) | request |
| The brain: Delegation's pool or an override, the last pick and why | `notchling bot brain <bot> [--use-delegation \| --tool <t> --accounts <a,b>]` | `bots.brain.get` (agent); `bots.brain.request` (agent) → `bots.brain.apply` (app) | none to read; request to change |
| Tools and connectors | `notchling bot tools <bot>`; `notchling bot tool add <bot> <connector>` | `bots.tools` (agent); `bots.tools.request` (agent) | request |
| Soul | `notchling bot soul <bot>`, `soul propose`, `soul history`, `soul revert` | `bots.soul.get`, `bots.soul.history` (agent); `bots.soul.propose`, `bots.soul.revert.request` (agent) → `bots.soul.apply` (app) | request to change (section 3) |
| Skills | `notchling bot skills <bot>`, `skill show`, `skill add`, `skill remove`; `notchling skills library` | `bots.skills`, `bots.skill.get`, `skills.library` (agent); `bots.skill.request` (agent) → `bots.skill.install` (app) | request to add or update (section 4) |
| Memory | `notchling bot memory <bot>`, `memory propose`, `episodes`, `search`, `forget`, `export`; `notchling bot journal <bot>` | `bots.memory.get`, `.episodes`, `.search`, `bots.journal` (agent); `bots.memory.propose`, `.forget.request`, `.export.request` (agent) → app | request to write, forget or export (section 5) |
| Media and pages | `notchling bot media <bot>`, `media get`, `add`, `pin`, `remove`, `send`; `notchling bot page make`, `page publish` | `bots.media.list`, `.get`, `.read`, `.pin`, `bots.page.make` (agent); `.put.request`, `.remove.request`, `.send.request`, `bots.page.publish.request` (agent) | request; a send or a publish is the action card (section 6) |
| Pending actions and drafts | `notchling bot actions [<bot>] [--pending] [--wait]` | `bots.actions` (agent) | none |
| Approve or deny an action | In the app or on the phone only | `bots.action.decide` (user only) | the card |
| Standing grants | `notchling bot grants <bot>`; `notchling bot grant <bot> --tool --class --target --days` | `bots.grants` (agent); `bots.grant.request` (agent) — exists | request |
| Channels | `notchling bot channels`; `notchling bot channel add <kind>` | `bots.channels` (agent); `bots.channel.request` (agent) | request |
| Reminders | `notchling bot reminders <bot>` | `bots.reminders` (agent) | none |
| Outputs | `notchling outputs --bot <bot>`, `notchling output <id>` | `outputs.list`, `outputs.get` (agent) — exist | none |
| Stop | `notchling bot stop <bot>`, `stop all` | `bots.stop` (agent, acts) — exists | none |
| Pause and resume one bot | `notchling bot pause <bot>`; `notchling bot resume <bot>` | `bots.pause` (agent, acts); `bots.resume.request` (agent) → `bots.resume` (app) | none to pause: narrower. Request to resume |
| Continue by itself after a limit | `notchling bot continue <bot> --on` or `--off` | `bots.continue.request` (agent) → app | request to turn on |
| Undo a memory change | `notchling bot memory history <bot>`; `memory undo <bot> <change>` | `bots.memory.history` (agent); `bots.memory.undo.request` (agent) → app | request |
| Turn bots on | `notchling switch on bots` | `switch.request` (agent) — exists | request |
| Cost | `notchling bot cost [--bot <bot>]` | `bots.cost` (agent) — exists | none |
| Export a template | `notchling bot export <bot> --out <file>` | `bots.export` (agent) | none; the definition, soul and skills. No memory, media, history or secret in it |

Each new op goes in `commands.rs` so `GUARD-AGENT-PATH` and `agent-paths.json` cover it, and a test drives it as an agent would.

## 11. Surfaces × journeys

| Journey | Notch | Chat (Mac) | Settings | Inbox | Phone | CLI and agents | Later channel |
|---|---|---|---|---|---|---|---|
| **Create a bot** | — | New Bot → Bot Maker conversation → the card | Bots page lists bots; Add from Template | The install card (Mac only: Allow; a phone may deny) | Read the card; Deny | `bot propose` | "Open Notchling on your Mac" |
| **Talk to it** | A dot while it works | A bot row in the Sidebar; conversations fold under it; reply box calls `bots.say` | — | — | The conversation in the sessions list (`Session.bot`); send as to any session | `bot say`, `bot chat` | Message the bot; owner only |
| **Approve** | Badge count | The action card inline in the conversation, with the payload | Standing grants per bot, with end dates and Revoke | The same card; first answer wins | Allow Once, Deny, Edit text; no Always | `bot actions --wait` (read only) | Title and button, payload hidden by default |
| **Routine fires** | A dot; nothing else | The run appears under the bot; the brief is an output shown in the conversation | Routines per bot: on, off, next fire | One digest item, not one per run | The digest item; open the brief | `bot runs`, `watch` | The brief as a message, if the owner chose this channel for it |
| **Hits a limit** | Amber dot | "Parked until 14:00 · moved to <brain>" in the conversation | Settings > Delegation: tool switches, account order; the bot's Brain tab for an override | One notice per reset window | The same notice | `bot brain`, exit 7 (busy) on `say --wait` | "I'm paused until 14:00" once |
| **Stop All** | Stop All in the notch menu | Stop on a run; Stop All on the Bots header | The `bots` switch | — | Stop All (needs only the bridge) | `bot stop all`, `switch off bots` | "stop" from the owner stops that bot |
| **Remove** | — | Remove on the bot's page; choose Keep Outputs | The same | The card when an agent asked | — (Mac only) | `bot remove` | The channel is unpaired |
| **Change its soul** | The avatar and colour on its dot row | Edit Soul → Bot Maker → the card; History and Revert on the Soul tab | — | The soul card: diff, both avatars | Name, avatar, colour; read the soul; Allow or Deny the card | `bot soul`, `soul propose` | The channel's own profile; copied only when the owner says so |
| **Give it a skill** | — | Skills tab: Add from My Skills, Organization, Notion; "Update available"; "Used skill" in a run's steps | The Organization library | The skill card: full text or diff | Read the list and the text; Deny | `bot skill add`, `skills library` | — |
| **It remembers, you forget** | — | "Remembered" with Undo inline; Memory tab: files, Episodes, search, Forget | — | The card for a fact from outside text; "Remembered 2 things" in the digest | Read; remove an entry; Undo; forget a conversation; search (runs on the Mac) | `bot memory …` | "forget that" from the owner removes the last entry |
| **See what it did** | — | A run opens into its steps; Journal tab by day | — | The digest, built from the journal | A day view | `bot journal` | — |
| **It makes or gets a picture, clip or file** | A dot while it generates | The tile inline with the AI label and provenance; Media tab; Make a Page | Storage bar and caps per bot; generators | The card when a cap is passed, a reference is private, or it is sent or published | Thumbnail at once, the file on a tap, in chunks; send a photo to the bot | `bot media …`, `bot page …` | Sent as a file after the card; the size limit of the channel applies |

Words go in `.ftl` files. Sheets close with X, status is a dot colour, and account or provider actions sit in Chat, not only the menu bar.

## 12. The first bot: Assistant

| Part | Value |
|---|---|
| **Kind, organization** | `personal`, the owner's default organization |
| **Soul** (phase 1) | A default `SOUL.md` the owner renames and restyles in the first chat: role "Personal assistant", voice "short and direct; says what it did and what waits for you", the owner's languages, a glyph avatar and a colour. No rules that code enforces |
| **Skills** (phase 1) | Built-in: `brief`, `triage`, `draft-reply`, `check-my-work`; `make-image` with media. The owner may add their own from `~/.claude/skills` by copy. From phase 3: the Organization library, Notion pages, skills the bot proposes |
| **Brain** | Chat turns: role `judge`. Routines: role `read`. `use = "delegation"`: whatever Settings > Delegation has on, in its order, endpoints included. No override. Antigravity serves only steps with no private connector until Google's terms are read (a filter, not a second pool) |
| **Tools** | `web` (search, fetch); `notion` (search, read; create and update ask); `gmail` (search, read, draft; send and label ask); `reminders` (add, list, done); `memory` (propose, search); `skills` (load, propose); `media` and `page` from phase 5. No shell, no browser |
| **Memory** | Phase 1: `USER.md` and `MEMORY.md`, capped, and the journal. Owner-stated facts apply with Undo; anything from mail or the web waits for a card. Phase 2: episodes. Phase 3: recall |
| **Media** (phase 5) | 5 GB, 30 days. Takes pictures and files the owner sends it. Generator: muse for images and speech; video asks. 20 images, 60 seconds of video and 10 minutes of speech a day. Briefs can become local pages |
| **Routines** | **Morning Brief**, weekdays 7:30: three fixed steps. (1) A web reader, no private tools, returns typed headlines. (2) A mail and Notion reader, no web, returns typed items: what needs an answer, what is due. (3) A composer with no tools writes the brief from the typed fields. **Inbox Triage**, every 2 hours from 8 to 18, skipped when `gmail.unread` is 0: returns a `triage.v1` list (thread, kind, proposed label, one-line reason) and at most 5 reply drafts. **Reminders**: a notice at the set time, no model |
| **Asks before sending** | Every `send` is a card in a conversation and a draft in a routine. A reply draft's recipient must be a sender of the thread it answers, checked by the gateway. Labels and archive need a card or a standing grant per label. Delete is always a card |
| **Outputs** | `brief`, `triage`, `draft`, `sent`, kept 30 days unless pinned |
| **Caps** | 12 runs a day, 60 chat turns a day, 15 minutes a run, 10% of the weekly window, 5 drafts per triage |
| **Channels** | Chat and phone. The brief lands in its conversation and as one Inbox digest item |
| **Grant** | 14 days, renewed from one card 2 days before it ends |
| **Shadow week** | Level `watch`: reads, briefs and drafts only |

Connector sign-in: Notion takes an integration token saved in the Vault. Gmail is decision 5.

## 13. Moving the dev bots onto the foundation

Later, with no change in what they do. In this order, each behind the existing replay sets:

1. **Definitions.** The Maintainer Pack becomes format 2 with `kind = "project"`. Recipes, gates and the three parts that never meet (writer, runner, publisher) stay as built.
2. **Brain.** The writer and the reviewer are picked by Delegation's picker. `WRITER_TOOL = "claude"` goes; a role and the Delegation pool replace it.
3. **Publishing becomes an action class.** The publisher is already a narrow tool process that holds the App key and runs no model. `PUBLISH_ACTIONS` become `send` actions of a `github` connector, checked by the same gateway code and written to the same action ledger (`publish_ledger.rs` is its first form).
4. **Work items stay project-only.** A personal bot has runs, conversations and outputs, and no work board.
5. **One Stop All, one digest, one cost view** for both kinds.

## 14. Phases

The Assistant gets its soul, its skills and core memory in phase 1. Episodes come in phase 2, recall in phase 3, media and pages in phase 5.

**Vault for bots (section 9)** lands in **phase 3**, with the broker: ownership, `secret-request`, the share card, use rules, Who Uses This, the masks, and the phone's list with Revoke. Its checks: a bot run cannot call `notchling secret` or any `vault.*` op; a bot with no rule for an entry cannot use it; a revoke stops the connector child; a planted value in a tool result is masked before the brain sees it; removing a bot removes its entries unless Keep; no test touches the Keychain. **Phase 6** adds the per-entry machine rule for cluster members and the delegation rule (the task, never the credential).

**Revision 5, by phase.**
- **Phase 0** probes, per brain: the signal that a prompt was accepted; the first model activity; the typed limit frame; what a lost session looks like. It also reads Notchling's continue-after-limit.
- **Phase 1**: replay from protocol state; events held until first activity; rebuild from the transcript and the config hash; holds and moves in the ledger; switch before the turn; a mid-turn limit stops the turn; the conversation lines and the way back; a move re-runs every check; the same-provider filter of decision 34; generated `CLAUDE.md` and `AGENTS.md`; no grants and triggers off at install; Pause per bot; the single memory write path with scrub, provenance, put-back, and the change log with Undo outside the bot home; skill approval bound to the card's hash. Checks: an accepted prompt is never sent twice, over a fake driver; an `unknown` state is not replayed; a refusal before activity shows nothing; a soul change rebuilds the session; a hold read after a restart still routes the next turn; a move that needs a wider grant is refused; a paused bot's active run stops and `bots.say` returns `bot_paused`; a fact deleted on disk comes back; the bot cannot write the change log.
- **Phase 2**: "Continue by itself"; dedupe per (bot, event key); catch-up of the newest fire only; one progress message per run; the ceiling and the floors for child and outside runs; `tool-free` and `read-only` modes with episodes and tidy-up on them; entry caps, end dates, the archive, the gauge. Checks: two triggers on one event start one run; a progress message is closed on every outcome; a tool call in `tool-free` stops the run.
- **Phase 3**: "owner turns only" on a Vault rule; no connector environment on disk; per-conversation notes.

| Phase | Ships (usable) | Checks |
|---|---|---|
| **0. Decide and probe** | A decision record "Bot foundation"; the goals' in-scope line; draft `agentconsole.v1` fields. Read the parts marked (not read). Recorded fixtures: each brain headless in a bot home with the gateway as its only MCP server, prompts off; its limit signal; SIGTERM and resume. Probes for revision 2: how each brain loads skills from a bot's own config folder; the size and time of a per-bot recall index on the embedding helper; the thumbnail helper; draft bridge fields for media in chunks; the pages store's shape | The maintainer approves the record. Fixtures saved. A probe shows a bot session sees none of the owner's `~/.claude`. A probe shows a skill loads in steps in each brain |
| **1. An assistant with a soul, skills and core memory, in Chat** | Format 2 and the personal scope; New Bot and the install card; **the soul** (`SOUL.md`, versions, Edit Soul, the soul card); **skills** (built-in and copied from the owner's, the index and loading in steps, hash pins); **core memory** (`USER.md`, `MEMORY.md`, staged, Undo); **the journal** and a run's steps; conversations (`bots.say`) in Chat and the CLI; the brain through Delegation's picker and ledger (default `use = "delegation"`, the optional override, the "Delegate to Notchling Agent" row in Settings > Delegation); the gateway with `web` only; caps, park, reconcile, Stop | E2E over fakes (`FakeSpawner`): a restart mid-turn ends `interrupted`; a limit parks with one notice and one resume; a changed `bot.toml` refuses to run; a run can write only `work/`; no test touches the real `~/.claude` or Keychain. A run cannot write its soul, a skill or its memory files. A changed skill file refuses to run. An edit of the owner's original skill does not reach the bot. A full skill enters the prompt only after it is loaded. A memory write over the cap fails. A fact from a web page waits for a card. A bot run and a delegated job on one account count against the same live-job cap. A bot never runs on a tool or account that Delegation has off. An override that names one is refused. With no account passing, the run parks with one notice |
| **2. Routines and the phone** | Schedule triggers for personal bots; a web-only Morning Brief; reminders; the digest item; additive phone fields (`Session.bot` with name, avatar and colour, Stop All); awake only inside scheduled windows; **episodes**; the check kit for briefs; memory and the journal on the phone | A brief runs daily for two weeks with no stuck run and no repeated notice. A stale routine is dropped. An episode is written once per ended conversation and keeps its run's marks. Forgetting a conversation removes its episode. Protocol fixtures for the new fields; an older phone sees the same list |
| **3. Connectors, read-only, and recall** | The broker with Vault references; Notion and Gmail reads; the taint rule; **recall** (the per-bot index on `notchling-embed`, keyword only without the model, marks that travel, auto-recall); Notion pages as skills; the Organization skill library; skills the bot proposes; triage that only proposes | A planted token appears in no model process environment, log or output. A tainted and private run cannot fetch an unlisted host. A memory write from tainted text waits for a card. A bot cannot use another bot's Vault entry. A recalled tainted episode taints the reading run. One bot's search never returns another bot's chunk. A forgotten entry is gone from the index. A tainted run cannot propose a skill. No test downloads the model |
| **4. Actions with approval** | Action classes; drafts; action cards that show the thing (a mail as a mail, triage as a table); scoped standing grants; the action ledger; shadow week; the different-model judge on routine drafts; a plan step before a send | A routine never sends. A replayed run never sends twice. A timed-out card leaves a draft. An agent cannot call `bots.action.decide`. Three denials pause the bot. The judge is never of the writer's model family, and never approves |
| **5. Media and pages** | The media store (blobs, rows, caps, retention, pins); the thumbnail helper; tiles in Chat and the Media tab; files the owner sends in; chunked fetch for the phone; generators (muse first) with generation caps; provenance and the AI label; local pages; sending media through a card | The same bytes are stored once. A file whose bytes are not its claimed type is refused. Over the cap the oldest unpinned item goes. An older phone sees the same conversation as text. A chunked fetch resumes and its hash matches. A generation past a cap raises a card. `ai_generated` cannot be cleared. A private picture goes to a generator only after a card. No blob path, name or byte is in a log |
| **6. Reach** | The channel adapter with one outside channel, with media; pin a bot to a cluster member of the same organization, and its outputs come home; the dev bots move onto the foundation (section 13); a publish connector for pages; replay cases per built-in skill (`notchling bot eval`) | A stranger's message to the channel bot starts nothing. Replay sets give the same verdicts before and after the move. No port is bound and no webhook exists. A member keeps no media after the ack. A publish with no card is refused |

Not in any phase: bot-to-bot chat, a marketplace, a shared browser, "who can ask" for other people, a dollar price on subscription runs.

## 15. Decisions for the maintainer

Decisions 9 to 24 are new in revision 2, 25 to 30 in revision 3 (Vault for bots), and 31 to 33 in revision 4 (the brain is the Delegation pool, which also replaced decision 4). Decisions 34 to 41 are new in revision 5, from the Orca and OpenMausBot code; decision 9's cap changed. Decision 42 came after the phase 0 probes; the maintainer decided it on 2026-12-09. **Decision 34 needs the maintainer.** ◆ marks a choice that is hard to change later (a file format, a wire field, a store layout): decide these with care. The rest are defaults that a setting can move.

| # | Decision | Recommended default |
|---|---|---|
| 1 | Put bots for every user in scope | Yes: one decision record, and one in-scope line in `docs/goals.md` (a protected change) |
| 2 | What a personal bot is in the store | A bot whose project is its own bot home with no repository, so instances, triggers, grants, runs, outputs and Stop work unchanged |
| 3 | Conversation shape | One resumed session per conversation, new after 24 hours idle or on New Chat; routines always start fresh |
| 4 ◆ | The bot's brain (replaces "which brains first", revision 4) | The Delegation pool: the same picker code as `notchling delegate --account auto`, the same ledger and caps. Default `use = "delegation"`. Which tools serve bots is then whatever Delegation has on; Antigravity serves only steps with no private connector until Google's terms are read |
| 5 | Gmail sign-in | A Gmail MCP server from Notchling's pinned list, signed in through its own flow with the owner's own Google OAuth client; its login is kept where only the broker child reads it. Not claude.ai connectors |
| 6 | Standing grant life | 14 days at most for anything that changes outside state, 90 days for read-only; never for delete or spend |
| 7 | First outside channel | Telegram, through its official bot API by long poll, owner only. Zalo only if its official API can be polled with no public webhook |
| 8 | Phone push | Still none. Bots wait, and report in the digest |
| 9 ◆ | The soul's format | `SOUL.md` replaces `card.md`: closed front matter (name, role, voice, tone, languages, avatar, colour), a body of at most 8,000 characters (revision 5: up from 4,000, since owner rules now live in it; never over 24,000 bytes, OMB's cap), the last 20 versions kept. The avatar lives with the soul, not in the media store |
| 10 | Who may allow a soul card | The Mac and the phone, since a soul grants nothing. Install and skill cards stay Mac only |
| 11 | "Answer shorter" said in a chat | A preference: it goes to `USER.md` with Undo. Name, role, voice, boundaries and avatar change only through Edit Soul and a card |
| 12 ◆ | Skill format and pin | Claude Code's `SKILL.md`, unchanged; Notchling's own fields stay in the store. Always copied and pinned by hash, never linked. An update is a card with the diff |
| 13 | Skill limits and proposals | 40 skills a bot; 20,000 characters a `SKILL.md`; text only, scripts dropped. A bot may propose a skill from a clean run; a tainted run may not |
| 14 | Notion pages as skills | Yes, by import through a card, never live, from phase 3 |
| 15 | Recall and the embedding model | Hybrid when the owner already turned semantic search on; keyword only otherwise. A bot never starts the model download |
| 16 ◆ | Marks travel through memory | Yes: a recalled tainted or private chunk marks the reading run. Auto-recall adds at most 3 clean hits |
| 17 | Episodes | On. One per ended conversation and routine run, by role `read`, 1,200 characters, kept 365 days |
| 18 ◆ | Media store layout and caps | Content-addressed blobs per bot, no sharing between bots. 5 GB a bot, 30 days unless pinned; 25 MB an image, 50 MB audio, 500 MB a video, 100 MB a file |
| 19 | The AI label | Always set by the gateway on generated media; nobody clears it. On a send: the metadata field and a caption line. C2PA later |
| 20 | Pictures to cloud generators | A line on the grant for pictures the owner chooses. A private or received item needs a card each time |
| 21 | Which generators, and pages | muse first. Codex and Antigravity image generation through `notchling delegate` next. Google Flow once its terms are read. Caps: 20 images, 60 seconds of video, 10 minutes of speech a day. Pages are local in the first release; publishing is a later connector and always a card |
| 22 | The different-model judge | On for routine drafts and bot-proposed skills. Advisory only. Skipped, and said so, when no other model family has room |
| 23 | A line that an assistant wrote it | Off for drafts the owner reads and sends. On for anything sent under a standing grant |
| 24 ◆ | Media on the phone | Additive `media` field and `media.thumb`, `media.get`, `media.list`; chunks of at most 256 KB with the hash. Thumbnails load by themselves; a full file on a tap; ask above 20 MB on mobile data |
| 25 ◆ | Who owns a Vault entry | The owner, one bot, or an Organization. A share is a use rule on the entry (a reference), never a copy of the value |
| 26 | How long a share lasts | 14 days for a connector that can change outside state, 90 days for a read-only one, renewed from one card. "Until revoked" only for a bot's own entries |
| 27 | A removed bot's entries | Removed with it. Keep moves them to the personal Vault with no bot allowed |
| 28 | Bot to bot | Never, not even a reference. Each bot needs its own rule from the owner. Delegation passes the task only |
| 29 | Secrets on cluster machines | The broker stays on the home Mac. A value travels only with the cluster's allow for that machine and that machine named on the entry's own rule; in memory only |
| 30 | Leak masks and the phone | Masks on for every value a run can reach; an entry under 8 characters cannot be shared; a hit masks, flags and offers Rotate, and does not revoke by itself. The phone gets a read-only list plus Revoke |
| 31 | Per-bot brain override | Optional and off by default. The same UI shape as Settings > Delegation on the bot's page. A subset only: a bot can never turn on what Delegation has off |
| 32 ◆ | Notchling Agent endpoints in Delegation | A fourth row, "Delegate to Notchling Agent", with an ordered, switchable endpoint list, for delegated work and for bots. Headroom is the endpoint's daily token budget |
| 33 | Shared headroom | Bot runs are rows in the delegation ledger and count in live jobs per account and per tool. A bot parks when no account passes; delegated work gets no priority over bots, and bots none over it |
| 34 ◆ | **May a bot's run move to another account of the same provider on a usage limit?** (a) Allow, as Delegation does (#301). (b) For bots, move only to another provider or to an API endpoint, never between subscription accounts of one provider. (c) Allow only between accounts the owner marked as separate seats they pay for | **(b).** A bot keeps one subscription account per provider (the first one on in the order) and, at a limit, moves to another provider or a pay-per-use endpoint, or waits. (c) can be added later as an explicit mark per account. Reasoning below the table |
| 35 | "Continue by itself" after a mid-turn limit | Off by default, per bot. One run at the reset, with Notchling's own line. Dropped when more than 24 hours overdue |
| 36 ◆ | Lost session and the config hash | Rebuild from Notchling's transcript within about half the context window, and say so. The hash covers the frame, the soul, the generated instruction files, the skill index, the model and the effort |
| 37 | Ceiling and floor | A child run never exceeds its parent. Event, webhook, terminal, remote and agent-started runs: reads and drafts only. Upkeep runs in `tool-free` or `read-only`, enforced in code |
| 38 | Pause per bot | Stops active runs, holds messages with one line, skips routines with no catch-up, returns `bot_paused`. Any agent may pause; resume is a request |
| 39 | New and imported bots | No grants, every trigger off. A template carries no grant, Vault rule, memory or enabled trigger |
| 40 | Memory rules from the code | 300 characters an entry; `until` dates; archive first; a gauge, amber at 80%; put-back of facts deleted on disk; the change log with Undo outside the bot home, 500 rows; per-conversation notes of 1,500 characters; tidy-up with no tools, at most 6 new facts a run |
| 41 | Triggers | Dedupe per (bot, event key). One inbound message, at most one run. One progress message per run, owned by the run. Catch-up of the newest missed fire only |
| 42 ◆ | How a Claude Code bot run signs in (decided by the maintainer on 2026-12-09, after phase 0) | **A clean bot lane.** One clean `CLAUDE_CONFIG_DIR` per Claude account for bots, built like today's lanes (`crates/engine/src/lanes/`, `VARIABLE = CLAUDE_CONFIG_DIR`, under `~/.claude-lanes/`). The user signs each account in there once from Accounts: its own login and refresh token, so it never signs out the owner's sessions, and none of the owner's skills, hooks or MCP servers. Every bot run also passes `--setting-sources user --strict-mcp-config`; the bot home is never inside a repository. **An account with no bot lane is not offered to bots.** Codex and Antigravity bots use their active login only |

**Decision 34, the reasoning.** OpenMausBot refuses this move in code: "Never the same engine, and never another sign-in to the same subscription engine: rotating accounts to get past a provider's usage limit breaks its terms and can get the accounts closed" (OMB `server/limit-failover.ts:13-28`; the brief cites OpenAI's terms on "rotating accounts to bypass limits"). **I have not read any provider's terms in this job**; that quote is one project's reading, and the maintainer should read the current terms of each provider before deciding.

- **The risk, plainly.** If a provider reads the terms that way, the cost is the owner's accounts being closed: the same accounts every session and every delegated job runs on. That cannot be undone by a setting.
- **Why a bot is the worse case.** A bot runs unattended, on a schedule, many times a day. Hopping from one subscription to the next of the same provider at the moment of a limit, with nobody watching, is the pattern the quoted text names. A person choosing an account for a job is further from it.
- **What (b) costs.** A wait until the reset, or a move to another provider or to an endpoint the owner pays per use. Section 1 already makes waiting safe: holds survive a restart, the conversation says so, and "Continue by itself" picks it up.
- **How it fits revision 4.** It is one more bot filter before the same Delegation pick, not a second picker: after the home account of a provider is held, a bot run's candidates drop that provider's other subscription accounts. Accounts of another Organization are already out.
- **(a)** is simplest and matches Delegation, but puts the unattended case on the same footing as the attended one. **(c)** is defensible for seats the owner pays for separately, but Notchling cannot check the claim, so it should come later and as an explicit mark.
- **An open question outside this design:** the same reading of the terms may bear on Delegation's own spread across accounts (#301). That is the maintainer's call and is not changed here.

## 16. What Orca and OpenMausBot taught us

Sources: `docs/local/2026-12-09-orca-source-notes.md` (paths under `oss-src/orca/`) and `docs/local/2026-12-09-OpenMausBot-source-notes.md` (paths under `oss-src/OpenMausBot/`). "Gap" means the project does not do it and we do.

| Lesson | Where it lands | Source |
|---|---|---|
| Replay from protocol state; an accepted prompt is never replayed | §1 Resume and replay | OMB `server/resume-recovery.ts:1-24, 37-42`; Orca `…/structured-agent-session-usage-limit-send.ts:107-111` |
| Hold back events until the first model activity | §1 Resume and replay | OMB `server/drivers/claude-auth-recovery.ts:55-60` |
| A lost session is rebuilt from our own transcript, within a byte budget, and the user is told | §1 Resume and replay; decision 36 | OMB `server/resume-recovery.ts:44-61`, `server/host/resume-check.ts:11-45`; Orca `…/claude-stream-json-exit-error.ts:14-29` |
| A soul or rules change is in a config hash and rebuilds the session | §1, §3 | OMB `server/host/resume-check.ts:48-66` |
| Switch before the turn on a known hold; a mid-turn limit stops the turn | §1 Usage limits | OMB `server/host/limit-takeover.ts:344-352`, `server/host/continue-after-limit.ts:1-9` |
| Holds and moves survive a restart; a line says what moved; back after the reset | §1 Usage limits | OMB `server/host/limit-takeover.ts:115-136`, `server/limit-failover.ts:45-53, 126-142` |
| No chosen backup: wait | §1 Usage limits | OMB `server/host/limit-takeover.ts:196-199` |
| A move re-runs every check and never widens (gap in Orca; spend cap not seen in OMB) | §1 Usage limits | OMB `server/host/limit-takeover.ts:174-193`; Orca `src/main/providers/accounts/automatic-account-switch.ts:115-140, 240-283` |
| Never a host-global account switch (Orca's hazard) | §1 Usage limits, Brain pool | Orca `…/automatic-switch-host-adapters.ts:151` |
| No rotation between sign-ins of one subscription provider | Decision 34 ◆ | OMB `server/limit-failover.ts:13-28` |
| A child's grant is capped by its parent; outside triggers get a floor (gap in Orca) | §1 Approvals; decision 37 | Orca `…/worker-chat-permission.ts:17-45`, `…/worker-start-method.ts:79-81`, `src/main/automations/bot-automation-launch.ts:296-318`; OMB `server/host/spawn-level.ts:36-51` |
| Read-only and tool-free modes enforced in code for upkeep | §1 Approvals; §5 | Orca `src/main/bots/bot-look-around-policy.ts:26-160` |
| Owner rules in the soul, not in memory "notes" (Orca's rule drift) | §3, §5 | Orca `src/main/bots/bot-preamble.ts:72, 161-168` |
| Put-back of facts deleted on disk; provenance added by code | §5 | Orca `src/main/bots/bot-memory-record.ts:229-267`, `src/shared/bot-memory-lines.ts:98-131` |
| The change log and Undo stay outside the bot's folder | §5 | OMB `server/memory-journal.ts:1-56`; Orca `src/main/bots/bot-memory-history.ts:1-2, 26, 68-90` |
| Scrub credentials at the one memory write path (gap in Orca) | §5 | OMB `server/workspace.ts:207-213`; Orca `src/main/bots/bot-memory-record.ts:233-267` |
| Entry caps, end dates, archive, a gauge, per-conversation notes | §5; decision 40 | OMB `server/workspace.ts:28-32, 169-192, 274-301`; notes per conversation only in OMB's docs |
| The soul has a cap; Notchling generates `CLAUDE.md` and `AGENTS.md` | §2, §3; decision 9 | OMB `server/bot-profile.ts:23-27, 60-65`; Orca `src/main/bots/bot-home.ts:156-198` |
| Skill approval bound to a sha256 of the bytes shown (confirms decision 12) | §4 | OMB `packages/phone-protocol/src/skill-request.ts:50-58`; Orca `src/main/bots/bot-own-skills.ts:81-96` |
| No command-MCP environment in a plain file; secrets zeroed on turns the owner did not start (confirms the broker) | §9 | Orca `src/main/bots/bot-tools-file.ts:79-81, 152-158`, `src/shared/bots/bot-project-context.ts:26-27, 65-72` |
| Dedupe per (bot, event key); one message, one run; one progress message per run | §1 Triggers; decision 41 | Orca `src/main/automations/automation-trigger-runs.ts:173, 191` |
| Pause per bot also stops active runs (gap in Orca) | §1 Stop; decision 38 | Orca `src/main/bots/bot-paused-mail.ts:16-48`; OMB `server/host/bot-holds.ts:1-4, 74-88` |
| New and imported bots start with no grants and triggers off | §2; decision 39 | Orca `src/shared/bots/bot-import-cards.ts:115`; OMB's docs only |

Both projects default a bot to Full access (Orca `src/shared/settings/default-global-settings.ts:176, 282`; OMB `packages/phone-protocol/src/approval-mode.ts:72-76`). Notchling has no such mode for a bot: the grant, the gateway classes and drafts-first stay as designed.

## Agent path

Section 10 has the full table, with the ops each phase adds. What an agent has today, each with `--json`:

- Read: `notchling bot list`, `show`, `runs`, `triggers`, `templates`, `reviews`, `verdicts`, `publishes`, `checks`, `marks`, `where`, `replays` and `notchling bot cost`, over `bots.list`, `bots.get`, `bots.runs`, `bots.triggers`, `bots.templates`, `bots.reviews`, `bots.verdicts`, `bots.publishes`, `bots.checks`, `bots.marks`, `bots.placement`, `bots.replays` and `bots.cost` (agent tier, no consent).
- Ask: `notchling bot propose` (`bots.propose`, then the app applies `bots.install`), `notchling bot grant` (`bots.grant.request`), `notchling bot mark` (`bots.mark.set`), `notchling bot replay` (`bots.replay`), `notchling bot shortcut` (`projects.set`, to let small plans of the maintainer's own issues skip the plan card); the user says yes on an Inbox card.
- Act with no card of their own (a stop only narrows, an issue follows the project's issue policy): `notchling bot stop` (`bots.stop`), `notchling bot pr ready` (`bots.pr.ready`, which opens a card and merges nothing), `notchling bot verify` (`bots.verify`), `notchling bot issue open` (`bots.issue.open`).
- The user's alone: `bots.feedback` (rating a review), listed as user only in `agent-paths.json`.

Every op added by a later phase gets its row in `crates/notchlingd/src/commands_bots.rs` and its entry in `agent-paths.json` in the same change.
