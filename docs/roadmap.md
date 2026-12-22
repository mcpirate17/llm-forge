# Roadmap

This page does not track status. Four other places do:

- **What to work on next:** [the efficiency program](research/efficiency-program.md#ordered-implementation-backlog),
  the single ordered backlog.
- **Known defects:** the [GitHub issue tracker](https://github.com/mcpirate17/llm-forge/issues).
- **What was delivered and when:** merged pull requests and `git log`.
- **What it achieved, in numbers:** [performance](performance.md).

## Phase index

Source comments and design pages cite the September 2026 plan as
"Phase N step M". This index says what each of those names means. It is a key
to those citations, not a progress report.

| Phase | Aim | Steps |
| --- | --- | --- |
| 0 | Quick wins | Telemetry rotation (#15), `forge` binary skeleton (#14), `doctor --harness` (#24), CI caching (#23), bounded tool output (#19), configurable notes root (#21) |
| 1 | Hook path in Rust; exit: under 5 ms fixed cost per tool call | 2: Bash guard (#20). 3: Bash impact (#22). 4–5: all Bash PreToolUse hooks native (#28). 6: PostToolUse output bounding (#31). 7: workspace hygiene (#32). 8: mutation campaign plan (#33). 9: PostToolUse native for non-edit tools (#36). 10: candidate review checks |
| 2 | Cost ledger | 1: `forge ledger read` (#35). 2: `rollup` (#37). 3: `calibrate` (#42). 4: agent rollup joined to landed pull requests (#38). 5: `forge ledger audit` and the `cost-budget-audit` gate phase (#39). 6: CLI plumbing and [the ledger page](ledger.md) (#43) |
| 3 | Model routing at the dispatch seam | 1: routing evidence in the ledger. 2: routing policy, `ledger/routing_policy.toml` and `forge route`. 2b: hook install in the host repository (#56). 3: `SubagentStop` finalizes each dispatch row. 4: `cap_breach_rate` and `cheap_tier_rework_rate` gate metrics (#54). See [routing](routing.md) |
| 4 | Stable install into the host project | `forge hooks install`, warn-mode hook install, moving host-side hooks here |
| 5 | Method for porting Python to Rust (deferred at the time) | Usage ledger decides order; CLI passthrough instead of pyo3; golden fixtures; stop when remaining Python wall time is under 5% of gate time |
| 6 | Incremental verification | Gate time proportional to the diff, not the repository |
| 7 | Sandbox runner | Write scope bound to the session's claims, replacing command-string checks |

## Do not build

- Another duplication detector (four ship).
- Changed-line coverage (exists).
- Another repository map (code-review-graph covers it).
- An LLM judge as a blocking gate.
- Aggressive context compression (measured to raise cost 6.8% and halve patch
  success).
- Bazel or Nix.
- A fifth mutation engine.

## Ownership rule

Superseded. [`AGENTS.md`](../AGENTS.md) and the owner's instructions decide who
does what; local models are clerical only, with no approval or execution
authority.

One approximation from the old rule is still in the cost ledger: when it
compares model tiers for `required_rework`, an agent whose `Agent:` trailer
name contains `glm` counts as the cheap tier and every other name does not.
See [the ledger page](ledger.md).
