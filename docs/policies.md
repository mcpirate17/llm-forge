# Optional host policies

These are policies a host project can adopt: claims, one landing gate, leased worktrees and a read budget. llm-forge ships the tools behind them; `claude` or `codex` hooks already enforce claims before edits and the whole-file Read guard ([harness](harness.md)). The mutation-evidence rule `KB-MUT-02` is on [mutation](mutation.md). Related: [messaging](messaging.md), [git-workflow](git-workflow.md), [review](review.md), [context](context.md).

## KB-GOV-01: claims and leased worktrees

Rule: before editing, register a narrow claim naming the paths and why. A claim over a glob or the repository root is a lock on everything and should be rejected. Before handoff or commit, confirm nothing outside the claim changed, then release it. Claims are shared by every worktree of one checkout, and an expired claim is absent, not extended. A worktree is scratch: work that must survive review belongs on a branch.

Why: two agents, or an agent and a maintainer, otherwise change the same paths unnoticed.

Implemented by:

- The PreToolUse claim gate denies edits without a live claim in `enforce` mode and adds a note in `warn` mode ([install](install.md)).
- `forge claim create|release|touch|list`. `create` takes paths and `--justification`. `--expected-minutes` defaults to 45, `--max-minutes` to 60; `--hours H` sets the maximum in hours instead, still at most 2.
- `forge branch-policy` (`check-branch`, `bind`, `unbind`, `audit`, `status`, `exposed`) checks branch names and binds a branch to a claim.
- `forge workspace-hygiene` reports unowned or stale trees and checkout exposure. `--exit-nonzero-on-exposure` makes it a gate.
- The Python module `conductor.worktree_lease` (needs the `conductor` package) writes `.worktree-lease.json` (schema `worktree-lease.v1`) with owner, purpose and expiry. Owner and purpose are required. The default lease is 8 hours and the maximum is 168. Nothing deletes a tree on expiry, so a wrong lease never costs uncommitted work. Expiry only makes the tree show up in `forge workspace-hygiene`.
- `conductor.sandbox` is a copy-only alternative when a narrow claim is enough and no real worktree is needed.

`conductor.mk` has example targets: `governance-claim`, `governance-release-claim`, `governance-claims`.

## KB-GOV-02: one landing gate

Rule: one cheap command is the verdict, and agents run it themselves before pushing. A local PASS should mean what a CI PASS means. A check declares attribution: `"candidate"` always blocks, and `"diff"` blocks only when your diff touched the paths it found something in. Findings in files you did not change are inherited debt, reported but not blocking. An unrelated finding that blocks you is a gate bug, so fix the gate and do not loosen a threshold. Policy is read from the candidate tree, so uncommitted policy edits are inert. Keep blocking local commit hooks off by default. Mutation evidence comes only from automatic engines (`KB-MUT-02`).

Why: a gate that cannot be satisfied by doing your own work well gets bypassed.

Implemented by:

- `forge check` runs the declared checks on the clean committed checkout. `--all` is the full pre-PR gate.
- `forge candidate gate` runs preflight, source audits and a fresh complete CI review.
- `forge land <branch>` rebases, runs the host's `.forge/land.toml` checks, fast-forward pushes and deletes the branch. Checks are re-read from the target branch, so a branch cannot loosen its own gate.
- Attribution is set per check in the host's candidate policy file (the `candidate_policy` key, see [install](install.md)).
- `conductor.mk` has `governance-check`, `governance-audit` and `governance-preflight`.

## KB-GOV-07: landing from a fresh worktree

Rule, for hosts that use worktrees: never checkout, stash or reset the shared checkout. Land through a PR, then fast-forward the shared checkout. If that fails, report the divergence and do not reset. Seed the code graph from the main checkout instead of rebuilding it in each worktree. Before citing a gate PASS, read the per-check status (`passed` or `skipped`) and the size of the change set, since a docs-only change can skip a scanner under a PASS verdict.

Implemented by:

- `forge checkout-sync` snapshots the whole tree, including untracked files, to a private ref and then fast-forwards. `--dry-run` previews it, `--recovery-dir` sets where recovery data is kept, and `--recover DIR` restores from the journal in that recovery directory.
- `make graph-seed-worktree W=/path/to/worktree` runs `conductor.crg_seed_worktree`.
- `make worktree-reap` previews finished worktrees, and `REAP_ARGS=--apply` removes them.

The wrapper that creates a worktree and its lease is the host's own.

## KB-OPS-CTX-01: read budget

Rule: do not read a large source file whole, and do not re-read a file after editing it.

Why: every token spent reading is not spent on the task.

Implemented by:

- The PreToolUse whole-file Read guard denies an unranged Read of a code file of 400 or more lines (fixed threshold) in `enforce` mode and adds a note in `warn` mode.
- The PostToolUse read-budget advisory adds one line per `READ_BUDGET_STEP_TOKENS` (default 30,000) Read tokens in a session; it never blocks.
- `forge context telemetry record|hook-context|summary` records context sizes only, never tool contents. See [context](context.md).
