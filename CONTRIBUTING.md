# Contributing

Forge augments existing coding agents. Improve verified developer outcomes
rather than simply increasing feature count.

1. Read [AGENTS.md](AGENTS.md), the authoritative repository contract, and check
   [open issues](https://github.com/mcpirate17/llm-forge/issues).
2. Use a single focused branch; do not create additional worktrees.
3. Build and test with the pinned Linux Rust toolchain. Add scoped regression
   tests and preserve fail-closed behavior.
4. Use the conventional commit subject and Agent trailer required by AGENTS.md.
5. On the committed clean branch, run `make local-check` and
   `make local-verify` against current origin/main before opening or merging a PR.
   See [local checks](docs/local-checks.md).
6. Describe issue coverage, user problem, behavior, evidence, security impact,
   compatibility limits and rollback in the PR.

Mutation campaigns are optional for changes to Forge itself; follow AGENTS.md
when using them. Do not claim whole-agent speedups from component measurements
or publish private code, logs or credentials. See [Security](SECURITY.md).
