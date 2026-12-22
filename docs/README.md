# llm-forge documentation

One page per topic. Each page says what the commands in it are for, shows one working
example, and states the contracts that `forge <command> --help` does not: exit codes,
files written, configuration keys, limits and failure modes. For the flags themselves,
run `--help`.

| Page | Read it when you want to |
|---|---|
| [install.md](install.md) | Build llm-forge, set it up in a project, install the hooks, check the result, or remove it |
| [harness.md](harness.md) | Know what the hooks block, rewrite or add before and after a tool call, and use the persistent tool harness and session handoffs |
| [context.md](context.md) | Cut input and output tokens: bounded context, deferred tool definitions, usage reports, structured output |
| [search.md](search.md) | Find the right file without reading the repository: code definitions, code indexes, the code graph, notes and memory |
| [messaging.md](messaging.md) | Run several agents in one repository: mailboxes, tasks, claims, status |
| [review.md](review.md) | Review a change before it lands: candidates, the review stages, the gate, receipts |
| [code-quality.md](code-quality.md) | Run the checks that need no model: guardrails, complexity, format and lint, dependency audit, reuse and dead-code audits |
| [mutation.md](mutation.md) | Show that the tests can catch a defect: mutation campaigns, receipts, the equivalence gate |
| [git-workflow.md](git-workflow.md) | Name branches, keep a dirty checkout while updating, land a branch, schedule checks |
| [local-checks.md](local-checks.md) | Run this repository's own check before a pull request and read its receipt |
| [ledger.md](ledger.md) | Account for what agent sessions cost: tables, rollups, budgets, audit |
| [routing.md](routing.md) | Route a subagent to a model tier and cap its tokens |
| [design/cost_ledger.md](design/cost_ledger.md) | Read the design the ledger and routing code cite by section number |
| [policies.md](policies.md) | Adopt the optional rules a host project can enforce with these tools |
| [performance.md](performance.md) | See what llm-forge measurably saves and how each figure was measured |
| [roadmap.md](roadmap.md) | See the open work, what will not be built, and the key to "Phase N step M" in source comments |

Rules for adding to this folder are in [`AGENTS.md`](../AGENTS.md), "Documentation and
research files". `make docs-check` enforces them: a new page needs a line in the table
above, and a page that only records how work went does not belong here.

Data files under `benchmarks/` and `../research/performance/` are kept only while a
page cites them; [performance.md](performance.md) links each one beside its numbers.
The four files under `lineage/llm-master-final-a30dfd4/` are the mutation receipts that
`src/conductor/mutation_runner_lineage.json` compares:
[chrome fest, Forge runner](lineage/llm-master-final-a30dfd4/claude_investor_report_chrome_fest_20260910.forge-591f198.json),
[chrome fest, earlier runner](lineage/llm-master-final-a30dfd4/claude_investor_report_chrome_fest_20260910.llm-master.json),
[slot memory, Forge runner](lineage/llm-master-final-a30dfd4/llm-a6_sparse_distributed_slot_memory_mts_fest_20260910.forge-591f198.json) and
[slot memory, earlier runner](lineage/llm-master-final-a30dfd4/llm-a6_sparse_distributed_slot_memory_mts_fest_20260910.llm-master.json).
