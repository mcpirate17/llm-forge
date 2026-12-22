# llm-forge platform reference

llm-forge ships governance mechanics — claims, leased worktrees, a single landing gate,
automated mutation evidence, and context/token budget discipline — as executable tooling
under `src/conductor/`. This directory documents the policies those tools can support
when a host explicitly adopts them. Shipping these tools does not activate their
policies in Forge. The LLM repository's governance requirements apply only to LLM;
Forge uses ordinary tests and code-quality checks without mandatory governance claims,
landing-gate receipts, or mutation evidence.

Each page keeps its **KB id** (`KB-GOV-01`, `KB-MUT-02`, …) as a stable anchor: the code
and doc comments under `src/` cite these ids directly (`grep -rn 'KB-' src/` finds every
citation), so the id — not the filename or heading text — is the thing that must never
move. If you rename a page, keep the id in its front matter and its `#` heading.

## Pages

| Id | Topic | Page |
|---|---|---|
| `KB-GOV-01` | Governance claims, worktree isolation, mandatory context checks | [KB-GOV-01.md](KB-GOV-01.md) |
| `KB-GOV-02` | How work lands: branches, the one gate, attributed findings, evidence | [KB-GOV-02.md](KB-GOV-02.md) |
| `KB-GOV-06` | Risk rating and approval authority (rate the work, then act) | [KB-GOV-06.md](KB-GOV-06.md) |
| `KB-GOV-07` | Landing from a fresh worktree: the concrete gate sequence | [KB-GOV-07.md](KB-GOV-07.md) |
| `KB-MUT-02` | Automated-only mutation evidence contract | [KB-MUT-02.md](KB-MUT-02.md) |
| `KB-OPS-CTX-01` | Context and token budget, inbound and outbound | [KB-OPS-CTX-01.md](KB-OPS-CTX-01.md) |
| `KB-CI-01` | CI coverage: a tree nothing runs is a tree nothing checks | [KB-CI-01.md](KB-CI-01.md) |

Every id cited anywhere under `src/` (`KB-GOV-01`, `KB-GOV-07`, `KB-MUT-02`, `KB-CI-01`) has
a page above. `KB-GOV-02`, `KB-GOV-06` and `KB-OPS-CTX-01` are not yet cited by any source
comment but document the same optional host policies (branch/landing discipline, approval
tiers, and context-budget rules) and are included for the same reason the cited ones are.

These pages are deliberately host-agnostic: no training runs, no GPU-specific rules, no
corpus or model names, no personal names, and no absolute paths from the monorepo this
platform was extracted from. Where a card originally cited a concrete Makefile target or
CLI flag that does not (yet) ship in `llm-forge` itself, the page describes the mechanic and
names the `conductor.*` primitive it is built from instead of inventing a command that does
not exist here.

## Wiring a host project's own notes

Native `forge cards` and `forge memory` provide knowledge-card and source-memory
indexing and retrieval (`KB-OPS-CTX-01`, "retrieve before re-deriving"). The
Python `conductor.kb_retrieve`, `conductor.memory_index`, and
`conductor.index_notes` adapters have been retired. Native notes configuration
uses `CONDUCTOR_NOTES_ROOT` or `notes_root` in `[conductor]` of `forge.toml`
(legacy `[tool.conductor]` in `pyproject.toml` is also supported), defaulting
to `research/notes`. Other Python host tools that still read notes use
`conductor.project_paths` with the same configured root. Memory source selection
uses the host's `memory_sources` catalog. See
[`native-memory-ingestion.md`](native-memory-ingestion.md) for memory and card
contracts.

Cards are complete top-level Markdown files matching `kb_*.md` or `KB-*.md` in
the notes root. This repository configures `notes_root = "docs"`, so its law
pages form its card collection. Build and search a card index with an explicitly
pinned embedding configuration:

```sh
forge cards build --host /path/to/host --output /private/cards.json \
  --embedding /private/embedding.json
forge cards search --index /private/cards.json --embedding /private/embedding.json \
  --task "mutation campaigns" --top-k 3
```

For broader source memory, ingest and query an explicit private store:

```sh
forge memory ingest --host /path/to/host --store /private/memory-store \
  --embedding /private/embedding.json
forge memory search --store /private/memory-store --embedding /private/embedding.json \
  --task "compiler diagnostics" --top-k 8
```

