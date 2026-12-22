# Harness, hooks and session state

This page covers the persistent native tool service (`forge harness`), confined terminals and command execution (including `forge task run-isolated`), the hook events run by `forge hook` and installed by `forge hooks`, and session state (`forge session`, `forge handoff`). `forge mcp` connects a project to the harness.

## Persistent harness

`forge harness` serves forge's source tools, confined PTY terminals and the task journal over a local socket. The operator grants capabilities once, in a policy file. Calls can pick a configured program, inspect source or edit an exact permitted path; they cannot add capabilities, raise limits or enable networking. It needs Landlock ABI 6+, seccomp user notifications and a systemd user manager 254+; start fails if enforcement cannot be verified, with no unconfined fallback.

```sh
forge harness preflight --policy operator.json --state-parent /short/private/path
forge harness start     --policy operator.json
forge harness catalog|grammar|stop --socket /returned/state/socket
forge harness call      --socket /returned/state/socket --request request.json
```

`start` returns a verified socket and a transient service name. State goes under the XDG state root (`llm-forge/h`) unless `--state-parent` is set; each run gets a mode-0700 directory and mode-0600 socket, and both ends check the peer UID. The socket path must fit 107 bytes, and state must be disjoint from source and from read or executable grants. `preflight` checks policy, kernel ABI, manager and resource admission without launching anything.

The policy JSON has `version` (1), `source_root`, `write_paths`, `read_only`, `programs` (name to `executable`, `fixed_arguments`, `environment`, `working_directory`), `aggregate` and `session` limits (CPU millis, MiB, processes), session and task counts, lifetimes, `replay_bytes` and `log_bytes`. Optional fields add tools: `outbound_mcp`, `test_report`, `workspace`, `memory_indexes`, `code_indexes` and `context`. Aggregate memory must cover session reservations and replay.

### Calls

One UTF-8 JSON object per line, up to 1 MiB, 64 concurrent connections. Request file: `{"method":"call","call":{"name":"terminal_spawn","arguments":{"id":"v","program":"compiler"}}}`. `call_text` with `repair:true` strips one outer Markdown fence (the only repair).

Tools, each present only when its capability exists: `code_inspect`, `code_fold`; `code_replace`, `code_diff`, `code_restore` (edits default to a dry run; `apply:true` needs the exact path capability, current hash, syntax check and Git recovery); `terminal_spawn`, `_read`, `_write`, `_resize`, `_interrupt`, `_close`, `_info`; `task_get`, `task_list`; `code_search` ([search](search.md)); `context_count`, `context_compact`, `context_recover`, `context_prompt` ([context](context.md)); `session_brief`, `workspace_recall`; `python_test_report`; the `outbound_` tool.

After a lost spawn response, reuse the same `id` and identical arguments: a live session returns its PID, different arguments are rejected, and the durable task ID prevents relaunch after replay expiry. Sessions do not resume after daemon death. Writes carry a sequence starting at one; the last 64 are idempotent, so a retry delivers nothing twice, and an expired sequence is rejected. After a timed-out partial write, send the unaccepted rest as a new sequence.

### MCP clients

Run the absolute `forge` binary as `harness stdio --socket SOCKET --source-root /absolute/project` (`--source-root` requires a matching live service). `forge mcp bind --socket SOCKET [--apply]` writes the `.mcp.json` entry; `check`, `unbind` and `rollback` verify, remove and restore it ([install](install.md)). The adapter speaks newline-delimited JSON-RPC (MCP 2026-07-28 and legacy `initialize`), allows 16 in-flight calls and returns tool failures with `isError:true`. `tools/list` names every tool in the catalog but leaves out bounds a model does not need (non-empty strings, string limits of 4,096 characters or more, the largest 64-bit integer), which makes the listing roughly 6–10% shorter in bytes; `outbound_` tools are listed unchanged. Calls are still checked against the exact catalog, and a length or range error names the bound that was not listed. Add `--full-schemas` to list the catalog unchanged; `forge mcp` then treats the entry as customized. Closing the adapter leaves terminals running; use `terminal_close`.

## Optional outbound MCP tool

An operator can add one `outbound_mcp` object to the policy. It is separate from `programs`: callers get no `terminal_spawn` access to it and cannot choose its executable or arguments. The fragment goes inside a complete policy.

```json
"outbound_mcp": {
  "public_name": "outbound_lookup",
  "executable": {"path": "/absolute/tools/server", "sha256": "<64 lowercase hex>"},
  "fixed_arguments": ["--stdio"],
  "read_only": ["/absolute/tools/server"],
  "input_schema_json": "{\"type\":\"object\",\"properties\":{\"query\":{\"type\":\"string\"}}}",
  "output_schema_json": "{\"type\":\"object\",\"properties\":{\"answer\":{\"type\":\"string\"}}}",
  "resources": {"cpu_millis": 500, "memory_mib": 128, "processes": 16},
  "max_wall_seconds": 60
}
```

