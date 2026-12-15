## `git_ops.rs`

What Chat's Details Panel, Changes panel and Branches panel show of a session's repository: `git.status`, `git.diff`, the three branch ops and `git.worktrees` and `git.branch_list`, over
`notchling_engine::git` and the engine's `control::Launcher`. App tier, read only, no switch:
the app never runs a process, so the daemon runs `git` for it (decision 0004). Every call is
refused (`forbidden`) unless `cwd` is absolute, has no `..`, and (after symlinks) is a known
session's folder or below one; the known folders are the session list's `cwd`s and `worktreePath`s, Antigravity's
rows and the last 14 days' (30 newest) Codex rollouts, read again only once the last read is 5 s
old (a refused `cwd` does not read them again). `git` runs in the canonical path that was
checked. A `path` is refused if it is empty, absolute, has a `..` or a NUL, goes through a link
that leaves the repository, or is not exactly one of the current changed files (no `.`, no
directory, not a file that is clean).

All seven ops are `OpSpec::APP_QUIET` (and `Home::Quiet`): a success is not recorded (the app asks every
5 s or 15 s, which would fill the log); a refusal or failure still is.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `git.status` | app | `{cwd}` | `{repo: false}` when `cwd` is in no repository; else `{repo: true, branch, head, detached, initial, upstream, ahead, behind, changes: [{path, status, from, added, removed}], changed_at?, truncated}` |
| `git.diff` | app | `{cwd, path}` | `{path, text, truncated, untracked}` |
| `git.branch_diff_stat` | app | `{cwd, base?, worktree?, ref?, pick?}` | `{repo: false}` when `cwd` is in no repository; else `{repo: true, includes_uncommitted: true, branch, head, detached, base, merge_base, files: [{path, status, from, added, removed, uncommitted}], added, removed, file_count, uncommitted_files, changed_at?, truncated}` |
| `git.branch_diff_file` | app | `{cwd, base, path, from?, worktree?, ref?}` | `{path, text, truncated, untracked}` |
| `git.branches` | app | `{cwd, worktree?}` | `{repo: false}`, or `{repo: true, current, default, remote_default, local: [name], truncated}` |
| `git.worktrees` | app | `{cwd, fresh?: [path]}` | `{repo: false}`, or `{repo: true, name, default, integration, fetched_at, no_worktree, truncated, worktrees: [{path, real, main, current, branch, head, detached, locked, missing, upstream, upstream_ahead, upstream_behind, upstream_gone, base, ahead, behind, unrelated, committed_at, work}]}` |
| `git.branch_list` | app | `{cwd}` | `{repo: false}`, or `{repo: true, name, default, integration, fetched_at, truncated, pending, branches: [{name, ref, local, remote, remote_only, on_github, is_base, worktree, head, detached, committed_at, subject, upstream, upstream_ahead, upstream_behind, upstream_gone, base, ahead, behind, unrelated, merged_into, lines, pending}]}` |

- `status` is one of `M`, `A`, `D`, `R`, `U` (unmerged) or `?` (untracked). `path` is relative to the
  repository's root, as `git` prints it, not to `cwd`; `from` is a rename's old path. `added` and
  `removed` are `null` for an untracked or binary file. `branch` is `null` while `detached`
  (then `head` is the short commit); `upstream`, `ahead` and `behind` are only set with an upstream.
  `initial` is a repository with no commit yet.
