# Roadmap

llm-forge aims to be the most efficient environment for an AI coding agent such as
Claude, in any repository: finding code through knowledge graphs and AST subgraphs,
lean agent-to-agent messaging, non-LLM tools for code quality and security, audits
that requirements are met and the code performs well, mutation testing, fewer input
and output tokens, and pre- and post-tool hooks.

This page names the open work toward that aim, keeps the key to the "Phase N step M"
citations in source comments (the phases behind `forge ledger`, `forge route` and
`forge hooks install`), and lists what not to build. Known defects go in the GitHub
issue tracker (`gh issue list`), not here. Measured results are in
[performance](performance.md).

## Phase index

Source comments and design pages cite the original plan as "Phase N step M". This
index says what each name means. It is a key to those citations, not a progress report.

| Phase | Aim | Steps |
| --- | --- | --- |
| 0 | Quick wins | Telemetry rotation (#15), `forge` binary skeleton (#14), doctor check of the settings that dominate agent cost (#24), CI caching (#23), bounded tool output (#19), configurable notes root (#21) |
| 1 | Hook path in Rust; exit: under 5 ms fixed cost per tool call | 2: Bash guard (#20). 3: Bash impact (#22). 4–5: all Bash PreToolUse hooks native (#28). 6: PostToolUse output bounding (#31). 7: workspace hygiene (#32). 8: mutation campaign plan (#33). 9: PostToolUse native for non-edit tools (#36). 10: candidate review checks |
| 2 | Cost ledger | 1: `forge ledger read` (#35). 2: `rollup` (#37). 3: `calibrate` (#42). 4: agent rollup joined to landed pull requests (#38). 5: `forge ledger audit` and the `cost-budget-audit` gate phase (#39). 6: CLI plumbing and [the ledger page](ledger.md) (#43) |
| 3 | Model routing at the dispatch seam | 1: routing evidence in the ledger. 2: routing policy, `ledger/routing_policy.toml` and `forge route`. 2b: hook install in the host repository (#56). 3: dispatch accounting; item 1: `SubagentStop` finalizes each dispatch row (`forge ledger rollup-agent`), item 2: live token-cap enforcement, item 3: outcome join to landed commits, item 4: `forge ledger report` per tier, item 5: a real run reported with it. 4: `cap_breach_rate` and `cheap_tier_rework_rate` gate metrics (#54). See [routing](routing.md) |
| 4 | Stable install into the host project | `forge hooks install`, warn-mode hook install, moving host-side hooks here |
| 5 | Method for porting Python to Rust | Usage ledger decides order; CLI passthrough instead of pyo3; golden fixtures; stop when remaining Python wall time is under 5% of gate time |
| 6 | Incremental verification | Gate time proportional to the diff, not the repository |
| 7 | Sandbox runner | Write scope bound to the session's claims, replacing command-string checks |

## Do not build

- Another duplication detector (four ship).
- Changed-line coverage (candidate review has it).
- Another repository map (`forge graph` and code-review-graph cover it).
- An LLM judge as a blocking gate.
- Aggressive context compression.
- Bazel or Nix.
- Another mutation engine (fest, cargo-mutants and Mull ship).

## Ownership rule

Superseded: `AGENTS.md` at the repository root decides who does what; local
models are clerical only, with no approval or execution authority. One
approximation from the old rule remains in the cost ledger: when it compares model
tiers for `required_rework`, an agent whose `Agent:` trailer name contains `glm`
(any case) counts as the cheap tier and every other name does not. See
[the ledger page](ledger.md).

## Open work

Order: clear evidence and usage data first, then value proven on one real client and
real tasks, then features chosen from measured gaps. Studies need matched controls and
complete outcomes, failed trials included.

Evidence:

- REP-02: per-call `returned_tokens`, `baseline_tokens` and `baseline_kind` on MCP results.
- REP-01: read-only session report: returned and avoided tokens, compaction, recoveries, p50/p95 latency.
- REP-04: join tool-selection and recovery events, with explicit denominators.
- R-INF-04 (partial): Codex transcript ingestion and a weekly top-20 waste-pattern report, reusing the ledger reader.
- MCP-01 (partial): annotate the effects of every harness tool; only `code_inspect` and `code_fold` carry annotations.
- MCP-02: declare output schemas for harness tools and validate results against them.
- MCP-03: publish the catalog's token cost; require a receipt for growth over 10%.

Client and task value:

- R-INF-01 to 03: a paired runner, baseline against Forge, on a real client, recording provider usage and verified outcome; task sets with provenance and independent verifiers; paired statistics (McNemar, bootstrap intervals), never a bare ratio.
- DOC-05: client setup cookbook, tested versus suggested; first prove one real client end to end.
- MCP-04, MCP-05: when-to-call descriptions and a short navigation playbook, judged by tool selection and task success.
- MCP-10: conformance runs against pinned official MCP SDK clients.
- DOC-07: "when Forge pays off" advice, after R-CTX-01.

Research and ideas, none approved for building: R-CTX-01 to 05 (context tools against plain Read and Grep; R-CTX-04 is one combined search-inspect-fold call), R-SLOP-01 to 04, R-MEM-01 to 04 and R-PERF-01 to 04 studies; composite tools T-01 to T-05 (`quality_delta`, `perf_delta`, `code_explore` only if R-CTX-04 shows value, `memory_check`, `patch_conciseness`) and MCP-08 to expose them; hypotheses N-01 to N-11 and N-D1 to N-D6, each needing a cheap first experiment before any build.

MCP, reporting and documentation:

- REP-03, MCP-06: ledger rollup as an MCP resource; populate `resources/list` and `prompts/list`.
- MCP-07: MCP Tasks handles for long jobs such as index builds, with cancellation and expiry.
- REP-06: one self-contained HTML report built from the ledger.
- DOC-04: `CONTRIBUTING.md`, `SECURITY.md` and `CHANGELOG.md` at the repository root.
- DOC-06: generate the MCP tool reference from the harness catalog, with a drift check.
- DOC-03, DOC-08 to 10: README shows the user's problems with tools and evidence, and an architecture diagram; a glossary; platform prerequisites at the install entry.
- Deferred, off by default when built: REP-05 OpenTelemetry export, MCP-09 Streamable HTTP, CF-05 multi-endpoint outbound MCP with credential isolation.

Engineering:

- CF-02: conservative affected-test selection; `forge graph-test-select` is advisory and does not prove the selection catches every regression.
- CF-04: task-aware prompt transformation and tool recommendations, against unchanged prompts on matched tasks.
- CF-03: move the remaining Python callers (next section).

## What is still Python

Nearly all remaining Python is `src/conductor/`: the `conductor` package shipped to host projects and the modules behind these `make` targets: `slop-backlog` (first stage), `slop-imports`, `slop-probe`, `dupes*`, `mutation-retention`, `mutation-reap`, `ci-history`, `worktree-reap`, `graph-seed-worktree`, `notebooklm-bundle`, `notebooklm-research-bundle` and `codex-journal` in `conductor.mk`, and `baseline-jscpd`, `baseline-pmd` and `baseline-vulture` in the `Makefile`. A module goes only after every live caller has a native replacement with proven parity.

## Design conclusions

- Hooks, MCP and the CLI each have a job. Small hooks run checks, briefs and telemetry
  at lifecycle events; their output costs tokens and latency on every event, so keep
  it small. The harness over MCP serves tools the agent chooses. The CLI serves
  scripts, manual trials and clients with no MCP connection.
- Keep the tool catalog small and descriptive; return bounded results on demand, not
  large startup dumps.
- Forge is a tool backend for the client and model the user already has, not a coding
  CLI or chat app.
- Claim enforcement on a client only after a tested allowed, denied and failure case
  on that client.
- A tool in the catalog, or a fast microbenchmark, is not proof of value; judge
  complete tasks.
- "Local", "offline" and "private" are separate claims: tool results go to whatever
  model the client uses, and a configured embedding endpoint is another data path.
- Removal should be as plain as install: `forge hooks uninstall`, `forge mcp unbind`.
