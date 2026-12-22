# Messaging and coordination

How several agents share one repository without stepping on each other: `forge mailbox` (durable local messages), `forge task` (durable tasks with leases, retries and receipts), `forge claim` (path ownership), `forge status` (health across them) and `forge clerk` (local clerical summaries).

None of these starts an AI agent. A message, assignment or claim is coordination data, never approval for a gate, commit or command.

## Keeping messages cheap

Every message read costs context, so send a pointer (a few lines plus a file path or task ID), not a document.

- Bodies may reach 262144 bytes.
- `inbox` and `watch` show previews. Defaults: 8 messages, 140 characters each, 1200 in total. `watch` accepts 1-8, 32-320 and 256-10000. A batch that cannot fit fails without consuming messages.
- Read a body only when the preview is not enough, with `show` (limit 1 MiB, `--max-bytes` up to 16 MiB; larger records are refused, not truncated).
- Previews carry no source code.

## Mailbox

Agents are identities in a per-host registry, `<host>/.agents/a2a/agents.json`, each with a store `<identity>/store.sqlite`. Endpoints bind to loopback, registry tokens guard writes to a recipient, and sender names are cooperative metadata within one local trust domain.

Each agent needs a name and a free loopback port. Forge has no built-in names or ports: the first `init` for a name must pass `--port`, and a registered name keeps its port.

```sh
forge mailbox --host /path/to/host init --name reviewer --port 18101
forge mailbox --host /path/to/host init --name builder  --port 18102
```

An agent's own name comes from `--identity`/`--as-name`, then the `A2A_AGENT_NAME` environment variable, then the file `<host>/.agents/a2a/default_identity`. `--state-dir` selects another existing registry.

```sh
forge mailbox --host /path/to/host send --from-name builder --to reviewer --body 'Patch ready: notes/patch.md'
forge mailbox --host /path/to/host inbox --as-name reviewer --unread --json
forge mailbox --host /path/to/host show  --as-name reviewer MESSAGE_ID
forge mailbox --host /path/to/host read  --as-name reviewer MESSAGE_ID
forge mailbox --host /path/to/host resolve --as-name reviewer MESSAGE_ID
```

- `inbox` prints bounded JSON summaries (`bounded-a2a-inbox` schema) and marks nothing read.
- `read` atomically acknowledges; repeating returns the original acknowledgment. `resolve` needs a prior `read`.
- `hold --reason TEXT` (1-240 characters) or `--clear` pins a message against retention. `history` lists outbound delivery events without bodies.
- Inspection never creates or migrates a store; missing or corrupt stores are errors. `read`, `resolve` and `hold` touch only the inbound record.

### Delivery and retry

`send` records the message, then makes one bounded attempt. `enqueue` only records it. `flush` retries queued messages.

- If the peer is unreachable the message stays queued; `--no-queue` makes `send` fail instead.
- `--data-file` takes a JSON object of a supported A2A data kind (at most 1 MiB). `coordination-v2` payloads are validated first, and the recipient's Agent Card must advertise the protocol; there is no downgrade.
- `--idempotency-key KEY` (1-256 bytes, per sender and recipient) makes an identical send reuse its message ID; different content under the key fails.
- HTTP 408, 429 and 5xx stay queued: backoff from 250 ms to 60 s with jitter, honoring `Retry-After` up to an hour. Authentication, invalid payload and acknowledgment mismatch are terminal.
- Order per recipient is kept. Delivery is at least once on the wire, stored once by message ID.

`flush` takes `--as-name`, `--to`, `--max-messages` (default 100, at most 1000) and `--defer-busy`. Exit 3 means matching messages remain or, with `--defer-busy`, the sender lock was busy. Exit 2 is failure.

### Supervise, serve, watch

```sh
forge mailbox --host /path/to/host supervise --as-name builder --duration 300 --serve
forge mailbox --host /path/to/host watch --as-name reviewer --once --json
```

