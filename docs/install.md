# Installing and configuring llm-forge

From a clone to a working setup in a host project (the repository your agent works in): building the `forge` binary, `forge project` (host manifest), `forge providers` and `forge hooks` (client hooks), `forge mcp` (optional MCP connection), `forge doctor`, `forge worktree-runtime`, the Make targets a host can include, and removal.

## What needs what

| Requirement | Applies to |
|---|---|
| Linux | The documented target. The harness and several safety checks use Linux kernel features (file locks, `O_NOFOLLOW`, atomic exchange). Other systems are untested. |
| Rust 1.98.0 and a C compiler and linker | Building from source. `rust-toolchain.toml` pins it. SQLite is bundled; no Python, Node or Electron is needed to build or run `forge`. |
| systemd | Only the harness ([harness](harness.md)), which serves the graph tools the edit gate needs, and the `forge sweep` timer ([git-workflow](git-workflow.md)). Unsupported isolation fails rather than running unconfined. |
| A GPU | Never required. `make` masks GPUs (`CUDA_VISIBLE_DEVICES` empty) for builds and tests. |
| A local model or embedding server | Never required to install. Optional vector search and clerk helpers need a separately configured service ([search](search.md)). `forge workspace-runtime` live probes (`--run-launchers`, `--run-embedding`, `--run-clerk`) are opt-in; the clerk probe needs an NVIDIA GPU and `nvidia-smi`. |
| Python and `uv` | Only some `conductor.mk` targets (below), not `forge` itself. |

Installing the binary installs no coding client or model and changes nothing for an agent until hooks, MCP or CLI use are set up.

## Build and install

```sh
git clone <this repository> && cd llm-forge
make install                                  # target/install/bin/forge
export PATH="$PWD/target/install/bin:$PATH"
forge --version
```

`make install` runs `cargo +1.98.0 install --path native/forge-cli --locked` with two Cargo jobs by default (`CARGO_BUILD_JOBS`). `INSTALL_ROOT` (default `target/install` in the checkout) sets the prefix, so nothing outside the checkout is touched by default. `CARGO_TARGET_DIR` sets the build directory.

Hook commands pin the binary's absolute path, so install it somewhere stable and re-run `forge providers install` if it moves.

Contributor checks are in [local-checks](local-checks.md).

## Configure a host project

`forge project`, `providers` and `mcp` commands are read-only plans until you add `--apply`.

```sh
forge project --host /path/to/host init            # plan
forge project --host /path/to/host init --apply    # write forge.toml
forge project --host /path/to/host show            # selected manifest, keys, resolved paths
forge project --host /path/to/host path notes-db   # one resolved path, for scripts
forge project --host /path/to/host rollback --apply
```

`init` creates `forge.toml` at the host root; an existing one is validated and kept byte for byte. It copies an existing `[tool.conductor]` table from `pyproject.toml` or writes an empty one. Without `forge.toml` that `pyproject.toml` table is read instead; the two are never merged. A malformed manifest is an error.

```toml
schema_version = 1

[conductor]
integration_branch = "main"
notes_root = "docs"

[conductor.session]
preamble = ["Use the host's documented build and test commands."]
standing_mandates = ["Preserve unrelated working-tree changes."]
```

Path keys (valid for `forge project path`) with defaults. Each can be overridden per call by `CONDUCTOR_` plus the upper-cased key (`CONDUCTOR_NOTES_ROOT`), except `radon_complexity_baseline`, which uses `CONDUCTOR_RADON_BASELINE`.

| Key | Default |
|---|---|
| `candidate_policy` | `conductor/candidate_policy.toml` |
| `mutation_registry` | `conductor/mutation_campaigns/registry.json` |
| `package_root` | `conductor` |
| `mutation_receipt_root` | `research/reports/mutation_testing` |
| `notes_root` | `research/notes` |
| `notes_db` | `research/notes.db` |
| `guardrail_allowlist` | `conductor/guardrail_allowlist.json` |
| `memory_sources` | `conductor/memory_sources.toml` |
| `crate_roster` | `tooling/native/crates.toml` |
| `native_root` | `tooling/native` |
| `radon_complexity_baseline` | `conductor/radon_complexity_baseline.json` |

Other keys: `integration_branch` (default `main`, override `CONDUCTOR_INTEGRATION_BRANCH`), and `retired_integration_branches` and `worktree_patterns` (arrays of nonempty strings). Three path lists narrow checks that otherwise cover the whole project: `complexity_paths` (`forge complexity`, default every top-level entry with tracked Python), `duplicate_body_paths` (`conductor.check_duplicate_function_bodies`, default every tracked file) and `gpu_reserved_paths` (claims that can hold the GPU, default any claim whose text mentions GPU work; `[]` means none). The defaults in the table assume a `conductor/`, `research/` and `tooling/` layout; set the ones your host uses. Paths must be nonempty, repository-relative and free of `..`.

