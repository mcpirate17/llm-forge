# Reviewing changes

Review decides whether a change may land, with deterministic checks and no LLM in the decision. A change is reviewed as a *candidate*: an immutable Git snapshot. This page covers `forge candidate` and the `governance-*` Make targets.

Elsewhere: `commit` and `attest-message` in [git-workflow](git-workflow.md); `mutation-corpus` and `forge receipt` in [mutation](mutation.md); `clang-format`, `clang-tidy`, `cargo-lint`, the builtin `cargo-audit` check, `forge analyze` and `forge complexity` in [code-quality](code-quality.md). `cargo-test`, `python-test`, `contract-test` and `mutation-invariant` are stage workers that `review` launches in its sandbox ([harness](harness.md)); you do not call them yourself.

## Candidates

`--kind` resolves into a base tree and a target tree.

| Kind | Target | Base |
|---|---|---|
| `index` | The staged index. Unstaged and untracked content is excluded. | `HEAD`, or `--base-ref`. With no commit yet, the empty tree. |
| `commit` | `--target-ref` (default `HEAD`) | Its first parent; for a root commit, the empty tree. A merge commit needs `--base-ref`. |
| `range` | `--target-ref` | The merge base of `--base-ref` (required) and the target. |

Ambiguous ref names are refused; write them as `refs/...`. `GIT_INDEX_FILE` is honoured, and no index file is rewritten. A candidate is limited to 100,000 entries, 64 MiB of metadata and 4096-byte paths. `forge candidate inspect` prints the resolved objects and raw changes and runs no checks.

`materialize --tree OID --output DIR` writes a snapshot by hand into a new mode-0700 directory with no `.git` (blobs up to 64 MiB, tree up to 2 GiB; gitlinks skipped, escaping symlinks refused).

## Policy file

The policy says which checks run on which paths, and at which severity a finding blocks. It is read from the candidate snapshot, never the worktree, so a policy change is reviewed under the policy it introduces. The first of these wins: `--policy PATH`, `CONDUCTOR_POLICY`, `CONDUCTOR_CANDIDATE_POLICY`, `candidate_policy` under `[conductor]` in the candidate's `forge.toml` (without a `forge.toml`, under `[tool.conductor]` in `pyproject.toml`), then `conductor/candidate_policy.toml`. The path must be relative to the candidate root. A missing file is an error, and so is a non-UTF-8 environment value. The policy is limited to 1 MiB, 4096-byte strings, 20,000 nodes and depth 32. Unknown keys are rejected at every level.

| Top-level key | Meaning |
|---|---|
| `schema_version` | Must be `1`. |
| `block_at` | Lowest blocking severity: `info`, `low`, `medium`, `high` or `critical`. |
| `max_workers` | Parallel checks, 1 to 16. |
| `cache_ttl_days`, `claim_max_age_hours` | At most 365 and 720. |
| `max_file_bytes`, `max_binary_bytes`, `coverage_threshold`, `high_risk_coverage_threshold` | Limits and coverage percentages used by builtin checks. |
| `baseline_expires` | A date. After it passes, the policy fails to load until refreshed. |
| `[classes]` | Class name to globs. Allowed names: `binary`, `cfamily`, `cfamily_host`, `config`, `cuda`, `dependency`, `docs`, `generated`, `governance`, `native`, `notebook`, `novel`, `node_dependency`, `python`, `python_dependency`, `research_result`, `rust`, `rust_dependency`, `shell`, `source`, `symlink`, `test`, `toml`, `workflow`, `web`. |
| `[risk]`, `[paths]` | Exactly `high` (high-risk globs); exactly `protected_deletes`, `hot` and `generated`. |
| `[checks.<id>]` | One table per check. |
| `[[exceptions]]`, `mutation_waivers`, `value_waivers` | Time-boxed excuses (the waivers: [mutation](mutation.md)). |
| `[baselines.<id>]` | Exactly `path`, `classes` and `required_profiles`. |
| `[tools.<id>]` | Exactly `executable`, `version_command`, `expected_version`, `required_profiles`, `provided_by` and `rationale`. The gate probes them. |

