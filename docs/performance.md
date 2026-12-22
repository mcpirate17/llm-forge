# Performance: what is measured

Forge exists to make agent-led projects cheaper and faster. This page is the one
place that says, with numbers, where that is shown and where it is not. Each row
names what ran, the result, the commit and the file that holds the raw values.

Read every number with three limits in mind:

- Every measurement here was taken between 2026-09-13 and 2026-11-06, before
  the native crates were merged into one Cargo workspace (2026-12-08). None has
  been repeated on current `main`.
- The host was a shared, warm AMD Ryzen 9 9950X3D workstation. Nothing here is
  a cold-start or isolated-host result.
- No run has compared an agent finishing a task with Forge against the same
  agent without it. See [Not measured](#not-measured).

## Cost added to every tool call

An agent harness runs hooks around each tool call, so hook time is paid
hundreds of times per session. Moving the hook path from Python to the native
`forge hook` removed one interpreter start per call.

| Hook path | Python before | Native after | Runs | Source |
| --- | ---: | ---: | --- | --- |
| Bash PreToolUse guard, DENY verdict | 49.40 ms mean | 1.05 ms mean | 20 each | [PR #20](https://github.com/mcpirate17/llm-forge/pull/20) |
| All Bash PreToolUse hooks, ALLOW (`git status`) | 44 ms median | 1 ms median | 20 each | [PR #28](https://github.com/mcpirate17/llm-forge/pull/28) |
| All Bash PreToolUse hooks, DENY | 45 ms median | 1 ms median | 20 each | [PR #28](https://github.com/mcpirate17/llm-forge/pull/28) |
| PostToolUse after Read | 52.5 ms median | 0.66 ms median | 10 each | [PR #36](https://github.com/mcpirate17/llm-forge/pull/36) |
| PostToolUse after Bash `ls` | 51.5 ms median | 0.74 ms median | 10 each | [PR #36](https://github.com/mcpirate17/llm-forge/pull/36) |
| PostToolUse after Edit (still starts Python) | 55 ms median | 41 ms median | 10 each | [PR #36](https://github.com/mcpirate17/llm-forge/pull/36) |

These were measured on 2026-09-13 and are recorded only in the pull request
descriptions; no receipt file exists for them. They compare the old and new
hook path. A matched session with hooks on against hooks off has not been run.

## Cost of one Forge call

| Call | Result | Commit | Raw values |
| --- | --- | --- | --- |
| `forge --help`, new process | 1.650 ms p50, 1.833 ms p95, 11.3 MB peak memory; 31 samples | `9117c2f` | [cli-help-baseline](../research/performance/forge-program-20261104-cli-help-baseline.json) |
| Signature context for one function, new process, graph off | 2.199 ms p50, 2.372 ms p95, 15.2 MB peak memory; 31 samples | `9117c2f` | [symbol-baseline](../research/performance/forge-program-20261104-symbol-baseline.json) |
| `code fold` through the running MCP service | 39.9 µs per call (median of five runs; range 37.3–41.9 µs) | `dd8714c` | [mcp-transport-observations](../research/performance/forge-program-20261104-mcp-transport-observations.json) |
| Same `code fold` as a new CLI process | 1.061 ms per call (range 1.029–1.070 ms) | `dd8714c` | same file |
| One-time cost before the first MCP call | service launch 37.4 ms, adapter start 1.4 ms, catalog discovery 0.14 ms | `dd8714c` | same file |
| `python_test_report` through MCP | 80.0–80.6 ms median per call across five observations | `2d23d1c` | [mcp-test-report](../research/performance/forge-program-20261106-mcp-test-report.json) |
| Same report as a direct CLI call | 2.22–2.36 ms median per call | `2d23d1c` | same file |

The two MCP comparisons point in opposite directions, and both are correct.
`code fold` is answered inside the running service, so it skips a process
start: 1,605 calls per arm completed with none failed. `python_test_report`
starts a fresh confined worker for every call, limited to half a CPU and
128 MiB, while the CLI runs uncapped: all 396 calls completed. A tool that
needs confinement costs about 80 ms per MCP call today.

The `code fold` figures are medians of batch means (31 batches of ten calls),
not single-call tails. The whole five-run driver is bound by
[mcp-transport-baseline](../research/performance/forge-program-20261104-mcp-transport-baseline.json).

## Context an agent does not have to read

Token counts use a pinned GPT-2 tokenizer on the exact text supplied. They are
not provider bills.

| What was compared | Result | Commit | Raw values |
| --- | --- | --- | --- |
| Whole file against a signature projection of one function | 2,455 → 383 tokens (84.4% fewer). Function bodies are omitted, so this answers a signature question, not a full read | `ef50dcb` | [product-value measurements](native-product-value-measurements.md) |
| Context compaction of one long fixture | 57,430 → 3,277 rendered tokens, plus a separate 512-token reserve; 29 old groups dropped, originals recoverable | not recorded | [context measurements](native-context.md#release-measurements) |
| Compacting the same input a second time | 75.87 ms → 2.65 ms with the count cache and verified recovery reuse | not recorded | same page |
| Code search over a built index, 24 labelled queries | warm p50 0.461 ms (BM25), 0.476 ms (hybrid exact), 0.498 ms (hybrid HNSW); 144 of 144 retrievals completed | `6630b37` | [retrieval measurement](native-code-retrieval-measurement.md), [artifact](benchmarks/native-retrieval-6630b37.json) |
| Building that index | 1,413.8 s (23.6 minutes) of embedding and refresh; 239,087 embedding input tokens | `6630b37` | same page |

Index building dominates the search run. The query labels were written by an
agent, not judged by people: hybrid search found more files (24 of 24 against
22 of 24) but lost one cross-module span hit.

## Rust port against the Python it replaced

The port removes the Python interpreter from the runtime path. It is not
uniformly faster. Slower results are listed with the faster ones.

| Command | Python | Native | Reading | Commit | Raw values |
| --- | ---: | ---: | --- | --- | --- |
| Backlog preview, 10 findings | 30.25 ms | 2.02 ms | 15 times faster; process start included | `018b148` | [backlog](../research/performance/forge-program-20261106-backlog.json) |
| Backlog preview, 1,000 findings | 32.06 ms | 5.30 ms | 6 times faster | `018b148` | same file |
| Test-import report (`forge analyze tests`) | 181.06 ms | 218.97 ms | 21% slower, after an optimization from 510.75 ms | `1195b04` | [test-report](../research/performance/forge-program-20261106-test-report.json) |
| `forge mutation evidence`, named test file | 40 ms | 40 ms | equal | `d1fc4dd` | [native-reporting](../research/performance/forge-program-20261106-native-reporting.json) |
| `forge mutation evidence`, changed files | 40 ms | 50 ms | slower | `d1fc4dd` | same file |
| Mutation coverage report | 100 ms | 180 ms | 80% slower | `d1fc4dd` | same file |
| Mutation canary report | 100 ms | 180 ms | 80% slower | `d1fc4dd` | same file |
| Console-script relocation, 16 scripts | 15.75 ms | 21.68 ms | 38% slower | `ef50dcb` | [product-value measurements](native-product-value-measurements.md) |
| Console-script relocation, 256 scripts | 30.01 ms | 321.72 ms | 10.7 times slower: the native path does pinning, locking and 768 fsync calls that the Python path did not | `ef50dcb` | same page |

All values are medians. The report rows use six samples per arm on a clock with
10 ms resolution, so differences under 10 ms are not resolved. Outputs matched
byte for byte in every comparison. The native commands also re-check inputs
that the Python ones did not.

Two native-only optimizations are large enough to matter to a caller:

| Change | Before | After | Commit | Raw values |
| --- | ---: | ---: | --- | --- |
| Equivalence capture with 1,000 extra files: skip an unused workspace copy | 421.2 ms p50 | 2.14 ms p50 | `fdd816e` → `8dbdc85` | [equivalence-capture](../research/performance/forge-program-20261106-equivalence-capture.json) |
| Secret scan of one 4,000-line file with 4,000 findings: index line starts once | 30.6 ms | 2.11 ms | 2026-11-01 run | `candidate_scan` bench in `native/conductor-native`; no receipt file |

Clean files (no findings) did not change in the scan benchmark: about 5.6 µs
before and after.

## What agent sessions cost on the host project

`forge ledger audit` reads harness transcripts and compares four numbers with a
recorded baseline, so a change that makes sessions more expensive fails the
check. The baseline, from 2026-09-07 to 2026-09-13:

| Metric | Baseline | Sample |
| --- | ---: | ---: |
| Tokens per landed pull request | 8,206,834 | 83 pull requests |
| Instruction bytes re-sent per session | 953,762 | 240 sessions |
| Median hook time | 15.4 ms | 986 |
| Sub-agent dispatches over their token cap | 77.4% | 199 dispatches |

Source: [`ledger/cost_budget_baseline.json`](../ledger/cost_budget_baseline.json).
Metric definitions are in [the ledger page](ledger.md). The baseline has not
been re-recorded since, so this page cannot say whether these numbers went down.

The measurement that started the work, on the same host project. It has no
receipt file: the figures come from the roadmap as first committed on
2026-09-12 (`83504e7`), which does not record the date or the method. Design
pages cite them as the starting measurement.

| What | Value |
| --- | --- |
| Share of spend that is cache reads, 40 largest sessions | 66% (16.77 billion tokens); output is 16% |
| Mean context resident per turn | about 180,000 tokens |
| Instruction files re-sent in one 947-call session | 11 times, about 55,000 tokens |
| Hook text in that session | about 9,500 tokens |
| Fixed hook time per Bash call | about 55 ms before and 48 ms after; hook logic was 17 ms and 5.5 ms, the rest two Python starts |

None of these has been taken again with the same method, so they say where the
cost was, not how much of it Forge removed.

## Not measured

- **An agent task with Forge against the same task without it:** same model,
  budget and repository, with verified patches, wall time and provider usage.
  Until this exists, lower task cost and better outcomes are hypotheses.
- **Hooks on against hooks off** over a matched sequence of tool calls.
- **Provider tokens or dollars saved.** Only supplied-text token counts exist.
- **Concurrent MCP calls**, and whether a real coding client picks the Forge
  tool when it is offered.
- **Cold start** on a machine with empty file caches.
- **Anything on current `main`.**

[The benefits page](benefits.md) says what may and may not be claimed from the
tables above.

## Take a measurement

`forge performance benchmark` runs a shell command repeatedly and writes a
sealed receipt: wall time, CPU time and peak memory for every sample, plus the
hashes of the source files, the binary, the inputs and the environment.

```sh
make build
forge performance benchmark \
  --command './target/release/forge --help' \
  --source native/forge/src/main.rs \
  --source target/release/forge \
  --samples 31 --warmups 3 --timeout-seconds 10 \
  --output research/performance/cli-help-<commit>.json
forge performance compare \
  --baseline research/performance/cli-help-<old>.json \
  --current research/performance/cli-help-<new>.json \
  --max-regression-percent 10 \
  --output research/performance/cli-help-<old>-<new>.json
```

- Repeat `--source` for the code that runs and `--input` for workload data.
  `--env NAME=value` sets configuration; the receipt stores only a digest of
  the environment.
- Five to 1,000 successful samples are required. A failed or timed-out sample,
  a changed source file or an existing output path produces no receipt.
- `compare` needs the same host, command, inputs, environment, toolchain,
  source paths, warmups, timeout and sample count on both sides. It fails if
  p50 or p95 wall time, CPU time or peak memory regresses by more than the
  budget. The policy ceiling is 10%.
- Peak memory is the largest single process, not the sum of a process tree.
- Receipts are local and cooperative. They do not prove to a third party that
  the workload ran.

Candidate review's `performance-evidence` check accepts only a
`forge.performance-evidence.v1` file holding both sealed receipts and a budget.
A file name containing `bench` or prose mentioning latency is not evidence.

`forge performance profile --tool hyperfine|py-spy|cargo-flamegraph` runs an
external profiler that is already installed. Profiles help find a bottleneck;
they do not replace receipts.

## Add a result to this page

1. One row in the table it belongs to: what ran, result, commit, raw values.
   Put a slower result next to the faster ones.
2. Commit only the receipt the row links to, under `research/performance/`.
   `make docs-check` fails on a file there that no page links.
3. Replace the row when a measurement is repeated. Do not add a dated section.
4. A rejected experiment, a failed attempt or a validation log goes in the pull
   request description, not here.