The separate prose-search index uses the configured `notes_db` path (default
`research/notes.db`). Its SQLite file must already exist before indexing; then
it can be rebuilt or queried natively:

```sh
forge notes index --host .
forge notes search --host . --json "mutation campaigns" --limit 3
forge notes tables --host . --json "native memory"
```

See [`native-notes-index.md`](native-notes-index.md) for index sources, table
filtering, output fields, and database safety requirements.

A host configured with the monorepo's `research/notes` (or with nothing, which means the
same thing) keeps resolving there unchanged.

## Reference pages

| Page | Topic |
|---|---|
| [makefile_targets.md](makefile_targets.md) | Every `conductor.mk` target with its help text (generated — regenerate, do not hand-edit) |
| [bootstrap.md](bootstrap.md) | Scaffolding a host project with `python -m conductor bootstrap` |
| [native-notes-index.md](native-notes-index.md) | Native FTS and Markdown-table index commands |

## Every other page

`make docs-check` fails when a page under `docs/` is missing from this file. Add one
line here when you add a page; the rules are in `AGENTS.md`, "Documentation and
research files".

| Page | Topic |
|---|---|
| [audience-research.md](audience-research.md) | Who adopts local coding assistants and what stops them |
| [benefits.md](benefits.md) | What Forge is for, what is measured and what is still a hypothesis |
| [context-efficiency.md](context-efficiency.md) | Controls that keep an agent's context small |
| [coordination.md](coordination.md) | `forge task`: durable local task records shared between agents |
| [design/cost_ledger.md](design/cost_ledger.md) | Design of the cost ledger |
| [doctor.md](doctor.md) | `conductor doctor --harness`: check the settings that dominate agent cost |
| [equivalence-backlog.md](equivalence-backlog.md) | `forge equivalence backlog`: fold and publish equivalence artifacts |
| [equivalence-gate.md](equivalence-gate.md) | `forge equivalence gate`: committed and live equivalence checks |
| [graph-context.md](graph-context.md) | Caller and callee context from the structural graph |
| [guardrail_audit.md](guardrail_audit.md) | `python -m conductor.guardrail_audit`: file-size, function-size and complexity audit |
| [install.md](install.md) | Installing native Forge |
| [land.md](land.md) | `forge land`: landing a branch |
| [ledger.md](ledger.md) | `forge ledger`: what agent sessions cost |
| [local-checks.md](local-checks.md) | `make local-check` and `make local-verify` |
| [messaging.md](messaging.md) | Local messaging between agents |
| [mutation-fest.md](mutation-fest.md) | Confined Fest mutation campaigns |
| [mutation-mull.md](mutation-mull.md) | Confined Mull mutation campaigns |
| [mutation.md](mutation.md) | Mutation testing: engines, receipts and rules |
| [native-analysis.md](native-analysis.md) | Source analysis reports |
| [native-branch-policy.md](native-branch-policy.md) | Branch policy and exposure checks |
| [native-candidate-analysis.md](native-candidate-analysis.md) | Candidate analysis |
| [native-candidate-fix.md](native-candidate-fix.md) | Explicit candidate fixes |
| [native-candidate-review.md](native-candidate-review.md) | Candidate review: checks, profiles and receipts |
| [native-candidate-scan.md](native-candidate-scan.md) | Candidate source scan |
| [native-cargo-audit.md](native-cargo-audit.md) | Offline Cargo advisory audit |
| [native-cargo-lint.md](native-cargo-lint.md) | Candidate Cargo lint |
| [native-checkout-sync.md](native-checkout-sync.md) | Guarded checkout sync |
| [native-claims.md](native-claims.md) | Ownership claims |
| [native-clang-format.md](native-clang-format.md) | Candidate clang-format check |
| [native-clang-tidy.md](native-clang-tidy.md) | Candidate clang-tidy check |
| [native-clerk.md](native-clerk.md) | Local clerk: bounded source inventory and clerical drafts |
| [native-code-retrieval-measurement.md](native-code-retrieval-measurement.md) | Retrieval measured on real code at `6630b37` |
| [native-code-search.md](native-code-search.md) | Code search |
| [native-code-tools.md](native-code-tools.md) | Source read and edit tools |
| [native-commit-recovery.md](native-commit-recovery.md) | Commit recovery |
| [native-complexity-cli.md](native-complexity-cli.md) | Complexity report and ratchet |
| [native-context.md](native-context.md) | Token counting and context virtualization |
| [native-contract-test-discovery.md](native-contract-test-discovery.md) | Rust contract tests for migrated Python APIs |
| [native-crate-version.md](native-crate-version.md) | Candidate crate-version check |
| [native-embedding-broker.md](native-embedding-broker.md) | Embedding broker |
| [native-execution.md](native-execution.md) | Execution boundaries |
| [native-gate.md](native-gate.md) | `make gate` and `forge candidate gate` |
| [native-graph-test-selection.md](native-graph-test-selection.md) | Test selection from the graph |
| [native-graph.md](native-graph.md) | Structural code graph |
| [native-harness.md](native-harness.md) | Persistent tool service (harness) |
| [native-hook-workdir.md](native-hook-workdir.md) | Working-directory scope of the Bash hook |
| [native-install-packaging.md](native-install-packaging.md) | Runtimes at install time |
| [native-lifecycle.md](native-lifecycle.md) | Lifecycle hooks |
| [native-mcp-setup.md](native-mcp-setup.md) | MCP project setup |
| [native-migration.md](native-migration.md) | Python-to-Rust migration: counts and rules |
| [native-mutation-corpus-audit.md](native-mutation-corpus-audit.md) | `forge candidate mutation-corpus`: corpus reproducibility audit |
| [native-product-value-measurements.md](native-product-value-measurements.md) | Relocation, signature and tracing measurements: method and raw results |
| [native-project-config.md](native-project-config.md) | Project configuration |
| [native-providers.md](native-providers.md) | Provider hooks |
| [native-review-benchmark.md](native-review-benchmark.md) | `forge candidate benchmark`: review benchmark fixtures |
| [native-runtime-relocation.md](native-runtime-relocation.md) | Console-launcher relocation |
| [native-session-brief.md](native-session-brief.md) | Task briefs |
| [native-sqlite.md](native-sqlite.md) | Shared SQLite for Python compatibility |
| [native-vector-index.md](native-vector-index.md) | Vector index |
| [native-workspace-hygiene.md](native-workspace-hygiene.md) | Workspace hygiene |
| [performance.md](performance.md) | Measured results: the one table of what Forge costs and saves |
| [product-research.md](product-research.md) | Integration and positioning research |
| [real-code-retrieval-benchmark.md](real-code-retrieval-benchmark.md) | Retrieval benchmark: fixture and method |
| [research/efficiency-program.md](research/efficiency-program.md) | The single ordered backlog of improvements and studies |
| [reuse-audit.md](reuse-audit.md) | `scripts/reuse-audit` and `scripts/dead-code-audit` |
| [roadmap.md](roadmap.md) | Phase index for source comments, the do-not-build list |
| [routing.md](routing.md) | Which model tier an agent dispatch gets |
| [structured-output.md](structured-output.md) | Structured output |
| [sweep.md](sweep.md) | `forge sweep`: scheduled clean-prefix verification |

Data kept beside the pages: the benchmark artifacts under `benchmarks/` are linked from
the pages that use their numbers. The four files under `lineage/llm-master-final-a30dfd4/` are the mutation receipts
that `src/conductor/mutation_runner_lineage.json` compares:
[chrome fest, Forge runner](lineage/llm-master-final-a30dfd4/claude_investor_report_chrome_fest_20260910.forge-591f198.json),
[chrome fest, LLM runner](lineage/llm-master-final-a30dfd4/claude_investor_report_chrome_fest_20260910.llm-master.json),
[slot memory, Forge runner](lineage/llm-master-final-a30dfd4/llm-a6_sparse_distributed_slot_memory_mts_fest_20260910.forge-591f198.json) and
[slot memory, LLM runner](lineage/llm-master-final-a30dfd4/llm-a6_sparse_distributed_slot_memory_mts_fest_20260910.llm-master.json).

## Top-level index

See the [project README](../README.md) for how this package fits into a host project;
`AGENTS.md` at the repository root contains Forge's own contribution rules. The host
policy references in this directory do not add governance requirements to that contract.
