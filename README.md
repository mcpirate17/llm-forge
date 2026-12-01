# llm-forge

**Developer tools built for AI coding agents.**

Forge is an open-source Rust-powered toolkit that augments your existing coding
agent with precise code intelligence, bounded context, guarded editing,
persistent execution and verifiable checks. Bring your own coding client and
model. Forge is not another chatbot or an LLM training framework.

| Your agent needs to… | Forge provides… |
| --- | --- |
| Understand a codebase | Symbol signatures, syntax-aware inspection, source hashes, dependency graphs and targeted retrieval |
| Spend context on relevant code | Folded bodies, bounded results, offline token counting, deterministic reductions and recoverable originals |
| Change code reliably | Hash-checked edits, dry runs, syntax validation and guarded recovery |
| Run long commands | Persistent terminals, bounded output, reconnect/retry identifiers and resource controls |
| Verify work | Scoped checks, candidate reviews, task records and source-bound evidence |
| Work across clients | MCP tools, native CLI and client-specific hooks |

## Try it before configuring your agent

From a Linux source checkout with Rust 1.98.0, Git, Make and native build
prerequisites installed:

```sh
make install
export PATH="$PWD/target/install/bin:$PATH"
forge --version
forge code --root "$PWD" context --symbol calculate_total \
  --no-graph --json -- examples/first-run/checkout.rs
```

The final command returns a function signature and source hash without loading
the entire function body. It does not edit the file, start a service, or call
a model. See [Quickstart](QUICKSTART.md) for a complete first run.

Want your coding agent to set up Forge? Give it the
[agent installation guide](AGENT-INSTALL.md).

## Connect to your coding agent

| Client | Integration | Verification |
| --- | --- | --- |
| Codex | [MCP](docs/native-mcp-setup.md#codex-cli) and native hooks | Verify actual live tool calls under your client's approval policy |
| Claude Code | [Project MCP and native hooks](docs/native-providers.md) | Verify actual live tool calls and event coverage |
| Qwen / Grok | [Startup messaging](docs/native-providers.md) | Bounded startup messaging, not equivalent tool guards |
| Other clients | [MCP or CLI](docs/native-mcp-setup.md) | Depends on client and selected capabilities |

Use CLI for direct inspection, MCP for agent-selected tools and small hooks
for automatic checks. The persistent harness requires Linux Landlock ABI 6+,
seccomp user notifications and systemd 254+ with compatible resource controls;
it fails closed when these controls are unavailable. The CLI demo does not
start the harness. See [integration setup](docs/getting-started.md).

## What is measured?

A recorded source-signature retrieval returned **383 tokens instead of 2,455**
for a full source file (84.4% fewer, under a pinned GPT-2 tokenizer). A separate
context fixture rendered 3,277 rather than 57,430 input tokens after dropping
29 old groups. These are scoped component observations, not proof of whole-agent
savings, accuracy or speed. Forge only helps when the agent uses its tools.

See [measured benefits](docs/benefits.md), [performance evidence](docs/performance.md)
and [the proposed agent evaluation](docs/agent-evaluation.md).

## Documentation

[Quickstart](QUICKSTART.md) · [Agent installation](AGENT-INSTALL.md) ·
[Tools](docs/tools.md) · [Security](SECURITY.md) ·
[Documentation index](docs/README.md) · [Architecture](ARCHITECTURE.md) ·
[Contributing](CONTRIBUTING.md) · [Release readiness](docs/public-release.md)

Native Forge is usable while some interpreted maintenance adapters and
integrations remain in migration. Native graph seeding and optional embedding
services have their own prerequisites. Forge does not promise automatic tool
selection, a general Rust speedup or lower bills. Local execution does not
prevent a coding client from transmitting returned source to a remote model.

The onboarding route currently builds from source. Candidate packaging is not
a published or verified public release. [Apache 2.0 license](LICENSE).