- `supervise` retries delivery in the foreground for `--duration` 1-3600 s (default 300). It needs Linux. `--serve` owns a receiver only if none is running: a healthy endpoint is reused and never stopped, a foreign process on the port is reported and never displaced, and crashes get `--max-restarts` (default 3). SIGINT/SIGTERM exit 130. `<identity>/supervisor.json` records its state; `completed` means time elapsed, not that everything was delivered, so check `history`.
- `serve` runs one identity's endpoint. `start --identity NAME` ensures a receiver, retries its queue and prints a bounded preview; receivers it starts expire after 86400 s.
- `startup-hook --provider claude|codex|qwen|grok` is session-start hook output, installed by hook setup.
- `watch` runs in the foreground for `--duration` (default 300) or one batch with `--once`, using inotify and a timer (`--interval` 5-3600, default 120). It starts no receiver or model. By default it marks IDs presented, which is not read; `--replay-unread` re-presents unread ones. A crash can repeat a batch, so deduplicate by message ID.
- `peers` probes identities; `reap` removes one after `--consecutive-failures` (default 3) failed probes; `fleet --as-name NAME` is a read-only report.
- `retention` previews resolved messages eligible for tombstoning (`--grace-hours` 48, `--limit` 100). `--apply` needs exactly one `--store` equal to `--as-name`. Held messages are not eligible.

## Tasks

`forge task` is a SQLite task lifecycle, independent of any model or harness. State is in `<host>/.agents/forge/tasks.sqlite3`; logs and receipts in `.agents/forge/runs/ID/ATTEMPT/`. Creating or inspecting a task never runs a command.

```sh
forge task create --host /path/to/host --id checks --title "Run focused checks" \
  --owner agent-a --max-attempts 2 -- cargo test --locked
forge task run --host /path/to/host checks --owner agent-a --timeout-seconds 60
forge task show --host /path/to/host checks
```

States: `queued`, `assigned`, `running`, `succeeded`, `failed`, `cancelled`. `--owner` makes a task `assigned`; otherwise use `assign`. The command after `--` is literal argv, no shell. `--depends-on ID` (repeatable) waits for success. Each start takes a lease and consumes one of `--max-attempts` (default 3); stale owners or attempts cannot heartbeat or finish a newer attempt. `--claim`, `--session`, `--message` link existing evidence; a linked claim must be active for the owner, and the task never creates or widens it.

`run` renews its own lease (`--lease-seconds`, default 30), enforces `--timeout-seconds` (default 300, children included) and keeps `--log-bytes` (default 1048576) per stream. Nonzero exit, timeout, interruption or lost lease fails the attempt. The receipt (schema 2) path and SHA-256 are journaled. Linux 5.4+. The child's process group is stopped on timeout, cancel or SIGINT/SIGTERM. This is not a sandbox: a deliberately detached descendant can escape.

Resource limits are opt-in; without them nothing is capped.

| Flag | Effect |
|---|---|
| `--cpus N` | CPU quota for the process tree (min 0.01). |
| `--memory-mib N` | Memory cap, swap disabled for that scope. |
| `--max-load N` | Refuse to start above this one-minute load. |
| `--gpu ID` | Expose one NVIDIA GPU (index or UUID); default is CPU-only. |
| `--vram-mib N` | Require this much free VRAM at start; no reservation or cap. |

`--cpus` and `--memory-mib` need a systemd user manager and delegated cgroup v2, else Forge refuses. `forge task resources` previews admission.

External workers use the same lease protocol:

```sh
forge task start work --owner agent-a --lease-seconds 60      # prints the attempt number
forge task heartbeat work --owner agent-a --attempt 1
forge task finish work --owner agent-a --attempt 1 --receipt results/checks.json
forge task fail work --owner agent-a --attempt 1 --reason "checks failed"
```