Rules to know:

- The manifest must be a regular file of strict UTF-8 TOML, at most 64 KiB, without duplicate keys; a symlink, directory or FIFO is rejected.
- `[conductor.session]` is optional; when present it must contain exactly `preamble` and `standing_mandates`, both arrays of nonempty strings. It is context text injected at session start. It grants no approval or execution authority.
- Apply requires a host directory you own and input files not writable by others. New manifests are mode 0600. `.forge-project.lock` serializes writers and `forge.toml.forge-native.bak.json` records the before and after bytes. `rollback` restores the previous manifest (or its absence) and refuses if you edited it since. `show` never prints session text.

## Provider hooks

```sh
forge providers --host /path/to/host --provider claude install --mode warn            # plan
forge providers --host /path/to/host --provider claude install --mode warn --apply
forge providers --host /path/to/host --provider claude check --mode warn
forge providers --host /path/to/host --provider claude uninstall --apply
forge providers --host /path/to/host --provider claude rollback --apply
```

| Provider | File edited under the host | What is installed |
|---|---|---|
| `claude` (default) | `.claude/settings.json` | Five native guard and lifecycle events |
| `codex` | `.codex/hooks.json` | Five events with Codex output projection |
| `qwen` | `.qwen/settings.json` | Bounded mailbox SessionStart only |
| `grok` | `.grok/hooks/workspace.json` | Bounded mailbox on the first UserPromptSubmit of a session |

Qwen and Grok get no tool guards. A passing `check` does not prove a live client implements every configured event.

