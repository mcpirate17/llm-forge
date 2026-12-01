# Public release readiness

This is a candidate procedure, not a claim that binary releases have shipped.

## Prepare a candidate

On a compatible Linux host install the pinned toolchain and
[local-check prerequisites](local-checks.md), including cargo-audit, plus jq
for the smoke check. Fetch current origin/main and use a clean committed branch.

```sh
make install
make local-check
make local-verify
bash scripts/public-smoke.sh "$PWD/target/install/bin/forge"
bash scripts/package-public-release.sh /absolute/new-output-directory
```

The packager requires a current verification receipt and a new output
directory. It installs into a temporary prefix, verifies the relocated demo,
records the source commit/version, and emits a Linux tarball and SHA256SUMS.
It never publishes or tags. A checksum is not a signature or provenance proof.

## Before publication

Verify the candidate on a second clean host, including dynamic dependencies,
CLI inspection, uninstall and real client calls. Validate harness isolation
and both allowed and refused operations on a compatible host. Audit licenses
and dependencies; establish SBOM, signing/provenance, supported distributions,
versioning and rollback. Hosted CI may supplement but not replace the required
source-bound gate without a policy decision. Publish a reviewed tag, matching
assets, release notes and evidence only after approval. Register with the MCP
registry only once package distribution and metadata are validated.

## Discoverability

Suggested GitHub About description:

> Open-source developer toolkit for AI coding agents: code intelligence,
> context engineering, guarded editing, persistent execution and MCP tools.

Suggested topics: ai-coding, coding-agent, ai-agents, developer-tools, mcp,
mcp-server, context-engineering, token-optimization, rust, codex, claude-code,
code-analysis, code-review, agent-orchestration, cli.

Set a homepage only after the public site exists. Request code-search indexing
separately. Public visibility does not guarantee indexing.
