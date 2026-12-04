# 0026: Notchling has its own agent over endpoints you add

## Context

Issue #129. Notchling drives three tools today: Claude Code, Codex and Antigravity CLI. None of them reaches an OpenAI-compatible endpoint you run or rent (a local vLLM or llama.cpp server, OpenRouter, a company gateway): each is tied to its vendor's models and login. People who run models of their own cannot use Chat, the Inbox, Ask or the phone for them. The research is in `docs/local/agent-cli-research.md` and the design in `docs/local/agent-cli-design.md`.

## Decision

- Notchling gets a fourth agent, `notchling agent`, a subcommand of the `notchling` binary with its own library crate, `crates/agent`. It is one process with no async runtime, and it calls the model API directly over the engine's own rustls client.
- An endpoint is a Secret Vault entry (kind token, URL = the base `/v1` URL). The key reaches the agent only through the environment, as `notchling secret <entry> -- cmd` sets it; the agent removes it at start, never passes it on, masks it in output and sends it only to the entry's host. `--base-url` serves a keyless local server.
- The agent never answers for you. Where a person must agree it asks on an Inbox or Ask card (part B).
- It writes its own transcript, `notchling-agent.v1` (`protocol/notchling-agent.v1.schema.json`, `docs/agent-transcript.md`), instead of Claude Code's or Codex's format: Notchling writes and reads it, so it never drifts under a tool update. Its envelope is small; inside it the content blocks are Anthropic's, which every API maps to.
- Notchling will show it as a provider like the others (part C of the plan), reading that transcript.

## Consequences

- Goals gain one In-scope line, and the privacy policy a section: prompts and code go only to the endpoints you add, and nothing is sent by default.
- The transcript schema is a new stable contract, changed only by adding.
- The engine gains a streaming HTTP client and an SSE reader; no new crate was needed for Phase 1, part A.
- Later parts add tools, permissions, a terminal session, resume, instructions and text tool-call repair, and a fourth `Tool` value across the app.

## Status

Proposed. Part A of Phase 1 (the crate, the Chat Completions provider, the transcript and `-p`) is in `agent/129-notchling-agent-cli`; the maintainer settles the record by merging it.

## Date

2026-12-04
