# Git workflow

This page covers the commands that keep branches, commits and checkouts safe: `forge branch-policy` (branch names, claim bindings, exposure), `forge checkout-sync` (fast-forward a dirty checkout), `forge candidate commit` (commit with a recovery snapshot), `forge workspace-hygiene` (full read-only report), `forge land` (land a branch from a persistent clone) and `forge sweep` (scheduled checks). None needs a CI service. `branch-policy`, `checkout-sync` and `workspace-hygiene` are built only on Linux, and `land` and `sweep` run their steps only on Linux. Pre-PR checks are in [local-checks.md](local-checks.md); review gates are in [review.md](review.md).

## Branch names and claim bindings

```sh
forge branch-policy --repo /path/to/repo check-branch agent/topic-20261102
forge branch-policy --repo /path/to/repo bind --branch agent/topic-20261102 --claim gr-example
forge branch-policy --repo /path/to/repo unbind --branch agent/topic-20261102
forge branch-policy --repo /path/to/repo --json status
forge branch-policy --repo /path/to/repo audit
forge branch-policy --repo /path/to/repo --json exposed
```

None of these creates, switches, deletes or pushes a branch or touches a worktree; `bind` and `unbind` change binding metadata only.

**Names** are `<agent>/<topic>-<yyyymmdd>`: lowercase letters, digits and hyphens, the agent starting with a letter, the topic with a letter or digit, and a real calendar date. A refusal suggests a spelling; nothing is renamed.

**Bindings.** `bind` records a branch-to-claim mapping. `--owner` defaults to the branch's agent segment and must equal it. It does not create a claim or the branch. A second live local branch for the same claim is refused; rebinding a branch replaces its row. The store is `<common git dir>/governance/branch-bindings.json`, shared by all worktrees; a missing one reads as empty.

Exit 1 means: `check-branch` a naming refusal, `bind` a binding conflict, `unbind` no such mapping, `audit` findings. `status` and `exposed` exit 0 when a report is produced. An exposure report can mark observations unavailable, so read its fields as well as the exit status.

- **`status`** lists bindings with push time, PR number and age (over six hours is stale). It does not fetch.
- **`audit`** checks local branch names, several live branches for one claim, and integration-branch rewrites of the recorded `origin/<branch>`, without fetching. Integration names come from `integration_branch` (default `main`; `CONDUCTOR_INTEGRATION_BRANCH` overrides) and `retired_integration_branches`; see [install.md](install.md).
- **`exposed`** reports stale feature branches (no push for six hours, no open PR after 24), commits on HEAD missing from recorded remote refs, dirty files older than 24 hours, and a worktree cleanup preview with no apply step. Optional `gh` adds PR queries; without it PR staleness is skipped and labeled. It is not permission to delete.

## Fast-forward a dirty checkout

`forge checkout-sync` fast-forwards the current branch while keeping the staged and unstaged layers of a dirty checkout. It never fetches: `--target` names an existing local ref, defaulting to the workspace integration policy.

```sh
forge checkout-sync --repo /path/to/checkout --dry-run --json
forge checkout-sync --repo /path/to/checkout --recovery-dir /path/private/recovery-parent --json
forge checkout-sync --recover /path/private/recovery-parent/checkout-sync-recovery-ID --json
```

- **Recovery parent.** Applying needs `--recovery-dir`: an existing directory you own, mode 0700, outside the checkout. Forge never creates one. A dry run or an already-even checkout needs none.
- **Dry run** writes nothing except the lease file `.git/governance/commit-review.lock`.
- **A real run** snapshots the checkout (`refs/snapshots/forge/checkout-sync-*`) and journals each step.
- **`--recover`** takes the exact transaction directory holding `journal.jsonl`, and no forward-sync flags. A completed journal is reported as such; it does not undo a successful sync.

JSON has `schema_version: 1` and `interface: "forge.checkout-sync"`. Forward reports carry `branch`, `target`, `old`, `new`, `ahead`, `behind`, `fast_forwardable` (the reconciled dirty state, not ancestry alone), `blocked_by`, `snapshot` and `recovery_directory`. `outcome` is `even`, `would-fast-forward`, `fast-forwarded` or `blocked`; recovery gives `journal-marked-complete`, `journal-marked-recovered` or `recovered`.

