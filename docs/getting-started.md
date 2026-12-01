# Integration setup

Start with [Quickstart](../QUICKSTART.md). CLI inspection does not require
starting a persistent service. MCP is for agent-selected tools; native hooks
are separately configured automatic event handlers. None automatically
replaces the client's built-in tools.

## Optional inspection-only MCP

The persistent harness requires Linux Landlock ABI 6+, seccomp user
notifications and systemd 254+ with a working user manager and compatible
cgroup delegation. Containers, WSL and hosted development environments may
lack these prerequisites. Preflight is necessary, not proof of actual launch.

Start with the following policy template (not yet live-tested as an example).
Replace the source_root and save it in an operator-controlled location outside
the source tree. Choose a separate private, owned state directory. This
template grants no write paths, external read paths, programs or outbound tools.

```json
{
  "version": 1,
  "source_root": "/absolute/project",
  "write_paths": [],
  "read_only": [],
  "programs": {},
  "aggregate": {"cpu_millis": 1000, "memory_mib": 640, "processes": 128},
  "session": {"cpu_millis": 500, "memory_mib": 64, "processes": 32},
  "max_sessions": 2,
  "max_retained_sessions": 8,
  "max_tasks": 128,
  "lifetime_seconds": 3600,
  "session_seconds": 300,
  "retention_seconds": 300,
  "replay_bytes": 65536,
  "log_bytes": 1048576
}
```

Review [harness requirements](native-harness.md), then run:

```sh
forge harness preflight --policy /absolute/operator.json --state-parent /existing/private/state
forge harness start --policy /absolute/operator.json --state-parent /existing/private/state
forge harness catalog --socket /returned/state/socket
```

Use the actual returned socket. Do not widen permissions or disable confinement
if preflight or startup fails. Try direct CLI inspection instead.

### Codex

Use the [Codex TOML example](native-mcp-setup.md#codex-cli) with the actual
absolute executable, socket and root. Restrict enabled_tools to code_inspect
and code_fold initially. Respect client approval refusals. Verify an actual
successful tool result, not just tool discovery.

### Claude Code

Preview the project binding, then apply only with approval:

```sh
forge mcp --host /absolute/project bind --socket /returned/state/socket
forge mcp --host /absolute/project bind --socket /returned/state/socket --apply
forge mcp --host /absolute/project check --socket /returned/state/socket
```

This changes the project .mcp.json. It does not start a service or grant client
approval. See [MCP binding and rollback](native-mcp-setup.md).

### Hooks and other clients

Other MCP clients need their own configuration format. Native hooks for
Codex/Claude and startup-only messaging for Qwen/Grok are installed separately;
use [provider preview, apply, check and rollback](native-providers.md).

When finished stop the exact service with
`forge harness stop --socket /returned/state/socket`. After restart, bind the
newly returned socket. Preserve unrelated settings and never override drift
to force a rollback. [Security](../SECURITY.md).