- `public_name` must begin `outbound_`. The schema fields are JSON strings in forge's bounded schema profile and must structurally match the remote tool's advertised schemas.
- The executable, libraries and inputs must also be in the policy's `read_only` (or under `source_root`). Admission rejects group- or world-writable bound files and directories. A directory grant is a capability, not a content pin. `pinned_inputs` entries (`path`, `sha256`) are hash-checked at admission and around calls.
- Count its reservation in the aggregate budget. One request runs at a time; concurrent calls get "busy". Remote content authorizes nothing. The sandbox denies networking and clears credentials and environment.
- `max_wall_seconds` bounds the endpoint's lifetime. Errors or cancellation can leave a result uncertain; nothing is retried, so start a new harness to reset a failed endpoint.

## Optional Python test report

`test_report` exposes `python_test_report` ([code quality](code-quality.md)). Fields: `executable` (`path` and `sha256` of a trusted forge binary), `read_only`, `resources`, `max_wall_seconds` (1 to 20) and `max_output_bytes` (512 to 262144). It always uses the policy's `source_root`; callers choose no root, executable, arguments, environment or artifact path. It returns the CLI's advisory envelope and publishes nothing; one report runs at a time.

## Confined execution

- **Terminals.** PTY replay buffers are at most 4 MiB and reads at most 64 KiB; the buffer is not a durable log.
- **Filesystem and syscalls (Landlock, seccomp).** The only writable tree is an empty, owned, mode-0700 scratch directory; the environment is cleared with `HOME`, `TMPDIR` and `XDG_CACHE_HOME` in scratch. The filter rejects network sockets and connections, namespace and mount calls, named IPC, io_uring and kernel-management calls. Chown, timestamp and xattr changes are denied; chmod is brokered, limited to owned files in scratch.
- **Resources (cgroup v2).** Each terminal gets a child cgroup under an operator-delegated, UID-owned parent that already has CPU, memory and PID controllers. Limits are read back before launch.
- **Not covered.** Read grants may expose sensitive files, the kernel is shared (no defence against kernel bugs), and there is no GPU isolation.

### Isolated tasks

`forge task run-isolated --repo REPO --tree FULL_TREE_OID --grants GRANTS.json --artifact build/result.bin --execute -- build-tool argument` runs a command against a private snapshot of a Git tree. Without `--execute` it only previews admission. `--tree` must be a full SHA-1 tree OID; `--grants` is the operator grants file used for candidate execution ([review](review.md)). The snapshot is fully writable; `--artifact` only selects files to hash. Nothing is published into the live repository. Failure, timeout or cancellation discards the workspace (`rolled_back_by_discard`); a clean exit keeps it for review with a receipt of artifact hashes, source root, tree and grants digest.

## Hooks

`forge hook EVENT` is the entry point a host registers for agent events; it needs no interpreter. Payloads are JSON on stdin, at most 1 MiB; duplicate keys and non-objects are rejected, and empty stdin means `{}`. The verdict is printed as JSON with exit code 0; nonzero means an error such as an unknown event. `Stop`, `UserPromptSubmit`, `Notification`, `PreCompact`, `PostToolUseFailure`, `PermissionRequest` and `SubagentStart` do nothing.

```sh
forge hooks install --host /path/to/host --dry-run   # show the settings diff
forge hooks status|uninstall --host /path/to/host
forge hook PreToolUse --protocol claude --host /path/to/host   # what settings call
```

- `install` edits `HOST/.claude/settings.json` and replaces only entries whose command ends in `forge hook <Event>`; it installs the five events below, or with `--standalone` only PreToolUse and SubagentStop. Backup, takeover and removal are in [install](install.md). `--mode` writes `FORGE_MODE` into the command: `enforce` blocks, `warn` advises (see the table below).
- `--protocol claude|codex` picks the output shape. Neither shape passes on a bare allow: passing the guards is not permission to run, so the client's own permission prompt still applies. An allow is kept only with an input rewrite, which is how a routed Agent dispatch gets its model. Codex also turns `ask` into `deny`. `--host ROOT` (alias `--project-dir`) changes into the host and sets `PROJECT_DIR`, `CLAUDE_PROJECT_DIR` and `REPO_ROOT`.
- Every matching guard runs. Shell tool names (`bash`, `shell`, `exec_command`, `shell_command`, `run_shell_command`, `run_terminal_command`) become `Bash`; `cmd` is accepted for `command`. A malformed PreToolUse payload is denied.