Exit 0: preview ok, already even, completed, or recovered. Exit 3: expected refusal (ahead or diverged, path collision, reconcile conflict). Exit 2: bad arguments or any capture, policy or recovery failure.

## Recover a commit

```sh
forge candidate commit --repo /path/to/repo -- -m "message"
```

This runs `git commit` under the exclusive review lease. First it snapshots the staged index and working tree and prints the recovery ref on stderr; if the snapshot fails there is no commit. Hooks run normally and Git's exit code is returned unchanged. Nothing Git or a hook changes afterwards is rolled back.

The ref `refs/snapshots/forge/snapshot-...` is a merge commit: `REF^1` is the staged index, `REF^2` the working tree.

```sh
git ls-tree -r REF^1
git show REF^2:path/to/file > recovered-file
```

Recovery refs are kept until you delete them. Rejected inputs: non-UTF-8 paths, special files, submodules, nested Git metadata, unmerged or sparse indexes.

- **Admitted:** tracked and non-ignored untracked files.
- **Limits** (lower with `--max-entries`, `--max-file-bytes`, `--max-total-bytes`): 100,000 paths, 64 MiB per file, 2 GiB per tree.
- **Signals.** SIGINT or SIGTERM is forwarded to Git (to its own process group when all standard streams are redirected), then Git is killed after one second. With a terminal, hook subprocesses may outlive it and keep the lease. SIGKILL cannot be cleaned up.
- **Hooks.** The lease descriptor in `LLM_GOVERNANCE_COMMIT_LOCK_FD` must stay open through the hook. A hook that needs review attestation runs `forge candidate attest-message`.

## Workspace hygiene report

```sh
forge workspace-hygiene --repo /path/to/repo --json --live-ref origin/main
forge workspace-hygiene --repo /path/to/repo --exit-nonzero-on-exposure
```

The full read-only report; it deletes nothing.

- The live ref defaults to the current branch; a detached HEAD needs `--live-ref`.
- JSON covers worktrees, expired and idle claims, unpushed and stale branches, local-only commits, stale dirty files, leases, checkout drift and `gh_errors`. The text report adds the reaper preview.
- A claim is idle after 90 minutes with no change to it or its claimed paths.
- A missing upstream ref is not proof of merging; those rows are review-only.
- Exit 0 for a produced report. With `--exit-nonzero-on-exposure`, 1 for stale feature branches, local-only commits or stale dirty files (other findings do not count). Setup or input errors exit 2.

## Land a branch

```sh
forge land <branch> [--dry-run] [--config PATH]
```

1. Takes an exclusive lock on `<clone_dir>.lock`; a second landing waits for it. The lock and log names replace a dot suffix in the folder name: a clone at `site.io` gets `site.lock` and `site.logs`.
2. Updates the persistent clone at `clone_dir` (unset: `$XDG_CACHE_HOME/llm-forge/land/<repo>`, else `~/.cache/...`), creating it on first use, then resetting, cleaning and fetching it. Ignored state such as `.venv` or `target/` is kept. The branch must already exist on `<remote>/<branch>` (push it first), and `user.name` and `user.email` must be set in the checkout you run from.
3. Reads the target branch's own `.forge/land.toml`. Your checkout's copy (or `--config`) is used only when the target has none yet, so a branch cannot loosen its own gate.
4. Rebases the branch onto the target. It refuses a conflict, an empty range, or a commit missing a key in `required_trailers`.
5. Runs every `[[setup]]` step, then each `[[check]]` whose `paths` regexes match a changed path (no `paths`: always). Steps run under `sh -c` in the clone with `path_prepend` on `PATH` and `[env]` set, get `FORGE_LAND_BASE` (target sha) and `FORGE_LAND_CHANGED` (a file listing changed paths), are killed after `timeout_s`, and log to `<clone_dir>.logs/<name>.log`. A failed `blocking = false` step is reported but does not stop the landing.
6. Pushes the rebased head as a fast-forward, then deletes the branch. If someone landed meanwhile the push is refused; run it again.

