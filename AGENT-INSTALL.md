# Install Forge with your existing coding agent

This is a consumption guide for an agent working on a developer's project.
AGENTS.md instead governs contributions to Forge itself.

1. Identify OS, architecture, toolchain, project root, client, existing Forge
   configuration and permissions. Report blockers; do not weaken approvals,
   isolation or filesystem permissions to make setup pass.
2. Locate a trusted installed Forge or use [Quickstart](QUICKSTART.md) to build
   from source. Record the exact source commit, binary path and version.
3. Run the read-only fixture command. Record the requested signature, source
   hash, graph status and exit status. With jq available, run the smoke test.
   A failed probe is not a successful installation.
4. Offer explicit CLI use, MCP or hooks. Obtain approval before changing client
   settings or starting persistent services.
5. For MCP, use the [inspection-only setup](docs/getting-started.md#optional-inspection-only-mcp)
   and [native MCP reference](docs/native-mcp-setup.md). Preflight must pass.
   Restrict tool exposure to code_inspect and code_fold where supported.
6. For hooks, use the [provider preview/apply/check/rollback](docs/native-providers.md)
   workflow. Preserve unrelated settings; Codex/Claude guard coverage differs
   from Qwen/Grok messaging.
7. Ask the actual client to inspect a known function using Forge. Verify the
   returned path and hash. Discovery or a zero exit code alone is insufficient.
8. Report commands, successful and refused probes, changed files, service
   state, capabilities and rollback instructions. Redact sensitive data.

## When using Forge

Prefer bounded signatures when sufficient; inspect real implementation when
needed. Folded code is not executable source. Verify hashes and freshness
before edits; prepare edits before applying and run relevant tests. Uncertain
graph edges remain uncertain. Use retained terminal session identifiers
rather than blindly retrying commands. Never silently broaden grants, enable
networked models or substitute syntax checks for behavioral correctness.

[Tool guide](docs/tools.md) · [Security](SECURITY.md).