`finish --receipt` binds the file's bytes without judging its verdict. `retry --owner NAME` requeues a failed task or expired lease, refusing active leases, finished tasks and spent budgets. `run --resume` does the same and reruns the argv from the start, so commands must tolerate repetition: no checkpoints, no exactly-once. `cancel` stops a supervised command at its next lease check. `run-isolated` previews (omit `--execute`) or runs a command on an immutable Git tree under operator `--grants` JSON, leaving the journal untouched.

## Claims

A claim says an owner is editing named paths. Claims live in `governance/` under the common Git directory, shared by linked worktrees. With `claude` or `codex` hooks, every edit needs one ([install](install.md)).

```sh
forge claim create --repo /path/to/host --justification "Fix the parser" src/parser.rs
forge claim list --repo /path/to/host --compact --paths
forge claim touch --repo /path/to/host --owner lane-a CLAIM_ID
forge claim release --repo /path/to/host --owner lane-a CLAIM_ID
```

- Paths are repository-relative files or directories (a directory covers everything under it). Traversal, globs, the root, `.github`, any whole top-level folder and overlap with an active claim are refused. `--owner` defaults to `GOVERNANCE_OWNER`, else the worktree or branch name, and must match it; a vendor name is refused.
- Defaults: `--expected-minutes 45`, `--max-minutes 60`; need `0 < expected <= maximum <= 120`. A claim ends at its maximum, after 45 idle minutes, or after 10 once past its expected time. Allowed hooked writes and `touch` refresh activity (at most once a minute), never the maximum.
- `list` prints JSON with a digest (activity timestamps excluded); `--compact` is one line per claim; `--path` filters by overlap.
- Changes take `governance/commit-review.lock` (CLI waits up to 30 s; the write hook 200 ms, then refuses the write). Symlinked, hard-linked, group- or other-writable lock files are refused. Claim and activity files are updated separately, not atomically.

## Status

```sh
forge status --host /path/to/host --json --check --verify-receipts
```

Read-only: tasks, active claims, hook configuration, mailbox delivery counts, supervisor state and linked ledger totals (see [ledger](ledger.md)). It starts nothing, marks nothing read, creates no database and omits bodies. `--limit` (default 100) bounds output; JSON has total counts and a truncation flag.

Warnings: expired leases, inactive linked claims, changed receipts, pending messages with no live supervisor. Broken state is an error, never a clean zero. Exit is nonzero for errors; `--check` also fails on warnings. `--verify-receipts` hashes receipts; otherwise only existence is checked. Hook configuration is reported unverified (see [install](install.md)). Ledger totals are session-level, not per-task cost.

## Clerk

`forge clerk` makes a bounded summary of explicit files with a local model. It never reviews, approves or writes source. Drafts are for human review.

```sh
forge clerk --host /path/to/host inventory notes/a.md
LOCAL_AI_TASK=summary forge clerk --host /path/to/host draft notes/a.md --output summary.md
forge clerk --host /path/to/host validate research/tmp/local_clerk/summary.md
```

- `inventory` and `validate` never contact a model.
- `draft` needs `LOCAL_AI_TASK` = `notes`, `summary`, `organization` or `compaction`, and talks to Ollama at `OLLAMA_HOST` (default `http://127.0.0.1:11434`), loopback only, no credentials, redirects or proxies. Only `qwen3.5:9b` is admitted.
- `--output` writes under `research/tmp/local_clerk/`, never replacing a file; otherwise stdout.
- Sources must be under the host or a root in `CONDUCTOR_CLERK_ROOTS` (colon-separated; replaces the default extra roots `~/.claude/tasks`, `~/.codex/memories` and `~/Documents/CodexVault`; empty means host only). `.current_work.md` is refused.
- Limits: 3 sources, 64 MiB each, 128 MiB total; first 64,000 bytes read, 2,400 characters used per source; prompt 4,000 characters; HTTP deadline at most 120 s; drafts at most 256,000 bytes. Sources are rehashed after inference and before publication; a changed source invalidates the draft.