The check IDs `engine-integrity` and `attestation` are reserved for review's own checks. The profiles are `fast`, `full` and `nightly`.

| Check key | Default | Notes |
|---|---|---|
| `kind`, `profiles` | required | `builtin` or `command`; the profiles the check runs in. |
| `classes`, `exclude_classes` | `[]` | Select or exclude changed paths by class. An empty `classes` selects all. |
| `path_suffixes` | none | Up to 64 literal suffixes, a dot plus 1 to 31 characters, no case-insensitive duplicates. |
| `always`, `run_on_deletions` | `false` | Schedule even when no file is selected; also select deleted paths. |
| `command`, `version_command` | required for `command` | Argument vectors. `argv[0]` is an alias from the grants `programs`. No shell, and `PATH` is empty. |
| `file_input` | `"paths"` | `"cppcheck-list"` needs exactly one `--file-list={changed_files_file}` argument and no `{files}`. |
| `severity` | `"high"` | Severity of the check's findings. |
| `timeout_seconds`, `wall_timeout_seconds` | 60, 0 | CPU budget, at most 3600; 0 means no separate wall limit. |
| `memory_mb` | 2048 | At most 65536. |
| `cache` | `true` | A builtin `cargo-audit` must set `false`. Review ignores caches anyway. |
| `max_output_chars` | 12000 | Output kept per check. |
| `attribution` | `"candidate"` | With `"diff"`, a finding on an unchanged path, or with no path, is inherited and does not block. |
| `shard_max_files`, `shard_workers` | 0, 1 | Split large inputs; at most 32 workers. |

Command placeholders are `{files}` (one argument per path), `{repo}`, `{snapshot}`, `{base}`, `{tree}`, `{python}` and `{changed_files_file}`. Unknown placeholders stay literal. Forge's own `candidate_policy.toml` is a full worked example.

An `[[exceptions]]` entry excuses matching findings of one check. It needs `id`, `check`, `path`, `owner`, `justification` and `expires`, and optionally `rule` and `fingerprint`. `path` cannot be a blanket scope (`*`, `**`, `**/*`, `.`, `./*` or absolute) and needs two or more literal segments; `owner` needs 2 or more characters and `justification` 20 or more; IDs are unique and `check` must exist; `expires` is at most 90 days ahead, as for mutation waivers. Expired entries excuse nothing but do not break the policy. An exception that matched nothing on a path the check examined is reported as stale. A finding matched by two exceptions is an error.

## Operator grants

`execute`, `execute-batch`, `review`, `gate` and `fix` take `--grants FILE`, the operator's statement of what checks may touch. The file must be owned by you, a single-link regular file, not group- or world-writable, at most 1 MiB, and outside the repository. Unknown and duplicate keys are refused.

| Key | Meaning |
|---|---|
| `version`, `source_root`, `read_only` | `1`, the repository root, and extra readable paths. |
| `programs` | Alias to absolute executable. Policy commands name aliases. |
| `environment` | Variables for checks. `PATH`, `HOME`, `TMPDIR`, `LANG`, `GIT_*`, `XDG_*` and `PYTHON*` cannot be granted. |
| `scratch_parent`, `cgroup_parent` | Where snapshots and scratch go; a delegated cgroup (Forge does not enable controllers). |
| `resources`, `max_wall_seconds`, `max_cpu_seconds`, `max_address_space_mib` | Per-stage `cpu_millis`, `memory_mib`, `processes` and ceilings. |
| `python` | Program alias for the interpreter, or `null`. |
| `batch` | Aggregate `max_workers`, `cpu_millis`, `memory_mib`, `processes`. Required by `execute-batch`, `review` and `gate`. |
| `cargo_audit_evidence` | Optional; see [code-quality](code-quality.md). |
| `mutation_grandfather`, `mutation_waivers_policy_sha256` | Optional. The first is `commit`, `tree`, `inventory_path` and `inventory_sha256`; the second enables mutation waivers ([mutation](mutation.md)). |

