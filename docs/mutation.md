# Mutation testing

Mutation testing checks that your tests catch defects: an engine makes small changes (mutants) to the code you changed and runs your tests against each one. This page covers campaigns (`forge mutation`), receipts (`forge receipt`), the corpus audit (`forge candidate mutation-corpus`) and the equivalence probe, gate and backlog (`forge equivalence`).

Running mutants needs Linux with a delegated cgroup v2 parent. A host project can adopt the rule below as policy ([policies](policies.md)); candidate review checks it ([review](review.md)).

## KB-MUT-02: automated-only mutation evidence

- **Mutate only what you changed.** A campaign covers one changed file and the tests that exercise it. `--all-files` is an inventory option, never permission to run mutants on unchanged files; the runner refuses targets outside the changed scope on its own. A changed test may bring in an unambiguous paired production module, never a same-named module in an unrelated package.
- **Only generated engines produce evidence** (fest for Python, cargo-mutants for Rust, Mull for C/C++), and only inside disposable snapshots. Never hand-write a mutant, a mutation patch, a campaign manifest, a survivor baseline or a receipt hash, and never edit a generated manifest or receipt; regenerate it.
- **The baseline is recorded, not written.** The first run of a fresh campaign records its own survivor set in the manifest; later runs are scored against it. A recorded baseline does not make `RATCHET_HELD` equal to `PASS`.
- **Landing evidence is a current automatic `PASS` with zero survivors.** Every new or behaviour-changing test needs a registered `PASS` bound to the current source, test and runner; commit the manifest, receipt and registry fragment together. Missing evidence, survivors, timeouts, baseline failures and hash drift all block that change.
- **Old debt is separate.** Files that predate the rule are a read-only inventory (`forge mutation coverage`) to work through in deliberate batches, not as a side effect of unrelated work.
- **Keep the evidence directory reviewable.** Do not commit a receipt for every diagnostic rerun. Keep old campaigns and failure evidence until replacement coverage is current; absence from a registry listing does not prove a file is safe to delete.

## Engines and outcomes

| Language | Engine | Profile |
|---|---|---|
| Python | fest (`fest-mutate` 0.1.3 or later) | confined Fest, one source per campaign (`--fest-confined`) |
| Rust | cargo-mutants 27.1.0 | root Cargo (default), confined workspace (`--cargo-workspace`), or value contract |
| C/C++ | Mull built for LLVM 18 | confined Mull, one standalone source and one test driver (`--mull-confined`) |

Each mutant ends `KILLED` (a test failed), `SURVIVED` (every test passed), `NO_COVERAGE`, `UNVIABLE` (did not build), `TIMED_OUT` or `ERROR`. Only `KILLED` and `SURVIVED` count toward the score. The per-mutant time limit is the manifest's `mutant_timeout_seconds` when set, otherwise three times the baseline test run, with a 60-second floor. Survivor sets can differ when several workers run at once, so the confined profiles require one worker (`--jobs 1`, `--python-jobs 1`).

## Plan and write campaigns

```sh
forge mutation plan python --fest-confined --python-jobs 1   # writes nothing
forge mutation write python --fest-confined --python-jobs 1
```

The default scope is the diff against `--base` plus dirty files under the owner's active claims; `--only PATH` selects exact sources instead. A dirty checkout with no claim, or a branch with nothing changed, prints `{"status":"REFUSED","error":...}` and exits 4. Sources an existing campaign names are skipped unless `--include-covered`; `READY` with zero new campaigns is not evidence. `--priority-policy` refuses `--all-files` and an empty scope; its `--priority-telemetry FILE` holds unverified hints under `campaigns[<id>]` (`cost_hint_seconds`, `dependency_impact_hint`).

`write` puts `<campaign-id>.json` under `--campaigns-root` and a fragment `registry.d/<campaign-id>.json` beside the registry holding `{"manifest": "<campaigns-root>/<campaign-id>.json"}` (registry location: [install](install.md)). It refuses to replace an existing manifest; `--force` replaces it and loses the recorded survivor baseline. Campaign IDs are `<owner>_<source-slug>_<engine>_<day>`. C/C++ campaigns need `--extra-test SOURCE=TEST`.

