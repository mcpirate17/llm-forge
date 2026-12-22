# Local checks

Verification before a PR runs on your machine against a clean, committed checkout; there is no hosted CI. This page covers `forge check` (run through `make local-check`), `forge verify` (`make local-verify`), `forge preview` (`make local-preview`), the `docs-check` step and the commit hook (`make hooks`). A receipt does not authorize a push or merge. Branch and landing rules are in [git-workflow.md](git-workflow.md).

```sh
make local-check      # forge check --all: every step
make local-verify     # forge verify --require-all: revalidate the latest receipt
make local-preview    # advisory plan for uncommitted edits
```

## What `forge check` does

`forge check` refuses a dirty checkout: tracked changes and untracked files both block it, except paths under a prefix in the policy's `allowed_untracked_prefixes` (this repository allows `research/`). Commit first, then check. Steps run only on Linux.

**The policy.** `.forge/local-check.toml` lists `[[setup]]` steps (resource preflight, then an isolated install), then `[[check]]` steps, each with `run`, `timeout_s` and optional `paths` regexes. It is read from the base ref (`origin/main` by default, `--base-ref` to override) whenever it exists there; only when the base ref has none does the committed copy in your checkout apply. Editing the policy therefore cannot change the gate that judges your own change. The policy's `base_ref` must equal the one selected.

**Selecting steps.** A step with `paths` runs when any changed path (against the merge base) matches one of its regexes; a step without `paths` always runs. `make local-check` passes `--all`; `make local-check LOCAL_CHECK_ARGS=` selects by path instead. A change to `Cargo.toml`, `Cargo.lock`, `Makefile`, `conductor.mk`, `forge.toml`, `AGENTS.md`, `.forge/`, `.github/workflows/`, `native/forge/` or `native/forge-cli/` always runs every step. Run the full check before opening a PR, and again if your commits or `origin/main` change.

**This repository's steps:**

| Step | Runs when a changed path is under |
|---|---|
| `git-diff-check`, `docs-check` | always |
| `installed-runtime` (tests of an installed, relocated build), `rust-forge-clippy` | `native/` |
| `rust-forge-tests` | `native/`, `ledger/` |
| `rust-forge-format` | `native/forge/`, `native/forge-cli/` |
| `rust-conductor-*`, `native-contract-registry` | `native/conductor-native/` |
| `rust-slop-*` | `native/slop-core/` |
| `rust-product-value-format` | `native/product-value/` |
| `rust-product-value-clippy`, `-tests` | `native/product-value/`, `native/conductor-native/` |
| `python-contracts` | `native/`, `src/`, `pyproject.toml`, `uv.lock`, `candidate_policy.toml` |
| `rust-dependency-audit` | a crate `Cargo.toml` under `native/` |

Clippy and test steps run Cargo with `--offline --locked`; clippy uses `-D warnings`. The dependency audit needs `cargo-audit`; a missing tool, a failed advisory-database update or a vulnerable package fails it. `python-contracts` is the only step that runs Python: it builds an environment from `uv.lock` and this checkout's crates and never reads an installed one; it needs `uv`, Python 3.12 and, on the first run, network access. The checks run no performance workloads.

**Environment the policy sets.** `RUSTUP_TOOLCHAIN=1.98.0`, `CUDA_VISIBLE_DEVICES=""`, `RUST_TEST_THREADS=2`, `CARGO_BUILD_JOBS=8` (an upper bound) and `PYO3_PYTHON` pointing at a path that does not exist, so a stray Python binding fails visibly. Each step also runs with `GIT_*`, `CARGO_PKG_*`, `CARGO_MANIFEST_DIR`, `CARGO_MANIFEST_PATH`, `OUT_DIR` and `PYO3_CONFIG_FILE` unset. The runner installs Forge to `forge-tools/native-install` in the common Git directory, puts its `bin` first on `PATH` and exports `FORGE_BIN`, `FORGE_INSTALL_ROOT` and `FORGE_CHECK_BIN`.

**Parallelism.** Checks run one at a time; `--jobs 2` allows two independent ones (the range is 1 to 2). It does not set Cargo workers or test threads. Compiler workers are capped by `CARGO_BUILD_JOBS` (1 to 64), by the admitted CPU count and by one worker per 4096 MiB of available RAM. Every run, even with one worker, needs at least 2 CPUs and 8192 MiB available. Admission observes capacity and reserves nothing.