**Warn or enforce.** `warn`, the default, advises: a guard that would block adds one note per kind and session, and the call goes ahead. It still blocks four shell commands whose damage cannot be undone: force push, `git reset --hard`, `git clean` and recursive deletes outside the project. Use `--mode enforce` when several agents share a checkout and every edit must be claimed ([details](routing.md#forge_modewarn-default-enforce)). In neither mode does Forge approve a command for you: one that passes the guards still meets the client's own permission prompt.

**Before the first edit, in `enforce` mode.** With `claude` or `codex` hooks, every Edit, Write, NotebookEdit, `mcp__forge__code_replace`, `code_diff`, `code_restore` and shell write is denied until both hold:

1. The session has called `mcp__forge__code_inspect`, `code_fold` or `code_search` (bind a harness, below) or any `code-review-graph` MCP tool.
2. The editing owner holds a live claim on the path or a parent directory, made in a Git checkout with `forge claim create --justification TEXT PATH...`. The owner is `GOVERNANCE_OWNER` from the client's environment, else the worktree directory or branch name; a vendor name such as `claude` never owns a claim, so on a detached HEAD export `GOVERNANCE_OWNER` before starting the client. Outside Git every edit is denied.

In `warn` mode the same two conditions produce a note instead of a denial. A default claim lasts at most 60 minutes ([messaging](messaging.md)); guards are in [harness](harness.md).

- Mode defaults to `warn`; `enforce` must be chosen explicitly. Use the same `--mode`, `--identity` and `--binary` for `install` and `check`.
- `--binary` must be a native ELF executable named `forge` whose version probe matches. Default is the running binary. `check` runs a version probe bounded to 2 seconds and 4 KiB and never starts messaging.
- `--identity` binds a mailbox identity (`A2A_AGENT_NAME`); otherwise the environment or host default applies. Install registers no identity and never infers one from the provider name.
- Aggregate SessionStart has a 20 s client timeout; Qwen's and Grok's mailbox timeouts are 15 s.
- Unrecognized commands, other providers' entries, unrelated events and top-level settings are kept. `uninstall` removes only recognized native commands.

Configuration integrity applies to `providers`, `mcp` and `project` alike: the host and config parents must be owned, non-symlink directories without group or other write; existing files must be owned, regular, singly linked and not writable by others. Provider and MCP files are strict JSON without duplicate keys, at most 1 MiB (`forge.toml` rules are above). Malformed files are errors; new files are private. An applied change takes a lock, rechecks the planned bytes, writes `<config>.forge-native.bak.json`, then publishes by fsynced rename. `rollback` restores only if the file still matches a recorded state, so later edits fail closed; there is no redo.

### Mailbox startup hook

The Qwen and Grok hooks run `forge mailbox --host /path/to/host startup-hook --provider grok`, which prints an unread preview without acknowledging anything, at most once per session (a crash can lose it, never duplicate it). Identity comes from `--identity`, then `A2A_AGENT_NAME`, then `.agents/a2a/default_identity`; none is an error. See [messaging](messaging.md).

### Older Claude-only interface

```sh
forge hooks install --host /path/to/host --mode warn --dry-run
forge hooks status --host /path/to/host
forge hooks uninstall --host /path/to/host --dry-run
```

`forge hooks install` and `uninstall` write at once; `--dry-run` prints the diff. Before its first write, install copies an existing `.claude/settings.json` to `.claude/settings.pre-forge.bak.json` and never overwrites that copy; `uninstall` leaves it in place. The default installs all five events and is the one to use. `--standalone` installs only PreToolUse and SubagentStop, so long tool output is not trimmed; the edit gate above applies either way. Prefer `forge providers`.

## Optional MCP connection

Needed for the harness tools, including the graph call that unlocks edits. Start a harness first ([harness](harness.md)); it returns a socket path. Then:

```sh
forge mcp --host /path/to/host bind --socket /returned/state/socket           # plan
forge mcp --host /path/to/host bind --socket /returned/state/socket --apply
forge mcp --host /path/to/host check --socket /returned/state/socket
forge mcp --host /path/to/host unbind --apply
forge mcp --host /path/to/host rollback --apply
```

`bind` writes a `forge` server entry into the host's `.mcp.json` (Claude Code's project format), keeping unrelated servers. The entry runs the absolute path of the current `forge` with `harness stdio --socket <socket> --source-root /path/to/host`. Other clients (Codex uses TOML `[mcp_servers.forge]`) take that command and arguments from the plan's `desired_server`; Forge edits neither their configuration nor approvals.

- `bind` requires an owned, private Unix socket in a private parent, same-UID peer credentials, and a service whose source root equals the host. Probes share a 3-second deadline. A protocol mismatch, stopping service, malformed tool schema or changed socket blocks publication; apply probes again under the lock. Paths containing `${` are rejected.
- The proof is a live local binding, not process attestation. Setup starts nothing and adds no capability. After restarting the service, bind its new socket; an old binding fails rather than launching a replacement.
- A custom entry named `forge` is a conflict, never overwritten.
- Lock `.forge-mcp.lock`; backup `.mcp.json.forge-native.bak.json`; new `.mcp.json` is mode 0600.
- `code_replace`, `code_diff` and `code_restore` are gated like edits, previews included.
- Tool exposure and client approval are separate: a client can discover tools and refuse every call under its approval policy while exiting 0. Check real tool results.

`make crg-check MCP_SOCKET=...` (alias `crg-probe`) runs `forge mcp check`.

## Check the result

```sh
forge doctor --host /path/to/host          # one line per check
forge doctor --host /path/to/host --json   # {"checks":[{"name","status","detail"}],"ok":bool}
```

`doctor` checks the Claude install only: forge entries in `.claude/settings.json`; each referenced `binary` exists, is executable and matches the version; the `ledger` root (`LEDGER_ROOT` or its default) is writable, using a probe file it creates and deletes; the `telemetry` log, its lock and its rotated copies are ones the hooks will write to (read only, nothing is recorded); the embedded routing `policy` loads; and a live bounded hook roundtrip with the ledger disabled. Status per check is `PASS`, `FAIL` or `SKIP`. Exit code is 0 when no check fails and 1 otherwise. For other providers use `forge providers --provider NAME check` with the install options. `forge mcp check` covers the MCP entry.

Failures: `no forge hook entries` means hooks were never installed; a binary that `does not exist` or is `not executable` moved since install, so reinstall hooks; a `ledger` failure means the root is not writable, so set `LEDGER_ROOT`; a `telemetry` failure names the file the hooks refuse and the command that fixes it.

## Relocate a virtualenv's launchers

```sh
forge worktree-runtime /path/to/source/.venv /path/to/guest/.venv [--json]
```

For a second checkout or worktree with its own virtualenv, this rewrites console-script shebangs in the destination `bin` that name the source virtualenv's Python. Both virtualenvs must already exist; it creates and installs nothing and never runs an interpreter. It is not needed to install Forge.

- A script is rewritten only if it is a regular file at the same name in both `bin` directories and its whole first line exactly names a source interpreter (`python`, `python3`, `python3.N`). Anything else (shebang arguments, other paths, binaries, symlinks, missing destinations) is left alone.
- A rewritten script gets a new inode with its permissions kept; bytes after the first line are preserved, and a CRLF first line becomes LF. The new interpreter path is not checked to be runnable.
- Source and destination must be distinct and symlinks are never followed. It takes non-blocking `flock`s on both `bin` directories and reports busy rather than waiting. It is a sequence of per-file replacements, not a transaction; on error the report lists completed paths. Inspect any leftover staging file before deleting it.
- Limits: 100,000 source entries, 256 path components, 64 MiB per matching script, 2 GiB cumulative.
- Output: text `relocated N Python console script(s)`. With `--json`: `schema_version` (1), `interface` (`forge.worktree-runtime`), `outcome` (`relocated`), `relocated_count`, and `relocated`, a list of objects with `path` (null for non-UTF-8 names) and `path_bytes`. Exit 0 on completion, 2 on errors and bad arguments.

## Make targets for a host project

A host includes `conductor.mk` (not the root `Makefile`) from its own Makefile and overrides variables rather than editing recipes:

```make
FORGE := /path/to/forge
CONDUCTOR_HOST_ROOT := $(CURDIR)
include /path/to/llm-forge/conductor.mk
```

`make help` in this checkout lists every target with its `##` description. Variables a host sets:

| Variable | Default |
|---|---|
| `FORGE` | `forge` (on `PATH`) |
| `CONDUCTOR_HOST_ROOT` | `$(CURDIR)` |
| `CONDUCTOR_PACKAGE_ROOT` | `src/conductor` |
| `CONDUCTOR_CANDIDATE_POLICY` | `candidate_policy.toml` |
| `CONDUCTOR_MUTATION_REGISTRY` | `campaigns/registry.json` |
| `CONDUCTOR_REVIEW_GRANTS` | none; required by review targets, must be an operator-owned grants file |
| `UV`, `PYTHON` | `env -u VIRTUAL_ENV uv`, `$(UV) run python` |

Targets that need only the native `forge` binary: `governance-check`, `governance-audit`, `governance-preflight`, `governance-fix` ([review](review.md)); `governance-claim`, `governance-release-claim`, `governance-claims`, `governance-claims-json`, `governance-commit`, `governance-close-session`; `slop-gate`, `mutation-patch-audit`, `mutation-patch-audit-record` ([mutation](mutation.md)); `complexity-report`, `complexity-check`, `complexity-refresh-baseline` ([code-quality](code-quality.md)); `ledger-rollup`, `ledger-report`, `route-report`, `cost-budget-audit`, `cost-budget-record` ([ledger](ledger.md), [routing](routing.md)); `workspace-hygiene`, `branch-policy`, `branch-policy-status`, `branch-policy-audit`, `checkout-sync` ([git-workflow](git-workflow.md)); `dead-tests`, `test-graph`; `crg-check`, `crg-probe` (need `MCP_SOCKET`).

Targets that run `$(PYTHON) -m conductor.<module>` need the Python `conductor` package installed in the `uv` environment and, for the duplicate detectors, external tools (jscpd, PMD, pylint or NiCad) on `PATH`: `slop-backlog`, `slop-imports`, `slop-probe`, `dupes*`, `mutation-retention`, `mutation-reap`, `ci-history`, `graph-seed-worktree`, `worktree-reap`, `codex-journal`, `notebooklm-*`.

Targets with required variables exit 2 with a message when they are unset (`CONDUCTOR_REVIEW_GRANTS`, `MCP_SOCKET`, `CLAIM_PATHS` and `CLAIM_JUSTIFICATION`; for `slop-gate` `SLOP_GRANTS`, `SLOP_GUEST_PATH`, `SLOP_GUEST_SHA256`; for the `mutation-patch-audit` targets the pinned `CONDUCTOR_MUTATION_GIT*` and `CONDUCTOR_MUTATION_RUNNER*` paths and SHA-256 values). `cost-budget-record` re-records the baseline; run it only after an accepted change. `worktree-reap` and `mutation-reap` only preview unless `REAP_ARGS=--apply` or `MUTATION_REAP_APPLY=1` is given.

## Remove it

Do these per host, in this order:

```sh
forge mcp --host /path/to/host unbind --apply
forge providers --host /path/to/host --provider claude uninstall --apply   # repeat per provider
forge hooks uninstall --host /path/to/host        # only if you used the older interface
forge project --host /path/to/host rollback --apply   # only if you want forge.toml gone
```

Each removes only entries it recognizes. `unbind` leaves a running harness service alone; stop it separately. Then you may delete: `.forge-project.lock`, `.forge-mcp.lock`, `.forge-provider.lock` beside each provider's config file, the `*.forge-native.bak.json` backups and `.claude/settings.pre-forge.bak.json`. `rollback` refuses after later edits; use `uninstall`. Finally delete the installed binary (`$INSTALL_ROOT/bin/forge`) and, if you installed a `forge sweep` timer, remove that systemd unit.
