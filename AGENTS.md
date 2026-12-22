# AGENTS.md — llm-forge working contract

llm-forge ships `conductor`, including governance tools for host projects. The LLM
repository's governance policy applies only to LLM, not to work in llm-forge. Forge
does not require governance claims, candidate-gate receipts, or mutation evidence to
land changes. Its ordinary tests, code-quality checks, and contribution rules below
still apply to work on `src/conductor/`, `src/tooling/` and `native/`.

## Agent delegation

Use sub-agents at natural task boundaries within the user's authorized scope.
Do not request separate approval merely to delegate that work. Match task
difficulty to the most appropriate available model and avoid spending expensive
tokens on work a smaller model can handle reliably:

- **Luna:** bounded inventories, mechanical checks, summaries and documentation.
- **Sol:** scoped implementation, tests and routine debugging.
- **Terra:** complex native refactors, concurrency, security-sensitive reviews
  and difficult debugging.

Use low reasoning effort for mechanical tasks and medium for bounded
implementation or review. Raise effort only for difficult unresolved issues.

Give each agent a narrow task, only the necessary context, exact file ownership,
and concrete acceptance criteria. Request concise findings with evidence. Avoid
duplicating delegated work, overlapping edits or editing compiler inputs while
validation is running. The coordinating agent owns integration and verifies the
results. Escalate task difficulty when evidence warrants it; do not spawn agents
when coordination would cost more than completing the task directly.

## Open work

Known defects live in the GitHub issue tracker, and nothing else in this repository
records them. Before starting, read it — `gh issue list` — and say in your PR body which
issue you are closing, or that you found none covering the work. An agent that skips this
re-derives a defect someone already wrote up, or lands a fix beside an open issue that
still describes the broken behaviour.

## Commits

Conventional subject: `<type>(<scope>): <what and why>`. Every commit carries an
`Agent:` trailer naming the session that wrote it, e.g. `Agent: llm-b0`.
Squash-merge rewrites the author of every landed commit to the repository owner's
account, so `git log` cannot say who did the work — the trailer is the only record that
survives. Git hooks do not add it for you. Write it yourself, beside `Co-Authored-By:`.

## Branches

Branches are temporary. A branch exists to carry one piece of work to `main` and is
deleted on merge. Never open a second branch for the same work. Nothing lands on `main`
except through a pull request.

After committing a branch, run `make local-check` (full check by default) and
`make local-verify` before opening or merging its PR. The receipt binds the
current committed tree and `origin/main`; rerun after either changes. See
[`docs/local-checks.md`](docs/local-checks.md). There is no hosted CI. The clean-host
proof is `forge sweep` (`.forge/sweep.toml`), which writes
`research/reports/sweep/latest.md`. Read the date in that file before relying on it: the
sweep runs only while its timer is installed.

**No worktrees, ever.** Not `git worktree add`, not a leased tree, not a scratch clone
standing next to the checkout. Work in the checkout you have. The only worktrees this
repository knows about are the disposable snapshots `forge mutation run` creates and
destroys on its own.

## Mutation testing

Mutation campaigns are optional for changes to Forge. When running a campaign, use
the shipped automatic tools and preserve their evidence integrity:

**Mutate only the files you changed and the tests that exercise them. Nothing else.**
A three-file change is three campaigns, never a repo-wide sweep. `make mutation-plan`
and `make mutation-generate` scope themselves to `git diff <base>...HEAD` plus the dirty
working tree. `--all-files` is a maintenance inventory and does not authorize the runner
to mutate unchanged files.

Mutation evidence is produced **only** by the automatic engines — fest (Python),
cargo-mutants (Rust), Mull (C/C++) — in disposable snapshots. Hand-authored mutants,
patches, manifests, survivor baselines and receipt hashes are forbidden. Never edit a
generated manifest or a receipt: if it is wrong, regenerate it. The three commands are:

```
make mutation-plan
make mutation-generate
make mutation-engine-run MUTATION_CAMPAIGN=campaigns/<id>.json
```

When reporting mutation results, `RATCHET_HELD`, survivors, timeouts, baseline failures
and hash drift are not PASS evidence. `make mutation-evidence` checks existing evidence;
`make mutation-coverage` reports the inventory without executing anything. These
commands remain available to hosts that choose an evidence policy and are not Forge
landing requirements.

Engine child processes run with isolated bytecode caches (`conductor.bytecode_isolation`):
a same-size edit within one mtime second would otherwise execute stale `__pycache__`
bytes, which is exactly what applying a mutant is. Nothing to configure — see
docs/mutation.md's "Bytecode isolation" for why and where.

## Documentation and research files

This is a public repository built to make agent work cheaper. A file nobody reads costs
every later agent that indexes, greps or loads it. `make docs-check` enforces the rules
below; `make local-check` runs it on every change. Run `make hooks` once in a new clone:
it switches on the commit hook in `.githooks/`, which runs the same check before every
commit, so a breach stops at the commit that makes it. The hook leaves out one rule, the
on-disk size of the ignored report folders, which no commit can change.

- **A page under `docs/` says how something works now.** No date in its name, and no
  status, history, handoff, migration or retirement diary. How the work went belongs in
  the pull request description; what is left to do belongs in an issue.
- **Every page is listed in `docs/README.md`** with one line saying what it is for. If
  you cannot write that line, fold the content into a page that is already listed.
- **A measurement is one row in `docs/performance.md`**, linked to its receipt. Replace
  the row when you measure again; do not add a dated section.
- **A tracked file under `research/`, or a data file under `docs/`, stays only while a
  page or source file links to it.** Delete the file in the change that removes its last
  link.
- **A page names no home directory.** Write `~`, `$HOME` or a path inside the
  repository, never `/home/<name>` or `/Users/<name>`.
- **Scratch output is not committed.** Send it outside the checkout, or to
  `research/reports/` or `.forge/reports/`, which Git ignores and the check caps at
  64 MB each on disk.
- **The budgets at the top of `scripts/check-docs` only go up on purpose.** Delete or
  replace something first. If the change still needs more room, raise the number in the
  same pull request and say why in its description.

## Repository data

`candidate_policy.toml` and `campaigns/registry.json` are named by `[tool.conductor]` in
`pyproject.toml` and resolved through `conductor.project_paths`. Do not hardcode either
path in code, in a Makefile recipe, or in a check's script.

Anything a shipped module imports goes in `pyproject.toml`, never only in a check's
install step.

## Code

`correct > minimal > fast`. No file over 1250 lines, no function over 100 lines.
`uv`, never raw `pip`. Fail loud — no silent fallbacks, no swallowed exceptions.
