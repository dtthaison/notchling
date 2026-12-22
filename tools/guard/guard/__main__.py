from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import List, Optional

ZONES = Path("tools/guard/zones.json")
CODEOWNERS = Path(".github/CODEOWNERS")


def cmd_codeowners(args: argparse.Namespace) -> int:
    from guard.codeowners import render
    from guard.zones import load

    text = render(load(ZONES))
    if args.write:
        CODEOWNERS.parent.mkdir(parents=True, exist_ok=True)
        CODEOWNERS.write_text(text)
        print(f"wrote {CODEOWNERS}")
        return 0
    current = CODEOWNERS.read_text() if CODEOWNERS.exists() else ""
    if current != text:
        print(f"GUARD-CODEOWNERS: {CODEOWNERS} is out of date; run python3 -m guard codeowners --write")
        return 1
    print("CODEOWNERS up to date")
    return 0


def cmd_lint(args: argparse.Namespace) -> int:
    from guard import lint

    return lint.main(Path("."), write_new=args.write_baseline, update=args.update_baseline,
                     show_warnings=args.warnings, add_rule=args.add_rule)


def cmd_gate(args: argparse.Namespace) -> int:
    from guard import gate

    return gate.main(Path(args.repo), args.base, args.head, Path(args.reviews) if args.reviews else None,
                     args.post, args.target_url, args.rules_ref, args.default_ref)


def cmd_tier(args: argparse.Namespace) -> int:
    from guard import tier

    repo = Path(args.repo)
    verdict = tier.assess(repo, args.base, args.head, tier.load_rules(repo, args.rules_ref))
    if args.json:
        print(json.dumps(tier.to_json(verdict)))
        return 0
    print(verdict.tier)
    for reason in verdict.reasons:
        print(f"  {reason}")
    print(f"lines {verdict.lines}, files {verdict.files}, commits {verdict.commits}")
    return 0


def cmd_tier_replay(args: argparse.Namespace) -> int:
    from guard import tierreplay

    return tierreplay.main(Path(args.repo), args.ref, args.count, args.since, args.rules_ref,
                           args.json, args.list)


def cmd_pins(args: argparse.Namespace) -> int:
    from guard import pins

    workflows = Path(".github/workflows")
    if args.fix:
        for line in pins.pin(workflows):
            print(line)
    problems = pins.check(workflows, pins.load_allowlist(pins.ALLOWLIST))
    for p in problems:
        print(p)
    if not problems:
        print("actions pinned and allowlisted")
    return 1 if problems else 0


def cmd_rulesets(args: argparse.Namespace) -> int:
    from guard import rulesets

    return rulesets.main()


def cmd_rules(args: argparse.Namespace) -> int:
    from guard import rules

    return rules.main(Path(args.docs))


def cmd_claudemd(args: argparse.Namespace) -> int:
    from guard import claudemd

    return claudemd.main(Path(args.repo))


def cmd_featuremap(args: argparse.Namespace) -> int:
    from guard import featuremap

    return featuremap.main(Path(args.repo))


def cmd_perf(args: argparse.Namespace) -> int:
    from guard import perf

    return perf.main(Path(args.repo), Path(args.results) if args.results else None)


def cmd_protocol(args: argparse.Namespace) -> int:
    from guard import protocol_additive

    return protocol_additive.main(Path(args.repo), args.update)