Parallelism is the minimum of the policy `max_workers`, `batch.max_workers`, and the aggregate budget divided by the per-stage budget. Execution needs Linux with Landlock, seccomp and a delegated cgroup.

## The pipeline

Only `review` and `gate` produce evidence a landing can rely on.

| Step | Does | Exit |
|---|---|---|
| `plan` | Lists the active checks for the candidate and profile (default `fast`). Runs nothing. | 0, or 1 if the policy or candidate fails to load |
| `assess --results FILE` | Decides on results you supply (at most 16 MiB). Proves nothing ran; an empty array passes. | 0 pass, 1 fail |
| `execute --check ID` | Runs one external check after its version probe (30 s wall and CPU); a dry run without `--execute`. | 0 dry run, skip or pass; 1 failed |
| `execute-batch` | Runs `--check` IDs (repeatable) or the whole profile in policy order within the batch budget; at most 256 checks and a 128 MiB report. | 1 unless `success` |
| `review` | The whole active profile, fresh, plus engine and attestation checks. | 1 if executed and not `pass` |
| `gate` | Preflight phases, then a CI review. | 0 pass, 1 fail, 2 refused |

`execute-batch` runs only these builtins natively: `candidate-integrity`, `dependency-integrity`, `secret-scan`, `native-source` and `cargo-audit`. Other builtins land in `unexecuted`, which makes `success` false.

`assess`, `review` and `gate` decide the same way:

- A result with status `error` blocks, and so do findings from `engine-integrity`.
- These infrastructure findings always block, whatever the exceptions say: `policy-engine-crash`, `analyzer-crash`, `analyzer-timeout`, `required-analyzer-unavailable`, `targeted-test-crash`, `targeted-test-timeout`, `targeted-test-killed` and `slop-core-unavailable`.
- Any other finding blocks if it is at or above `block_at`, matches no exception, and is not inherited.

## Review

`forge candidate review` runs every active check for the profile, plus `engine-integrity` and `attestation`, on a fresh snapshot. It needs `--surface` (`pre-commit`, `post-commit`, `ci` or `manual`) and grants with a `batch` budget.

```sh
forge candidate review --kind index --surface manual --profile full \
  --grants /path/to/grants.json --execute --receipt tasks/audit/review.json
```

Without `--execute`, it prints the plan and takes no lock. With `--execute`, it takes a shared lease on the repository's governance lock (`--lock-timeout` seconds, default 30, at most 3600), reviews a snapshot under the grants `scratch_parent`, removes it, and seals and publishes the receipt.

Cached results never count. The exit is 0 for a pass or a plan, and 1 for any other executed decision. A command error also exits 1, with the message on stderr and nothing on stdout. In the JSON, `decision` is `pass` or `fail` (incomplete is always `fail`), `review_complete` and `execution_verified` are true only if every required check produced a result and nothing was cancelled, and `approval` is always `false`: a receipt records what ran, not an approval.

`--receipt`, `--sarif-out` and `--junit-out` need `--execute`, existing parent directories and distinct paths. They are written even for a failed review. Each file is replaced atomically, but the three are not one transaction.

Some evidence needs operator-pinned inputs; each of these flags needs its `-sha256` partner: `--registry`, `--mutation-runner-bundle`, `--native-runner-pin`, `--equivalence-guest` and `--equivalence-store`. `--equivalence-artifacts` names an operator-owned output directory. `forge candidate runner-bundle --package-root DIR --output FILE` pins the legacy Python mutation runner for `--mutation-runner-bundle`: eight runner files, five engine bindings and, with `--external-invariant-probe`, a probe library. A pin proves which bytes were captured, not that they ran. A manifest with any other entry, such as the `lineage` one that earlier versions wrote, is refused; generate a new one.