`--dry-run` does everything except the push and the delete. Exit 0 landed (or dry run passed), 1 a setup or blocking step failed, 2 an error: config, clone, rebase, trailers, or a push refused after the checks passed.

```toml
# .forge/land.toml  (unknown keys are an error)
target = "main"                    # required; remote defaults to "origin"
required_trailers = ["Agent"]
path_prepend = ["target/install/bin"]

[[check]]
name = "tests"
run = "make test"
paths = ['^native/', '^Makefile$']
timeout_s = 3600                   # required on every step
blocking = true                    # default
```

`post_land` runs in the invoking checkout after `git fetch <remote> <target>`, only when it is on `target`, with a 600 s limit; failure only warns.

## Scheduled checks

`forge sweep` runs audits too slow for every landing, from its own clone. Run it from the checkout root: it reads `.forge/land.toml` and `.forge/sweep.toml` there, then the target branch's copies in the clone govern the run.

```sh
forge sweep run
forge sweep install --print    # show the units; write nothing
```

**Scheduling is a separate, optional step.** Building or installing llm-forge does not schedule anything, and neither does editing `.forge/sweep.toml`. Only `forge sweep install`, run by you once per checkout, writes systemd user units, so it works only on Linux with systemd (`systemctl --user`, `systemd-analyze`). `forge sweep run` needs no systemd.

**`forge sweep run`**

1. Locks its own clone (`<clone_dir>.lock`; unset: `$XDG_CACHE_HOME/llm-forge/sweep/<repo>`), so a sweep and a landing never wait on each other, updates it as `land` does and checks out the target head.
2. Takes the range base from `refs/forge/swept` (the last green head) if the target contains it, else the head's parent.
3. Runs the land `[[setup]]` steps (a failure stops the run), then the land checks named in `land_checks`, then the sweep's `[[step]]`s, without stopping early. `FORGE_LAND_BASE` is the range base, `FORGE_LAND_CHANGED` lists every tracked path, and `FORGE_SWEEP_OUT` is the run's output directory.
4. Moves `refs/forge/swept` only if every setup and blocking step passed, so a red range is rechecked next time. A sweep never commits or pushes.

**Logs.** Step logs and `summary.md` go to `<report_dir>/<UTC stamp>/` under the checkout you ran from, and the summary is copied to `<report_dir>/latest.md` before the first step and after each. The verdict reads INCOMPLETE until the last step finishes, so a run cut short is not mistaken for green; then GREEN or RED. After each run the newest `keep_runs` stamped run directories are kept (default 14, must be positive) and older ones are deleted; other files there are left alone.

Exit 0 green, 1 a setup or blocking step failed, 2 an error before the steps (config, clone, fetch).

**`forge sweep install`** (without `--print`) writes `forge-sweep-<checkout dir>.service` and `.timer` to `$XDG_CONFIG_HOME/systemd/user` (default `~/.config/systemd/user`), checks them with `systemd-analyze --user verify` (removing them if that fails), runs `daemon-reload` and `enable --now`, and fails unless the timer is then active. `--print` shows both units and the worst-case run time (the sum of step timeouts) instead.

- The service is `Type=oneshot` at `Nice=10`, run in the checkout as `launcher` followed by `forge sweep run`, with the installing shell's `PATH`. systemd never starts a second sweep while one runs.
- The timer fires on `calendar`, a systemd `OnCalendar=` expression. It is `Persistent=false`: a fire missed while the machine was off is skipped.

Reinstall after changing `calendar`, `launcher`, the forge path or your `PATH`. `systemctl --user list-timers 'forge-sweep-*'` shows the next fire.

```toml
# .forge/sweep.toml
report_dir = "reports/sweep"           # relative to the checkout
keep_runs = 14                         # default
calendar = "*-*-* 00:30:00"
launcher = ["/usr/bin/timeout", "--kill-after=30", "5400"]
land_checks = ["tests"]                # names from .forge/land.toml

[[step]]
name = "dependency-audit"
run = "cargo audit --file Cargo.lock"
timeout_s = 600
blocking = false                       # advisory: never holds the ref
```

Sweep steps take no `paths`. Step names must be unique across land setup, named land checks and sweep steps.