## Run a campaign

```sh
forge mutation inspect path/to/campaigns/<id>.json
forge mutation run --allow-mutations \
  --execution-grants /path/to/grants.json --execution-grants-sha256 GRANTS_SHA256 \
  path/to/campaigns/<id>.json
```

`inspect` runs nothing. (Review findings that name `make mutation-generate` and `make mutation-engine-run` mean `forge mutation write` and `run`; those Make targets exist only in Forge's own checkout.) `run` copies the repository into a disposable snapshot, mutates the snapshot, scores the result and writes a receipt; the checkout itself is never mutated. Every profile except the Rust value contract needs `--execution-grants` with its digest.

The receipt goes to `--receipt`, or to the configured `mutation_receipt_root` ([install](install.md)).

`inspect` exits 0 for `READY`, 3 for `NOT_READY` and 4 when the manifest cannot be loaded. `run` exits 0 for `PASS` or `RATCHET_HELD`, 1 for any other status, and 4 when refused before scoring or cancelled by a signal (it prints a `REFUSED` JSON). Exit 0 does not mean `PASS`; read `status` in the receipt.

Receipt statuses: `PASS` (every planned mutant scored, none survived; the only landing evidence), `RATCHET_HELD` (complete, every survivor is in the recorded baseline), `FAIL` (a survivor not in the baseline), `ERROR` (an `ERROR` outcome), `INCOMPLETE` (a `TIMED_OUT`, `NO_COVERAGE`, `UNVIABLE` or unstarted mutant, or an engine that did not finish) and `CANCELLED`. A run that leaves a selected source unscored is refused with exit 4 and an `INCOMPLETE` receipt. A receipt carrying `engine_partial_progress` or `engine_partial_progress_error` (after a timeout) cannot be `PASS`. A cancelled run, or one with unstarted mutants, never records a survivor baseline. Process capture keeps at most 16 MiB of stdout and 1 MiB of stderr; more refuses completion.

### Bytecode isolation

Applying a mutant rewrites a file to the same size within one second, which is exactly the case where Python keeps running a stale `.pyc`. So every Python child of a run gets a private `PYTHONPYCACHEPREFIX` inside the run's scratch directory, and the cache of each mutated file is deleted before the child that must not trust it starts. The code is `conductor.bytecode_isolation` and the pytest plugin `conductor.mutation_pycache_evict`; there is nothing to configure.

### Execution grants

The grants file is a strict JSON document you own, outside the repository; unknown fields are refused. Pass its SHA-256 separately so a changed file is caught.

| Field | Contract |
|---|---|
| `version`, `source_root` | `1`, the repository root |
| `scratch_parent`, `cgroup_parent` | where the snapshot is made; an existing delegated cgroup v2 directory |
| `read_only` | 1 to 120 readable paths; there is no implicit `PATH` or `/usr` grant |
| `programs` | alias to `{"path": ..., "sha256": ...}` for every executable the engine runs |
| `resources` | `cpu_millis`, `memory_mib` (aggregate cgroup memory), `processes` |
| `max_wall_seconds` | 1 to 86400 |
| `cargo_workspace`, `python_guest`, `mull_toolchain` | profile-specific, below |

Network is denied. Do not grant credentials or Git metadata. A positive `MUTATION_MEMORY_CAP_GIB` is refused, because the cgroup limit replaces it. If cleanup cannot be confirmed, the snapshot is kept for you to inspect.

| Profile | Requirements |
|---|---|
| Root Cargo (default) | Program aliases `cargo`, `cargo-mutants`, `rustc` and `rustdoc`. |
| Confined workspace (`--cargo-workspace`) | `--cargo-test-filter` (at most 256 bytes, ASCII identifiers joined by `::`) needs `--cargo-test-target`. Subjects at the workspace root are refused. External packages must come from crates.io, through an offline seed built with `forge mutation cargo-seed` and named in `cargo_workspace` (`lockfile`, `seed`). |
| Value contract (`--rust-value-contract FILE` and its `-sha256`) | One dependency-free root package with an explicit `[[test]]` target. The declaration has `schema_version`, `target` (`manifest_path`, `package`, `test`), `baseline_repetitions` (2 to 5), `required_contracts` and `ranked_tests`. Use `--jobs 1` and the same `--only` scope throughout. It refuses grants and needs `RUSTUP_HOME`, `CARGO` (a `cargo` under `$RUSTUP_HOME/toolchains/<name>/bin/`) and `FORGE_MUTATION_CGROUP_PARENT` (a delegated cgroup v2 parent under `/sys/fs/cgroup`); its sandbox reads `/usr` and the toolchain. Not combinable with `--cargo-workspace`. |
| Confined Fest | The only Python profile. A private prefix (mode 0700) with exactly one `lib/python3.12` tree and `fest`, `pytest`, `pytest-cov` and `coverage`. `forge mutation fest-guest` exports its inventory (at most 10,000 entries, 256 MiB in total, 32 MiB per file). The grant adds `python_guest` (`root`, `manifest_path`, `manifest_sha256`, `external_files`) and aliases `python` and `fest`. A configured `[tool.conductor].snapshot_python` is refused. |
| Confined Mull | One translation unit and one test driver in the same language (C11 or C++17). The host needs CMake 3.28 or later, Ninja, and Clang and LLVM 18. Aliases must be exactly `cmake`, `ninja`, `clang`, `ld`, `llvm-profdata`, `mull-runner`, `sh` and `uname`. `mull_toolchain` (digests from `forge mutation mull-inventory`) is limited to 256 files, 8 directories, 256 MiB per file, 1 GiB in total, 20,000 entries and 120 read roots. When pins change, `forge mutation refresh` previews and `--apply` rewrites them, keeping the survivor baseline; `NOT_EVALUATED` is not a pass. |

## Receipts

A receipt (`llm.mutation-testing.receipt.v3`) is the result of one run. It must agree with its manifest's hashes and with the runner and source pins. A receipt with `source_matches_git: false` is rejected, so evidence needs committed inputs. Per-mutant rows sit in `detail`, whose `encoding` is `json` (below 50 mutants and 32 KiB), `zstd+base64`, or `superseded` when another kept receipt for the campaign replaced the rows (`superseded_by` names it).

- `forge receipt show PATH` prints the receipt with its rows expanded; it refuses superseded receipts.
- `forge receipt verify --receipt R --tree T` checks four byte bindings against an immutable tree: `manifest_blob_in_tree`, `manifest_sha256`, `source_pins` and `inventory_digest`. Exit 0 on PASS, 1 on FAIL, 4 on REFUSED. It says nothing about mutation outcomes.

`make mutation-retention` still runs the legacy Python package: it reports receipts the evidence gates can no longer cite, and `MUTATION_RETENTION_APPLY=1` deletes them.

## Check existing evidence

These commands read receipts and never run mutants. `forge mutation evidence PATHS` (or `--changed --base REF`) checks named or changed test files, `coverage` inventories every test file, and `canary` checks that every receipt can be read.

All three exit 0 when clean and 4 when refused. Otherwise `evidence PATHS` and `coverage` exit 5 on any rejection, `canary` 5 on a validator-side rejection (the three kinds below), and `evidence --changed` 5 on a validator-side rejection or 6 when evidence is only missing.

Each rejection is `{receipt, kind, detail}`, totalled in `rejection_counts`. Validator-side kinds are `decode_error`, `schema_error` and `manifest_load_error`; the rest (`no_campaign`, `scope_error`, `not_pass`, `superseded`, `runner_map_mismatch`) are evidence debt. `RATCHET_HELD` is rejected as `not_pass`. `runner_map_mismatch` means the receipt's runner is no longer accepted, or its recorded runner hashes are missing, malformed or contradict each other. `--github`, accepted only with `evidence --changed`, emits workflow annotations and appends to `GITHUB_STEP_SUMMARY` when set.

Candidate review's `mutation-evidence` check ([review](review.md)) can require more than one source per test: `[tool.conductor.mutation_value_contexts]` maps a test node ID to a list of sources, and each needs its own current registered `PASS`. These entries add obligations, not waivers. That check's findings can be waived only by a person, in the candidate policy, and a waiver never changes a receipt: `mutation_waivers` exempt named paths until an expiry date, bound to the integration base and the sources' hashes; `value_waivers` turn `new-test-value-not-admitted` into info-level `new-test-value-waived` for listed test node IDs. Both apply only when the review grants pin the policy digest (`mutation_waivers_policy_sha256`).

### Which runner results are accepted

A receipt records `runner_results_version`, and that number decides whether its runner is still accepted. A version below the minimum is rejected with a request to re-run the campaign; one newer than this Forge knows is rejected until Forge is upgraded. A receipt that records no version is accepted, and its evidence row carries a `runner_advisory`. Editing or rebuilding Forge does not void receipts: the version rises only when a change alters how mutants are applied, how outcomes are decided or what a receipt field means. The runner hashes in a receipt are provenance; they are compared only when you pin a runner, as below.

### Pinning the runner identity

On a host without Forge's native sources, `forge mutation identity` (Linux) prints a `llm.mutation-testing.native-runner-pin.v1` document (Git revision, source fingerprint, executable SHA-256) and refuses a dirty or unknown build. Save it outside the audited repository and pass `--native-runner-pin FILE --native-runner-pin-sha256 SHA256` to `evidence`, `coverage`, `canary` or the corpus audit.

### Attributing test results

`forge mutation results --adapter pytest-junit|ctest-junit|cargo-libtest --report FILE --test NODEID` parses an existing report into ordered attribution JSON and never runs tests. `--test` is required; repeat it in rank order. The report is capped at 64 MiB. Exit 0 when the parsed status is `COMPLETE`, 1 otherwise, 2 for an unreadable or oversized report or test IDs invalid or ambiguous for the adapter.

## Corpus audit

`forge candidate mutation-corpus` checks that the registered corpus (fragments, manifests, the files they name and receipts) still reproduces against a recorded baseline. It runs no mutants and creates no receipts.

Git and its build profile are pinned by digest (`--git`, `--git-build-profile` and their `-sha256`), as in candidate review ([review](review.md)). `make mutation-patch-audit` runs it from `CONDUCTOR_MUTATION_*` variables; `make mutation-patch-audit-record` adds `--summary --write-baseline`. `--mutation-runner-bundle` with `--mutation-runner-sha256` is needed only for receipts from the legacy Python runner. The Make targets exit 2 unless all six `CONDUCTOR_MUTATION_GIT*` and `CONDUCTOR_MUTATION_RUNNER_*` variables are set. With no `--kind` it audits the live working tree; a `--kind` audits an immutable candidate and needs `--scratch-parent`.

Exit 0 for `CLEAN` or `RECORDED` (`--write-baseline`); 7 for `REGRESSED` (new findings) or `BASELINE_STALE` (findings resolved since the baseline); 6, overriding 7, for any new or resolved `stale_mutations` or `unloadable_manifests` entry; 1 when refused (bad pins, drift, timeout, signal, malformed data). The audit accepts `RATCHET_HELD` receipts as reproducible; that is not a campaign `PASS`. A nonzero exit does not prove that a requested baseline write did not happen.

## Equivalence probe

A survivor means the tests cannot see the code, or the code has no effect. The probe calls each function with the arguments the real tests recorded, then again with one construct removed, and compares the return values. It also replays amplified (extreme) inputs.

| Bucket | Verdicts |
|---|---|
| counted | `LIVE`: the return value changed on recorded inputs |
| blocking | `REACHABLE_BUT_UNTESTED`: it changes only under amplified inputs, confirmed by 3 control repeats beyond the function's own jitter |
| advisory | `NO_DIFFERENCE_OBSERVED`, `WITHIN_NUMERIC_NOISE`, `NONDETERMINISTIC` |
| untested, unreached | `NOT_EXERCISED` (no recorded call), `NOT_REACHED_BY_DRIVERS` |
| incomplete | `TIMEOUT`, `PROBE_FAILED`, `UNREPORTED` |
| unmeasured | `OVER_BUDGET`, `BASELINE_UNUSABLE`, `UNCOMPILABLE`, `ARGUMENTS_UNCOPYABLE` |

If pytest cannot run the driver tests (an import error, for example), the module is reported as incomplete and the driver files are named; it is not counted as `NOT_REACHED_BY_DRIVERS`. A clean sweep yields `NO_DIFFERENCE_OBSERVED` and goes to a human. Nothing excuses a survivor automatically.

A probe waivers file `{"waivers": [{"module": ..., "rule": ..., "qualname": "*"}]}` (`qualname` defaults to `*`) turns a blocking probe finding into an advisory one marked `waived: true`; it does not touch mutation receipts. Candidate review runs the probe as the `equivalence-probe` check: blocking findings are high severity, incomplete ones medium. `make slop-probe SLOP_MODULE=path.py SLOP_TESTS='tests/...'` runs the legacy Python probe on one module.

## Equivalence gate

`forge equivalence gate` runs the probe on whole Python modules inside a confined stage, from an exact `--commit` or from `--live` inputs.

```sh
make slop-gate SLOP_GRANTS=/path/to/grants.json SLOP_GUEST_PATH=/path/to/slop_core.so SLOP_GUEST_SHA256=GUEST_SHA256
```

- **Live inputs** are tracked files with their working bytes plus root `pyproject.toml`, and any `--input` roots (1 to 256, non-overlapping). Limits: 32 MiB per file, 2 GiB in total, 100,000 entries, depth 256. They are not the dependency closure, and the JSON says `captured_inputs_are_dependency_closure=false`.
- **Authority.** `--grants` uses the candidate review grant format ([review](review.md)) and must include program entries for `forge` (the running executable) and Python. The guest is the Python extension built from Forge's `native/slop-core` crate, outside the repository and scratch, with a read grant.
- **Records and artifacts.** If `[tool.forge.test_record]` enables line records, `--store` and `--store-sha256` are required and must match the configured path; supplying them when records are off is an error. When `run_artifacts` is configured, `--artifacts DIR` is required and must match it, even for an empty selection, which starts no guest and reports `execution_skipped="no_selected_modules"`.

Exit 0 is a valid result, 1 means `--enforce` with blocking findings, 2 an argument error, 4 an admission, execution, cleanup or publication failure. Incomplete measurements are not mutation evidence.

Configuration lives in `[tool.forge.equivalence_probe]`: `waivers` (waivers file), `ledger` and `report` (backlog outputs), `run_artifacts` (raw gate summaries), `per_module_timeout` (seconds, 0.001 to 3600, default 180) and `jobs` (can only lower `--jobs`).

`make slop-gate` exits 2 unless the three variables shown are set. It runs `--live` on `SLOP_MODULES`, else all tracked modules with `SLOP_ALL_TRACKED=1`, else those changed from `SLOP_BASE` (default `origin/main`); `SLOP_INPUTS`, `SLOP_JOBS`, `SLOP_ENFORCE=--enforce`, `SLOP_ARTIFACTS` and `SLOP_GATE_ARGS` pass through.

## Equivalence backlog

`forge equivalence backlog` folds gate summaries into a ledger and a Markdown report without running the probe.

It previews by default and publishes with `--apply`. The host is the nearest ancestor of `--root` that declares `[tool.forge.test_record]`. Explicit summary files are read first, then the sorted `gate-*.json` files in `run_artifacts`. `--ledger` and `--report` override the configured paths; their parent directories must exist. `--consume-recorded` (needs `--apply`) then removes the discovered summaries that did not change during the run.

Limits: 256 summaries; 16 MiB per summary, output or previous file; 64 MiB in total; 4,096 artifact-directory entries; 64 ancestor config files of at most 1 MiB each; JSON depth 32. The report is replaced before the ledger, and the two writes are not one transaction.

`make slop-backlog` runs the legacy Python gate over `SLOP_MODULES` (default: changed against `SLOP_BASE`), writes `$(CONDUCTOR_REPORTS_DIR)/slop_sweep.json`, then runs `forge equivalence backlog --apply --consume-recorded` on it.