### PreToolUse: what each guard does

The table says what each guard does in `enforce` mode. With `FORGE_MODE=warn` a denial becomes a note in `additionalContext`, shown once per kind and session, and the call goes ahead. Four things in the command guard block in both modes: force push, `git reset --hard`, `git clean` and recursive deletes outside the project. A malformed payload is refused in both modes.

| Guard | Applies to | Effect |
|---|---|---|
| Subagent cap | calls inside a subagent | Denies once the subagent's billed tokens exceed its class cap; warns at 80%. Allows if the check takes over 200 ms. `FORGE_MODE=warn` turns the deny into a warning; `FORGE_CAP_DISABLE=1` skips it ([routing](routing.md)). |
| Command guard | Bash | Denies, at command position (after unwrapping `env`, `sudo`, `nohup`, `time`, `VAR=x`; `bash -c` bodies rechecked): `git push --force`/`-f` (not `--force-with-lease`), `git reset --hard`, forced `git clean`, `rm -r` of `/`, `~/`, `../` or absolute paths, raw `pip install` (use `uv pip install`). |
| Exploration bounds | Bash | Denies `rg`/`grep` that hides failures (`\|\| true`, stderr discarded), unbounded multi-file output, and exploration over 80 lines. |
| Impact warning | Bash | Never blocks. For `rm -rf`, `find -delete`, `git clean` and `sqlite3` DELETE/DROP/UPDATE/TRUNCATE, adds a file count, size or row estimate for the agent to show the user. |
| Claim and graph gate | Bash writes, Edit, Write, NotebookEdit, `code_replace`, `code_diff`, `code_restore` | Denies a write until the session has called a graph or code-search tool (`code_inspect`, `code_fold`, `code_search`, code-review-graph MCP) and a live claim held by the caller covers the path or a parent directory; the reason names `forge claim create`. Fails closed on interpreter writes with unresolvable targets or unreadable claim stores, and denies writes into a sibling worktree unless `CRG_GATE_ENFORCE_WORKTREES=0`. Graph tool calls wait up to 3 s for a pending refresh. State: `CRG_GATE_STATE_DIR`. |
| `.current_work.md` guard | Bash, edit tools | Denies file tools naming `.current_work.md` and shell commands reading it, pointing to `forge session append`. Denies shell commands calling a local chat model (`ollama run`, local chat endpoints) unless `LOCAL_AI_TASK` is a clerical class (notes, summary, organization, compaction). Creating a test file adds a mutation-evidence reminder ([mutation](mutation.md)). |
| Whole-file read | Read | Denies a Read without `offset` or `limit` of a code file (`py rs c cc cpp h hpp ts js sh`) of 400+ lines; the reason points to symbol tools or a ranged Read. |
| Refresh report, routing | every tool; Agent | Adds context once if a graph refresh failed; for Agent calls adds the routing verdict ([routing](routing.md)). |

### PostToolUse: what each handler does

PostToolUse never blocks a tool that already ran; errors are reported only. These handlers need the full install: `--standalone` installs no PostToolUse hook, so nothing is trimmed.

| Handler | Applies to | Effect |
|---|---|---|
| Bash output bound | Bash | Trims each of `stdout`, `stderr` and `output` that is over `BASH_QUIET_LIMIT_BYTES` (default 8000; 0 turns it off). It keeps the first 60 and last 30 lines if they fit, otherwise half the limit from the start and a quarter from the end, with a marker between. The full text is saved to `BASH_QUIET_SAVE_DIR` (default private state) and the marker gives its path. |
| Tool output bound | Read, Grep, `mcp__*` | Over `TOOL_OUTPUT_QUIET_BYTES` (default 16000; 0 turns it off). Grep and MCP results are trimmed and saved like Bash. A Read keeps whole lines from its start and names the next line to read (`Read(offset=N)`); it has no tail and no saved copy. |
| Read budget | Read | Counts about 4 characters per token per session; each `READ_BUDGET_STEP_TOKENS` (default 30,000) adds one line pointing to graph tools. |
| Edit audit | Edit, Write | Formats the file and adds advisory context for oversized files and functions, commented-out code and silent fallbacks. Skipped for native `code_*` edits. |
| Graph refresh and journal | edit tools; Bash that rewrites the git tree | Queues a background graph refresh, mirrors memory edits into the note vault, logs for the journal, and records context telemetry. |

### Session and subagent events

**SessionStart** adds context: it initializes the graph gate, consumes refresh notices, refreshes the preamble, activates a staged handoff, and appends host extension output.