def cmd_agentpaths(args: argparse.Namespace) -> int:
    from guard import agentpaths

    return agentpaths.main(Path(args.repo))


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(prog="guard")
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("rulesets", help="the rulesets require checks the workflows provide")
    p.set_defaults(func=cmd_rulesets)
    p = sub.add_parser("pins", help="every workflow action pinned to a SHA and allowlisted")
    p.add_argument("--fix", action="store_true", help="pin tag references to their SHA (uses git ls-remote)")
    p.set_defaults(func=cmd_pins)
    p = sub.add_parser("gate", help="does this change need the maintainer, and is it approved")
    p.add_argument("--repo", default=".")
    p.add_argument("--base", required=True)
    p.add_argument("--head", required=True)
    p.add_argument("--reviews", help="the PR's reviews as GitHub's list-reviews JSON")
    p.add_argument("--post", action="store_true", help="post the maintainer-gate commit status (workflow only)")
    p.add_argument("--target-url")
    p.add_argument("--rules-ref", default=None, help="read .notchling/delivery.json from this ref for the shadow tier")
    p.add_argument("--default-ref", default=None, help="the default branch's tip; an approval carries over a merge of it only when this is given")
    p.set_defaults(func=cmd_gate)
    p = sub.add_parser("tier", help="the shadow delivery tier of a change; reports only, never gates")
    p.add_argument("--repo", default=".")
    p.add_argument("--base", required=True)
    p.add_argument("--head", required=True)
    p.add_argument("--rules-ref", default=None)
    p.add_argument("--json", action="store_true")
    p.set_defaults(func=cmd_tier)
    p = sub.add_parser("tier-replay", help="the shadow tier of each first-parent commit of a branch")
    p.add_argument("--repo", default=".")
    p.add_argument("--ref", default="origin/main")
    window = p.add_mutually_exclusive_group()
    window.add_argument("--count", type=int, help="the newest N commits (default 100)")
    window.add_argument("--since", help="commits since this date, YYYY-MM-DD")
    p.add_argument("--rules-ref", default=None)
    p.add_argument("--json", action="store_true")
    p.add_argument("--list", action="store_true", help="one line per commit")
    p.set_defaults(func=cmd_tier_replay)
    p = sub.add_parser("lint", help="the architecture lint against its baseline")
    mode = p.add_mutually_exclusive_group()
    mode.add_argument("--write-baseline", action="store_true", help="first run only: record what exists")
    mode.add_argument("--update-baseline", action="store_true", help="shrink the baseline to what's left")
    mode.add_argument("--add-rule", metavar="ID", help="record a new rule's violations; refused once it has entries or is on origin/main")
    p.add_argument("--warnings", action="store_true")
    p.set_defaults(func=cmd_lint)
    p = sub.add_parser("codeowners", help="render or check .github/CODEOWNERS")
    mode = p.add_mutually_exclusive_group()
    mode.add_argument("--write", action="store_true")
    mode.add_argument("--check", action="store_true")
    p.set_defaults(func=cmd_codeowners)
    p = sub.add_parser("rules", help="every rule in docs/rules.md has a check that fires on its bad example")
    p.add_argument("--docs", default="docs/rules.md")
    p.set_defaults(func=cmd_rules)
    p = sub.add_parser("claudemd", help="CLAUDE.md is exactly @AGENTS.md and no other CLAUDE*.md is tracked")
    p.add_argument("--repo", default=".")
    p.set_defaults(func=cmd_claudemd)
    p = sub.add_parser("featuremap", help="every crates/*/src/ folder is named in docs/feature-map.md")
    p.add_argument("--repo", default=".")
    p.set_defaults(func=cmd_featuremap)
    p = sub.add_parser("perf", help="perf-budgets.toml is well formed, and a results file is within its budgets")
    p.add_argument("--repo", default=".")
    p.add_argument("--results", help="a JSON object of budget name to measured value; exits 1 over a budget")
    p.set_defaults(func=cmd_perf)
    p = sub.add_parser("agentpaths", help="every op has an agent path or a reason, and every new design an Agent path")
    p.add_argument("--repo", default=".")
    p.set_defaults(func=cmd_agentpaths)
    p = sub.add_parser("protocol", help="protocol/agentconsole.v1 only grows: nothing removed, renamed or retyped")
    p.add_argument("--repo", default=".")
    p.add_argument("--update", action="store_true", help="refresh the committed contract snapshot (additive changes only)")
    p.set_defaults(func=cmd_protocol)
    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
