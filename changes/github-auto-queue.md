---
kind: feature
---
The Verifier can queue issues for the Builder by itself: with Auto-queue on for a project, a collaborator's small issue that a test reproduced gets the `notchling:queued` label, at most 3 a day; the 4th waits with a notice. Small means a body of at most 4,000 characters that names at most 5 file paths and no protected one (`AGENTS.md`, `CLAUDE.md`, `.claude/`, `docs/notes/`, account or settings paths); an issue edited after its verdict gets no label, and the Builder only takes a label the project's own App added. It is off by default and turning it on needs your yes on a card. The phone shows the Verifier's cards with the verdict, and you can Send, Skip or edit the text there.
