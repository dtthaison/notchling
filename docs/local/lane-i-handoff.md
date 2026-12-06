# Lane I handoff (agent options)

Done: agent.set_option op (app tier), session.tune routing for notchling: ids (Full refused before a card), notchling session options --model --mode --effort, model checked against the endpoint list, no-host option saved as a transcript Config line (lease lock only, no recency), turn.options flipped to native with a conformance check, docs, golden, provider matrix, changes fragment.

Checks passed: engine contract tests 103; notchlingd lib subset (agent_options, session_asks, commands, notchling_options) 106 + 10 after moving the test mod; fmt ok; strip_comments no new; featuremap ok.

Left: full `cargo test -p notchling-notchlingd -p notchling-engine -p notchling-local-api -p notchling-agent` did not finish (machine loaded, killed); clippy --workspace not run; guard lint had 1 new (LINT-FILE-SIZE session_asks_tests.rs at 1003 lines), fixed by moving the mod declaration into session_notchling_tests.rs (rerun guard lint to confirm 0 new).

Decisions: no-host save checks only the lease lock (lease::held with wrote_ms 0) so --model --mode --effort in a row are not refused by the 2-minute recency rule; Full never settable over ACP.

Next: run clippy and the full tests on m1 or an unloaded machine, then guard lint.

## Review fixes (WIP, unverified)
Failing-first recorded on old code: engine set_option-while-loading; notchlingd lease-no-holder, unlisted-models (empty list, no data), tune bogus values and empty list.
Implemented, NOT yet compiled or run: Runner::settled wait, AgentHosts gate (order: gate then lease flock), Lease::acquire in save_option, model_listed fail-closed, tune validation + Directory::session_endpoint, gate test.
Next: wait for /tmp/nl-I-t4.log (lib tests notchlingd+engine), fix compile errors, full 4-crate cargo test, clippy workspace, fmt, strip_comments, guard lint + featuremap, delete /tmp/nl-target-I.