- A2A identity comes from `A2A_AGENT_NAME` or `.agents/a2a/default_identity`. With none, mailbox startup is skipped; a malformed identity is reported and cannot activate another's handoff.
- `forge mailbox start --identity NAME` starts a receiver if needed, retries up to eight queued messages and returns a preview (at most eight messages, 1,200 characters in all). It never acknowledges messages or injects bodies; a receiver it starts expires after 24 hours by default. See [messaging](messaging.md).
- Host extension: `.claude/hooks/project/session-start` (or `session-start.sh`; `PROJECT_HOOK_DIR` selects another directory) gets the original stdin. Its stdout is appended as text (16 KiB at most); a failure gives a visible diagnostic. It cannot replace the hook JSON or weaken a verdict.

**SessionEnd** runs the ledger rollup (2 s; `FORGE_LEDGER_DISABLE=1` skips it), then the journal (3 s). Failures never block shutdown. **SubagentStop** runs bounded task and ledger completion silently ([ledger](ledger.md)).

## Session state

`forge session journal --host REPO` reads a SessionEnd payload on stdin and writes the day's note. PostToolUse accumulates rows in `FORGE_JOURNAL_DIR` (default `/tmp/claude-session-journal`), which must be owned and private. The note goes under `OBSIDIAN_VAULT_ROOT/claude`. A failure keeps the accumulator for retry.

- `forge session state --host REPO` writes `conductor/active_state.json` (standing mandates, top `.current_work.md` headings, active claims); `--dump` prints it.
- `forge session preamble --host REPO` refreshes state and prints the session inject as hook JSON, or the bare body with `--text`. `--a2a-name` and `--a2a-summary` override `A2A_AGENT_NAME` and `A2A_SUMMARY`.
- `forge session append --host REPO --owner NAME --title T --body B` adds one bounded entry (12 lines at most) and refreshes state; use it instead of editing `.current_work.md`.
- `forge session close --host REPO --owner NAME [--claim-id ID ... | --all-owner-claims]` retires a session, releases the named claims and refreshes native memory unless `--no-memory-index`.

### Briefs

`forge session brief` composes task context in one process. It starts no model, receiver or network request and writes no state.

Example: `forge session brief --host /path/to/host --task 'compiler diagnostics' --paths src/compiler --identity NAME --json`.

It reads policy, up to four active headings, live claims overlapping `--paths`, an existing mailbox's unread snapshot and up to three lexical task-note matches (database from `conductor.notes_db` or `CONDUCTOR_NOTES_DB`). Invalid inputs fail before any output.

- `--max-chars` defaults to 3,500 (1,024 to 16,384). The task, mandate IDs and every overlapping claim are always kept; if they do not fit, narrow the paths or raise the budget. Other items are whole or omitted, flagged by `omitted_items`. JSON is schema 1 with authority `non-authoritative-session-brief`: it authorizes nothing.
- Semantic recall is explicit: `--memory-index` (schema-3 JSONL; snapshot `INDEX.sidecar` or `--memory-sidecar`) and `--cards-index` (schema-2 JSON) share one offline vector in `--query`, a file with `schema_version` 1, `task_sha256`, `embedding_fingerprint` and `vector` (1 to 8,192 finite values). Each returns at most three previews. A missing, stale or corrupt snapshot fails; a brief never builds one ([search](search.md)).
- In the harness, `session_brief` takes `task`, optional `paths` and `max_chars`; root and mailbox identity come from the policy's `workspace` object. `workspace_recall` takes an index name from `memory_indexes`, `task`, the query object and `limit` 1 to 64.

### Handoff

`forge handoff` carries work to the next session in a checksummed JSON envelope. Activation revalidates mandates, headings and claims and fails visibly if they changed.

```sh
forge handoff --host /path/to/host stage --identity NAME --task "Next step" --context-file notes.txt
forge handoff --host /path/to/host hook  --identity NAME   # SessionStart JSON; injects once
forge handoff prepare --task T --output env.json && forge handoff activate --input env.json
```

- `stage` writes `.agents/handoff/NAME/pending.json`. `hook` activates it at most once; an activation error becomes visible context and keeps the file. SessionStart calls `hook`.
- Without `--context` or `--context-file`, context is the operational brief (task, paths, native state); nothing is searched. Identity falls back from `--identity` to `A2A_AGENT_NAME`, `.agents/a2a/default_identity`, then `claude`.
- Limits: envelope 1 MiB, task 500 characters, context 3,500, 128 relative paths, 64 scalar runtime fields; context is redacted and clipped. For exact long-context recovery see [context](context.md).
- A handoff changes no claim and grants no approval. The checksum detects corruption, not tampering by the same user.