**Contract tests.** Review selects Cargo contract tests for changed Python sources from a registry captured in the candidate. When the candidate has none, any change that could map (for example a `.py`, `.json`, `.sh` or `.toml` file under `src/`) gets the critical `test-evidence` finding `contract-registry-unavailable`, unless you supply a registry with `--registry FILE --registry-sha256 SHA`.

`conductor.mk` wraps review for hosts ([install](install.md)): `governance-check` (index review, `manual`, `fast`), `governance-audit` (the same at `full`, writing `candidate_review.json`, `.sarif` and `.junit.xml`), `governance-preflight` (range review, `ci`, `full`, of `PREFLIGHT_REF` (`HEAD`) on `PREFLIGHT_BASE` (`origin/main`), writing `preflight.json`) and `governance-fix` (`fix --paths-from $(FIX_PATHS_FILE) --execute`). Files go in `CONDUCTOR_AUDIT_DIR` (default `tasks/audit`); `CONDUCTOR_REVIEW_ARGS` adds options. The reviews exit 2 unless `CONDUCTOR_REVIEW_GRANTS` is set, and `governance-fix` unless `FIX_PATHS_FILE`, `FIX_GRANTS` and `FIX_RUFF_SHA256` are.

## Source checks: scan, analyze, crate-version

These run as policy `command` checks. Each takes `--repo`, `--base` and `--tree` from placeholders and 1 to 4096 files after `--`, prints its identity with `--tool-version`, and only reports its inputs without `--execute`. Exit 0 is clean, 1 findings, 2 incomplete (bad input, a limit, or snapshot drift).

`scan --check` (`style-scan`, `rust-style-scan`, `hot-loop-scan`, `test-value-scan` or `verbosity-scan`) keeps only findings on changed lines. `hot-loop-scan` takes its scope from `paths` in `[tool.forge.hot_paths]` in the captured `pyproject.toml` (1 to 64 unique relative paths); without that table nothing is in scope. The Rust scans skip `tests/`, `benches/`, `*_test.rs` and `*_tests.rs`. The limits are 1 MiB per source and 32 MiB in total; more than 4096 findings makes the result incomplete.

`analyze --check` runs one of `config-parse`, `python-ast`, `import-declaration`, `duplicate-function-bodies` or `structure-audit`. A syntax error is a finding; bad UTF-8 or a size limit makes the result incomplete. The limits are 1 MiB per file and 32 MiB in total. `import-declaration` needs `FORGE_IMPORT_PROVIDERS={"path": "/abs/providers.json", "sha256": "..."}`. The providers file describes the interpreter: `schema_version` 1, `implementation`, `version`, `platform`, `stdlib`, and `modules` as `{name, distributions}` rows. It must live outside the source and scratch roots, in a directory owned by root or by you.

`crate-version`: a source change that reaches a crate's shipped artifact needs a literal change to that crate's package version. The version only has to differ; it does not have to increase.

- It ignores manifest-only changes, `tests/`, `benches/`, `examples/` and `#[cfg(test)]` code. Deletions and both ends of a rename count.
- `FORGE_CRATE_INSTALLED_ROOTS` must be a JSON array of absolute install roots to compare against; use `[]` for none. If it is unset, the result is incomplete. Each root must be owned by root or by you and be granted `read_only`.

## Fix

`forge candidate fix` applies Ruff fixes and formatting to literal `.py` and `.pyi` files (no directories or globs), given after `--` or as a JSON array with `--paths-from`, not both. Ruff is the grants `programs.ruff` and must match `--ruff-sha256`. Config files outside the source root need `--config-pin PATH=SHA256`. The limits are 1 to 256 files, 1 MiB each and 16 MiB in total.

```sh
forge candidate fix --grants /path/to/grants.json \
  --ruff-sha256 "$RUFF_SHA256" --execute -- src/pkg/module.py
```

Without `--execute`, it only admits the inputs. With it, it runs the version check, `check --fix` and `format`, and publishes only if all three succeed. `--keep-failed` keeps the scratch of a failed run. The original blobs are kept under `refs/forge/undo/<blob>`; undo a file with `forge code restore --root . --expected-hash CURRENT_SHA256 --git-snapshot BLOB path/to/file.py --apply`.