- `git.branch_diff_stat` compares the working tree with the merge base of `base` and `HEAD`, so it
  covers the branch's commits (`merge-base..HEAD`) plus uncommitted work: staged and unstaged
  changes to tracked files and untracked files (`includes_uncommitted` is always `true`; each file's
  `uncommitted` says whether it differs from `HEAD` or is untracked, and `uncommitted_files` counts
  them). `base` is optional: without it the base is `origin/HEAD`'s target, else `main`, else
  `master`, the first that shares history with `HEAD`; `base` and `merge_base` (7 characters) are
  `null`, with no files, for a repository with no commit or none of those. A given `base` must be a
  plain branch name (letters, digits and `._/+@-`, no leading `-`, no `..`, at most 200 characters)
  or the call is `forbidden`; one that is not a branch or has no common history is `failed` (`no
  such branch`, `no common history with that branch`). `status` is `M`, `A`, `D`, `R`, `U` or `?`
  (untracked); `from` is a rename's old path; `added` and `removed` are `null` for a binary file or
  an untracked one over 2 MB (untracked files are counted by reading them, at most 8 MB in all).
  Files are sorted by path, cut at 2,000 (`truncated`); `added`, `removed`, `file_count` and
  `uncommitted_files` count every file, cut or not. Renames are found (`-M`), so a renamed file is
  one `R` row.
