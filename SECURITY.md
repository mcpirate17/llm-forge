# Security and responsible disclosure

Forge handles code, local execution and client configuration. Use least privilege.

- Operators control source roots, writable paths, programs and resource limits.
  Never grant broad credential or home-directory access to simplify setup.
- Persistent execution requires documented Linux isolation and fails closed
  when unavailable. It does not defend against a hostile unconfined same-UID
  process or a compromised kernel.
- Client approval is independent of Forge. Tool annotations are descriptive,
  not access control. Local tools may return source to a remote model.
- Preview configuration and use documented rollback. Verify source hashes;
  syntax validity is not behavioral correctness.
- External embedding services and outbound tools have distinct trust boundaries.

See [execution](docs/native-execution.md), [harness](docs/native-harness.md),
[MCP](docs/native-mcp-setup.md) and [provider](docs/native-providers.md).

## Reporting vulnerabilities

Use private vulnerability reporting if enabled:
https://github.com/mcpirate17/llm-forge/security/advisories.
Otherwise contact the maintainer privately; if necessary open an issue asking
for a private contact method without details. Do not post vulnerabilities,
credentials, private source or unredacted transcripts publicly.

Include the exact revision/version, environment, minimal reproduction and
observed versus expected boundary. No response SLA or supported-release
backport policy is established yet.