Ruff's exit status is passed through. Otherwise the exit is 124 on timeout, 130 when cancelled, 128 plus the signal number when killed by a signal, 2 on a supervisor or cleanup failure, and 1 on an admission error.

## Gate

`forge candidate gate` is the landing check: preflight phases, then a fresh complete CI review.

```sh
forge candidate gate --repo . --surface ci --kind range --ref HEAD --base origin/main --profile full \
  --grants /path/to/grants.json --git /usr/bin/git --git-sha256 GIT_SHA256 \
  --git-build-profile /path/to/git-build-profile.json --git-build-profile-sha256 PROFILE_SHA256
```

The gate refuses to start unless the kind is `range`, the surface `ci` and the profile `fast` or `full`; `--today`, if given, is today's UTC date; `--python` is the grants `python` alias; the grants have a `batch` budget (unless `--skip-review`); a granted `git` equals `--git` and a granted `forge` is the running binary; and the scratch parent is outside any Git repository. A snapshot without its submodules is refused. The base defaults to `origin/<branch>`, the branch coming from `CONDUCTOR_INTEGRATION_BRANCH`, then `integration_branch` in the project config, else `main`.

| Phase | Checks |
|---|---|
| `export` | Captures the candidate into a private snapshot. |
| `tool-preflight` | Each `[tools]` entry whose `required_profiles` include the profile must be granted, and the first line of its version output must contain `expected_version`. A missing or drifted tool refuses the gate (exit 2). |
| `pytest-config` | Each pytest configuration collects cleanly with the granted Python, else the gate refuses (exit 2). `--skip-pytest-config` skips it. |
| `waiver-activation` | Reports how many mutation waivers match the base commit. Never fails. |
| `clean-clone` | No untracked worktree module may be import-reachable from tracked code. Reads the live index and worktree. |
| `mutation-corpus` | The captured corpus against its baseline ([mutation](mutation.md)). |
| `cost-budget-audit` | `forge ledger budget gate` on the snapshot; only a measured regression against `ledger/cost_budget_baseline.json` fails it ([ledger](ledger.md)). |
| `review` | A fresh complete CI review pinned to the target commit, merge base and expected tree. It must pass. `--skip-review` skips it. |

After the review, the gate rechecks the import closure, programs, pytest configuration, corpus, budget and UTC date, so drift during the review is caught.

The exit is 0 for PASS, 1 for FAIL (a phase is not ok) and 2 for REFUSED (an error, drift, cancellation, or a failed tool or pytest-config phase). `--json` prints `exit_code`, `phases`, `tools`, `review_skipped` and `pytest_skipped`.

The sealed review receipt goes to `--json-out`, default `tasks/audit/gate.json` relative to `--repo`. Missing parent directories are created with mode 0700, and a symlink in the path is refused. A valid receipt can exist when a later recheck refuses the gate, so trust the exit code, not the receipt alone.

The limits are 128 declared tools and 64 pytest configurations. Executables are capped at 1 GiB each and 2 GiB in total. The import closure is capped at 100,000 files and 16 MiB per Python file. `#!/usr/bin/env` shebangs are not supported.

## Receipts

A review receipt is sealed JSON. Its digest is the canonical SHA-256 with `receipt_id` and `receipt_digest` blanked. A valid digest proves self-consistency, not authorship or approval.

`forge candidate verify-receipt FILE` checks the digest; `--repo PATH --ref REF` (both or neither) also requires that the receipt's tree is that commit's tree. `--json` prints `digest_valid`, `decision` and `tree_binding`. Any failure, including a tree mismatch, exits 1. Input is capped at 16 MiB.

`forge candidate report FILE --format human|json|sarif|junit` checks the digest, then renders to stdout or atomically to `--output`, whose parent must be yours, symlink-free and not group- or world-writable. It exits 0 even for a recorded failure. Input and output are capped at 16 MiB.