**Sandbox tests.** `make test-sandbox` is not part of `local-check`. It runs the ignored `forge` and `forge-cli` tests in delegated systemd scopes and lists those it could not run, with the missing input. The Python tests need `SANDBOX_PYTHON=/venv/bin/python` (an environment with pytest, coverage, CPU torch, numpy, conductor_native and forge_test_record); other inputs come from `FORGE_*` variables. A `[schedule.<check>]` table can set `cpus`, `resources` and `depends_on`: checks sharing a resource name never overlap, summed CPUs cannot exceed the pool, a request beyond the pool or a dependency cycle is refused before setup, and a failed prerequisite skips its dependents and prevents a pass. A check with no schedule entry takes the whole CPU budget and runs alone; here only `git-diff-check` and `docs-check` have entries.

**Running tests by hand.** Tests and CLI benchmarks need `FORGE_TEST_BIN` set to an absolute path of a regular executable file, not a symlink. `make test` installs the release CLI first and supplies it.

```sh
make build
FORGE_TEST_BIN="$PWD/target/release/forge" \
  cargo +1.98.0 test --release --locked --manifest-path native/forge/Cargo.toml \
  --test native_session_start
```

Use your own target directory in that path if you set `CARGO_TARGET_DIR`. Opt-in mutation fixture runs are not part of the check; see [mutation.md](mutation.md).

## Receipts and `forge verify`

Each run writes `forge-checks/run-<nanoseconds>-<pid>/` in the common Git directory (`.git/` in a plain clone): `receipt.json`, one log per step, `changed.txt`, `changed-python.txt` and `build-resources.json`. The `latest` pointer moves there before any step runs, so a failed or interrupted run becomes the latest. Each check keeps the five newest run directories, its own included, and removes older ones.

A schema-2 receipt records per step the wall time, child CPU time, peak process RSS and retained and discarded log bytes. Each log keeps at most 16 MiB; a failure prints the log's last 20 lines. `build-resources.json` notes the requested and selected worker counts; it approves nothing. For measured numbers see [performance.md](performance.md).

`forge verify` proves that the latest attempt passed and still matches the checkout. It rechecks the log hashes, the committed HEAD and tree, the base ref and merge base, the changed paths, and the base ref's policy. It only accepts the latest attempt (`--receipt` must point to it), so a failed newer run cannot hide behind an older pass. `--require-all`, which `make local-verify` sets, also rejects a receipt that selected steps by path. If a commit or `origin/main` has moved since the run, verify fails; run the check again.

| Command | Exit 0 | Exit 1 | Exit 2 |
|---|---|---|---|
| `forge check` | every selected step passed | a step failed | refused or error: dirty checkout, invalid policy, `base_ref` mismatch, lock held, source changed during the run |
| `forge verify` | receipt valid | — | any failure |

`check` holds `forge-checks/lock` exclusively and `verify` shares it. Neither waits: a second check, or a verify during a check, is refused.

## `docs-check`

`docs-check` (`make docs-check`, `scripts/check-docs`) is the one step that looks at untracked files: it measures disk use under `research/reports` and `.forge/reports`, tracked or not, and fails above 64 MB each. That is why it has no `paths`. The receipt does not attest untracked `research/` drafts. It also fails on:

- dated or diary-style page names under `docs/`;
- links that do not resolve (including their `#heading`), and `docs/` pages that `docs/README.md` does not link;
- more pages under `docs/`, a larger page, or more tracked bytes under `docs/` or `research/` than the budgets at the top of `scripts/check-docs` allow;
- data files under `docs/` or `research/` that no page or source file cites by path;
- a home-directory path (`/home/<name>`, `/Users/<name>`) in a page.

## Commit hook

`make hooks` sets `core.hooksPath` to `.githooks` in this clone. From then on `.githooks/pre-commit` runs `scripts/check-docs` before every commit and blocks the commit when it fails. It is off until you run `make hooks`, and applies only to that clone.

## `forge preview`

For uncommitted edits, `forge preview` is a fast loop, never a pass.

```sh
make local-preview                                                   # plan only
forge preview --path native/forge/src/example.rs --execute --filter test_name
```

- By default it prints a read-only plan for tracked dirty and non-ignored untracked source paths (or the exact `--path` values). `--details` lists the full path inventory.
- `--execute` copies versioned, non-ignored source into a disposable snapshot under `forge-previews` in the common Git directory and builds and tests the selected crates there. It is not a Git worktree or branch. `--filter` limits tests by name; `--timeout-seconds` defaults to 600.
- Graph-selected targets are used when available; if the graph is missing or incomplete this is reported and the affected crates stay selected. A change to conductor-native or slop-core also selects the dependent Forge library and binary.
- Preview never builds Python bindings or runs `.venv/bin/python`. It lists the Python compatibility tests it left out as `excluded_compatibility_tests`, and execution output reports `native_only`.
- Caches are locked and keyed by crate features, toolchain, host and environment; changed source invalidates them. Tests always rerun. A source change during execution voids that preview's receipt.
- It never writes `forge-checks/latest` and cannot satisfy `forge verify`. Run `make local-check` for that.