- `git.branch_diff_file` is that file's patch against the merge base, with the `git.diff` limits
  (400 lines or 128 KB, `truncated`; an untracked file's patch is the whole file as added lines). A
  rename needs `from` (the row's old path) to show as a rename; without it the file shows as new.
  `base` is required and checked as above; `path` and `from` follow `git.diff`'s rules, and a
  `path` with no change against the base (and not untracked) is `forbidden` (`not a changed
  file`).
- `git.branches` lists the local branches (newest commit first, at most 200, `truncated`), the one
  checked out (`current`), `remote_default` (`origin/HEAD`'s target, only if it resolves) and
  `default`, the base the stat uses without a `base` (`remote_default`, else `main`, else
  `master`, only among the local branches).
- `status.changed_at` (ms, left out when nothing changed) is the newest modification time of the changed files that exist (one `symlink_metadata` each under the repository root, at most the 500 listed; the root is one `rev-parse --show-toplevel`, run only when there are changes). `git.branch_diff_stat` fills the same field.
- `git.branch_diff_stat` takes three more optional arguments, and without them nothing changes. `worktree` reads that worktree instead of `cwd`'s. `ref` reads one branch's committed work only: no `status`, no untracked file, `diff --name-status|--numstat -z -M <merge base> <ref> --`; the reply has `includes_uncommitted: false`, `branch` is the ref's name without `refs/heads/` or `refs/remotes/`, `detached` is `false`, `head` is its 7-character commit, and a `ref` with no base picked has no base and no files. `pick: "nearest"` (any other value is `bad_request`) uses the nearest base when no `base` is given, and the reply's `base` names it. `worktree` and `ref` together are `bad_request`. A stat with `pick: "nearest"` that used a nearest base (for `cwd`'s worktree or for `worktree`) stores its result as that worktree's `work`, so while the app asks every 5 s the session's own worktree is not read a second time by `git.worktrees` or `git.branch_list`. When `pick: "nearest"` finds no base, a branch with no candidate at all (it is the default or the integration branch) and one whose pick is still pending keep today's rule (`origin/HEAD`'s target, else `main`, else `master`), but a branch whose candidates are all unrelated has `base: null` and no files.
- `git.branch_diff_file` takes `worktree` or `ref` as `git.branch_diff_stat` does. With `ref`, `path` must be one of the files the stat lists for that ref and base (`not a changed file` otherwise), the patch is `diff <merge base> <ref> -- :(literal)<path>` and no untracked-file path exists. `git.branches` with `worktree` lists that worktree's branches.
- `git.worktrees` is for the Details Panel. `name` is the main checkout's folder name (the repository's folder for a bare one), `default` and `integration` are revs (`origin/main`, `agent-run-oss`; `null` when none), `fetched_at` is the modification time (ms) of `<common dir>/FETCH_HEAD`, `null` when there is none, and `no_worktree` is the count the "›" row shows: local branches and remote-tracking refs (a remote ref whose name, less its remote, is a local branch is dropped; `origin/HEAD` is skipped) that no worktree has checked out, without the default's own row. Each worktree is a non-bare entry of `git worktree list`, at most 50 (`truncated` also says refs were cut at 300): `path` as git lists it, `real` canonical, `main` the first entry, `current` the worktree that contains `cwd` (the longest path wins), `missing` that git calls it prunable (then no numbers), `head` 7 characters, `committed_at` the head commit's time (ms). `base`, `ahead` and `behind` are against the nearest base (a rev); `unrelated: true` with `base: null` is a branch that shares no history with any candidate. `work` is `{added, removed, files, uncommitted_files, changed_at, read_at}` as the stat counts the worktree (uncommitted included) from the daemon's cache, `null` until it was read; the current worktree's is always `null` (the app has it from `git.status` and the stat). A call reads working trees by this rule: worktrees with no `work` yet first (up to 4), else the stalest one older than 15 s, plus up to 2 of the `fresh` paths (an unknown path is ignored, not refused); no read starts more than 1.5 s after the call began, and the call waits for its reads at most that long, so a read that is still running finishes into the cache and the next call returns it.
- `git.branch_list` is for the Branches panel. One row per local branch, per remote-tracking ref that is no local branch's name, and per detached worktree (`name` `null`, `detached`, `head`). `name` has no remote (`agent/ask`), `remote` is the remote's name or `null`, `ref` is the full ref, `on_github` says the remote's host is `github.com`. `worktree` is `{path, real, main, current, missing, work}` or `null`, and the branch's missing `work` is read within the call's budget. `is_base` marks the default and the integration branch (the branch the main checkout is on, when it is not the default's short name); a base has no `base`, `merged_into` or `lines`. `merged_into` is the first of the integration branch and the default (as revs) that the branch is 0 ahead of, so a branch is never merged into itself; `lines` is `{added, removed, files}` of its committed work against `base`, `null` for a merged branch. A row with no candidate base (it carries the default's or the integration branch's own name) has `base: null` and neither `pending` nor `unrelated`; a row whose candidates all share no history with it has `base: null` and `unrelated: true`. `pending` on a row says its numbers are not computed yet; the reply's `pending` counts such rows. Line counts are computed for 1 s per call at most (the rest come back pending and the app asks again after 2 s), and counts that no snapshot fill covers (a branch whose upstream is another candidate, a prunable detached head) are counted within the same budget.
- The nearest base is one of the default, the integration branch and the branch's own upstream (when it has another name than the branch), never a rev with the branch's own short name; the one with the fewest commits ahead wins, then the fewest behind, then that order. `%(ahead-behind:<base commit>)` (one `for-each-ref` per base for every ref at once; `rev-list --left-right --count <base>...<head>` per branch when git is older than 2.41 and refuses the atom) prints counts even for histories with no common ancestor, so a pick that is not 0 ahead is confirmed before it is used: `diff --shortstat` exits 128 for no merge base in `git.branch_list`, and `merge-base <base> <head>` exits 1 before a worktree's work is read or a `pick: "nearest"` stat. An unrelated pair is remembered for good and the row is picked again without that candidate.
- Merged is read from the counts: a branch is merged into a base exactly when it is 0 ahead of it. The daemon runs neither `for-each-ref --merged` nor `merge-base --is-ancestor`.
- The daemon keeps in memory, per repository (keyed by its canonical common dir, dropped when not asked for 10 minutes): the worktree list with the remotes, the default and `fetched_at` (5 s), the numbers between two commits (`ahead`, `behind`, `lines`, keyed by the base's and the head's commit, so an entry is right forever; 2,000 entries, least recently used), each worktree's `work` with when it was read, and a detached head's commit facts. A second `git.branch_list` with unchanged heads runs no `diff` and no `rev-list`; a second `git.worktrees` inside 15 s runs no `status`. The lock covers the maps only, never a `git` run, and a read in flight is marked, so Details and Branches asking together do not read the same worktree twice.
- New arguments are checked against what `git` itself lists for `cwd`'s repository. `worktree` must be absolute, with no `..` or NUL, and canonicalize to exactly one of the non-bare, non-prunable paths of `git worktree list` (`forbidden`, `not a worktree of this repository`); `git` then runs in that canonical path. `ref` must pass `clean_ref`, start with `refs/heads/` or `refs/remotes/`, and be one of the refs `for-each-ref` lists (`forbidden`, `not a branch of this repository`); it is only ever passed as a revision before `--`, to `merge-base`, `rev-parse` and `diff`. A `base` and every rev handed to `git` is a 40-character commit from git's own output or a name that passed `clean_ref`.
- A remote's URL is parsed for its host (`github.com` or not) inside the engine's `Reader::remotes` and dropped there: it is in no reply, error, event or Audit line.
- `changes` is cut at 500 files and `truncated` says so. `diff.text` is cut at 400 lines or
  128 KB (a single line is cut on a character boundary), and an untracked file over 2 MB gives
  an empty `text` with `truncated: true`. An untracked file's diff is the whole file as added
  lines (`git diff --no-index /dev/null <path>`).
- Every read runs under `/usr/bin/sandbox-exec` with a profile that allows all but `process-exec*`
  and then allows exec of git's own binaries (the `xcrun --find git` target and the Command Line
  Tools' git, with their `libexec/git-core`, each only if it and every parent folder is owned by
  root and not writable by group or others). A filter, hook, fsmonitor or
  textconv program therefore cannot start whatever the repository's config says. Without
  `sandbox-exec`, without such a git, while the first resolution is still running (after 1 s), or if
  `sandbox-exec` refuses the profile, a call fails with `can't read this repo safely`
  and never runs unsandboxed; off macOS both ops answer `unimplemented`. An LFS file whose
  filter can't start may show as modified with a binary diff.
- Reads run no program of the repository: every command is `git --no-optional-locks -c
  core.fsmonitor=false -c core.hooksPath=/dev/null -c diff.external=` plus, for each filter
  driver `git config -z --get-regexp '^filter\.'` names (a read that runs nothing), `-c
  filter.<name>.clean=`, `smudge=`, `process=` and `required=false`. Then `status
  --porcelain=v2 --branch -z --untracked-files=all --ignore-submodules=all`, then `diff
  --numstat -z HEAD` (or `--cached` with no commit); the branch ops add `merge-base`, `symbolic-ref
  --quiet --short refs/remotes/origin/HEAD`, `for-each-ref`, `rev-parse --verify` and `diff
  --name-status|--numstat -z -M <merge base> --`, all of them reads; a diff is `diff --no-color --no-ext-diff
  --no-textconv --ignore-submodules=all HEAD -- :(literal)<path>`. Each command has a 3 s
  timeout, `LC_ALL=C`, `GIT_TERMINAL_PROMPT=0`, `GIT_PAGER=cat`, and every other `GIT_*`
  variable of the daemon's environment is cleared. The launcher stops a command that writes
  more than 4 MB (a list) or 128 KB + 1 (a diff). Not a repository is told by `rev-parse
  --is-inside-work-tree` after a 128, never by the message. A timeout or any other failure
  answers `failed`.
- The `git` subcommands the seven ops may run are a fixed list: `config` (only `-z --get-regexp`), `status`, `diff`, `rev-parse`, `merge-base`, `symbolic-ref`, `for-each-ref`, `worktree` (only `list --porcelain -z`), `rev-list` and `log` (`-1`, for a detached head). `fetch`, `pull`, `push`, `remote`, `ls-remote`, `gc` and `worktree add|remove|prune|repair` never run: the view is as fresh as the last fetch you or an agent ran, and `fetched_at` says when that was. `git_ops_allowlist_tests.rs` runs every form of every op and fails on any other subcommand. Every diff carries `--no-color --no-ext-diff --no-textconv --ignore-submodules=all -M` and a trailing `--`.
