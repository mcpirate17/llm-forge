# Performance: what Forge saves and costs

This page says what llm-forge measurably does for an agent-led project and how
each figure was taken. It covers `forge ledger audit`, which holds session cost
to a recorded baseline, and `forge performance benchmark`, `compare` and
`profile`, which write and compare sealed timing receipts and run an installed
profiler.

Read every number with these limits:

- The hook delays and code view sizes were taken on Forge 0.8.21 at `2a3968f`.
  The two agent trials ran on clones at `e68564d`, a commit that is not
  published. No other row has been repeated on current `main`.
- The older rows come from a shared, warm AMD Ryzen 9 9950X3D workstation. The
  0.8.21 receipt records a load average of 0.43 and no hardware. Nothing here
  is a cold-start or isolated-host result.
- Each row names its commit and the file that holds the raw values. A row with
  no receipt file says so.

## What a host gets

Each line names the table that backs it. Slower results are listed with the
faster ones.

- **A hook adds 1.4 to 2.6 ms to a tool call** on Forge 0.8.21 (median). Against
  the Python hooks it replaced, all Bash PreToolUse hooks went from 44 ms to
  1 ms and PostToolUse after Read from 52.5 ms to 0.66 ms; after Edit only
  from 55 ms to 41 ms, an old figure that has not been repeated. See
  [Cost added to every tool call](#cost-added-to-every-tool-call).
- **No saving shown for a whole agent task.** On six code-reading questions,
  agents told to use `forge code context` were as correct as agents without
  Forge, at about the same cost and with more turns. Output trimming made no
  measurable difference. See [Agent trials](#agent-trials).
- **Code views are about a fifth of a large file and half of a small one.**
  `forge code context` returns 20% of the bytes of files of 8 kB and up, and
  53% under 2 kB, where 21 of 100 views were no smaller than the file. See
  [Context an agent does not have to read](#context-an-agent-does-not-have-to-read).
- **Fewer tokens for a signature question.** One function's signatures in place
  of the whole file: 2,455 → 383 tokens (84.4% fewer). See
  [Context an agent does not have to read](#context-an-agent-does-not-have-to-read).
- **Smaller long context.** One compaction fixture: 57,430 → 3,277 tokens; a
  repeat run 75.87 ms → 2.65 ms. Same table; no receipt file.
- **Warm MCP calls skip a process start.** `code fold` takes 39.9 µs through the
  running service against 1.061 ms as a new process. See
  [Cost of one Forge call](#cost-of-one-forge-call).
- **Fast code search once indexed.** Warm p50 0.461–0.498 ms per query; building
  the index took 1,413.8 s. See the context table and its retrieval notes.
- **Some commands got faster.** Against the Python it replaced, backlog
  preview is 15 and 6 times faster. Native-only changes took equivalence
  capture from 421.2 ms to 2.14 ms and a dense secret scan from 30.6 ms to
  2.11 ms. See [Rust port against the Python it replaced](#rust-port-against-the-python-it-replaced).
- **Some got slower.** A confined `python_test_report` over MCP costs 80.0–80.6
  ms against 2.22–2.36 ms from the CLI. Relocation is 38% slower at 16 scripts
  and 10.7 times slower at 256; `forge analyze tests` 21% slower; mutation
  coverage and canary reports 80% slower. See
  [Cost of one Forge call](#cost-of-one-forge-call) and the Rust port table.
- **Session cost is yours to measure.** `forge ledger audit` compares your
  own sessions with a baseline you record; this page holds no figures for it.
  See [Session cost on your own project](#session-cost-on-your-own-project).
- **Unmeasured:** agent tasks that edit code, and long build or test sessions;
  see [Not measured](#not-measured).

## Cost added to every tool call

An agent harness runs hooks around each tool call, so hook time is paid
hundreds of times per session. The native `forge hook` removed one Python
interpreter start per call.

| Hook path | Python before | Native after | Runs | Commit |
| --- | ---: | ---: | --- | --- |
| Bash PreToolUse guard, DENY verdict | 49.40 ms mean | 1.05 ms mean | 20 each | merged as `d2a3b2c` (#20) |
| All Bash PreToolUse hooks, ALLOW (`git status`) | 44 ms median | 1 ms median | 20 each | merged as `5672ff6` (#28) |
| All Bash PreToolUse hooks, DENY | 45 ms median | 1 ms median | 20 each | merged as `5672ff6` (#28) |
| PostToolUse after Read | 52.5 ms median | 0.66 ms median | 10 each | merged as `ddfad2c` (#36) |
| PostToolUse after Bash `ls` | 51.5 ms median | 0.74 ms median | 10 each | merged as `ddfad2c` (#36) |
| PostToolUse after Edit (still starts Python) | 55 ms median | 41 ms median | 10 each | merged as `ddfad2c` (#36) |

Rows 2 to 6 are recorded in their merge commit messages, row 1 only in its pull
request description; no receipt file exists. They compare the old and new hook
path, not hooks on against hooks off, and none has been repeated.

The delay each hook adds on Forge 0.8.21 at `2a3968f`, from
[user-value](../research/performance/user-value.json):

| Hook call | Median | p95 |
| --- | ---: | ---: |
| PreToolUse, Read | 1.4 ms | 1.5 ms |
| PreToolUse, Edit | 1.4 ms | 1.5 ms |
| PreToolUse, Bash `git status --short` | 2.2 ms | 2.3 ms |
| PostToolUse, Bash with no output | 1.5 ms | 1.7 ms |
| PostToolUse, Bash with 200 kB of output (trimmed) | 2.6 ms | 2.8 ms |

Each figure is the wall time of one `forge hook` process: 200 timed calls after
3 warmups, in warn mode with the full handler set (not `--standalone`). It is the
cost per call against running with no hooks. PostToolUse after an Edit was not
timed on this build.

## Cost of one Forge call

| Call | Result | Commit | Raw values |
| --- | --- | --- | --- |
| `forge --help`, new process | 1.650 ms p50, 1.833 ms p95, 11.3 MB peak memory; 31 samples | `9117c2f` | [cli-help-baseline](../research/performance/forge-program-20261104-cli-help-baseline.json) |
| Signature context for one function, new process, graph off | 2.199 ms p50, 2.372 ms p95, 15.2 MB peak memory; 31 samples | `9117c2f` | [symbol-baseline](../research/performance/forge-program-20261104-symbol-baseline.json) |
| `code fold` through the running MCP service | 39.9 µs per call (median of five runs; range 37.3–41.9 µs) | `dd8714c` | [mcp-transport-observations](../research/performance/forge-program-20261104-mcp-transport-observations.json) |
| Same `code fold` as a new CLI process | 1.061 ms per call (range 1.029–1.070 ms) | `dd8714c` | same file |
| One-time cost before the first MCP call | service launch 37.4 ms, adapter start 1.4 ms, catalog discovery 0.14 ms (medians of five runs) | `dd8714c` | same file |
| `python_test_report` through MCP | 80.0–80.6 ms median per call across five observations | `2d23d1c` | [mcp-test-report](../research/performance/forge-program-20261106-mcp-test-report.json) |
| Same report as a direct CLI call | 2.22–2.36 ms median per call | `2d23d1c` | same file |

The two MCP comparisons point in opposite directions, and both are correct.
`code fold` is answered inside the running service, so it skips a process
start: 1,605 calls per arm completed with none failed. The figures are medians
of batch means (31 batches of ten calls), not single-call tails.
`python_test_report` starts a fresh confined worker for every call, limited to
half a CPU and 128 MiB, while the CLI runs uncapped: all 396 calls completed. A
tool that needs confinement costs about 80 ms per MCP call.

## Context an agent does not have to read

Token counts use a pinned GPT-2 tokenizer on the exact text supplied. They are
not provider bills: a cost estimate is the change in billed tokens times the
provider's rate, and a fixture's percentage reduction is not a percentage cost
or time saving. Compaction is described in [context](context.md), code search
in [search](search.md).

| What was compared | Result | Commit | Raw values |
| --- | --- | --- | --- |
| Whole file against a signature projection of one function, graph off | 5,712 → 1,140 bytes; 2,455 → 383 tokens (84.4% fewer). Function bodies are omitted, so this answers a signature question, not a full read | `ef50dcb` | [python-native-ef50dcb](benchmarks/product-value/python-native-ef50dcb.json) |
| Context compaction of one long fixture | 57,430 → 3,277 rendered tokens, plus a separate 512-token reserve; 29 old groups dropped, originals recoverable | none recorded | no receipt file; bench `native/forge/benches/context.rs` |
| Compacting the same input a second time | 75.87 ms → 2.65 ms with the count cache and verified recovery reuse | none recorded | no receipt file; same bench |
| Code search over a built index, 24 labelled queries | warm p50 0.461 ms (BM25), 0.476 ms (hybrid exact), 0.498 ms (hybrid HNSW); 144 of 144 retrievals completed | `6630b37` | [native-retrieval-6630b37](benchmarks/native-retrieval-6630b37.json) |
| Building that index | 1,413.8 s (23.6 minutes) of embedding and refresh; 239,087 embedding input tokens | `6630b37` | same file |

Code view sizes, in bytes and not tokens, over the 1,413 tracked `.py` and `.rs`
files of this repository outside `fixtures/`, from
[user-value](../research/performance/user-value.json) at `2a3968f`:

| File size | Files | `code context` | No smaller than the file | `code fold` | No smaller than the file |
| --- | ---: | ---: | ---: | ---: | ---: |
| Under 2 kB | 100 | 53% | 21 | 50% | 20 |
| 2 to 8 kB | 564 | 27% | 1 | 29% | 1 |
| 8 to 20 kB | 583 | 20% | 1 | 23% | 1 |
| 20 kB and up | 166 | 20% | 0 | 24% | 1 |

Each percentage is the total output for the group divided by the total size of
its files (`code context --no-graph`, `code fold --max-bytes 1000000`). A view
of a file under 2 kB saves little, and one in five saves nothing.

**Retrieval method.** The corpus was 25 labelled files plus 100 distractor
files: 333 chunks, 996,263 source bytes. The 24 queries, eight of them spanning
several modules, were frozen before any retrieval. An agent wrote the labels
from reading the source; people did not judge them. Embeddings used
`qwen3-embed-cpu` on CPU at 1024 dimensions, in batches of at most two inputs
or 8192 bytes. Each mode ran all 24 queries with a new reader and then a reused
one, with identical relevance counts across the two passes. None of the 144
retrievals failed, timed out or went unstarted within the 1800 s deadline.

| Mode | Path hit@10 | Span hit@10 | All label spans hit@10 | Cross-module span hits | Warm p50 / p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| BM25 | 22/24 | 22/24 | 20/24 | 7/8 | 461.023 / 546.103 µs |
| Hybrid exact | 24/24 | 22/24 | 20/24 | 6/8 | 476.323 / 545.843 µs |
| Hybrid HNSW | 24/24 | 22/24 | 20/24 | 6/8 | 497.523 / 567.713 µs |

HNSW top-ten recall against exact cosine search was 1.0 for every query. Hybrid
search found more files but lost one cross-module span hit, so this fixture
shows no general quality gain. Index building dominates the run: 1,413.823 s
over 167 refresh batches, against 2.923 s for the 24 query embeddings.

## Agent trials

Two trials ran Claude Code (Sonnet 5.6) on six code-reading questions about
this repository, three runs per question and setup, 18 sessions per setup. Each
question asks for one final `ANSWER:` line, and the receipt records whether it
was correct. Cost is in US dollars; input tokens include cached input.

| Setup | Correct | Cost | Turns | Input tokens | Change from plain (95% interval) |
| --- | ---: | ---: | ---: | ---: | --- |
| Plain: Read, Grep, Glob and Bash, no Forge | 18/18 | $1.60 | 103 | 1.42M | |
| Forge hooks in warn mode; CLAUDE.md says to run `forge code context` before reading a file | 18/18 | $1.69 | 135 | 1.60M | `forge code` used in 0 of 18 sessions. Cost 6% higher (9% lower to 25% higher); turns up 31% (13% to 52%); input tokens up 13% (2% lower to 31% higher) |
| The same, with the instruction also in the question | 18/18 | $1.50 | 143 | 1.93M | `forge code` used in 18 of 18 sessions, 46 calls. Cost 6% lower (20% lower to 11% higher); turns up 39% (16% to 65%); input tokens up 36% (14% to 63%) |

Raw values: [agent-trial-code-questions](../research/performance/agent-trial-code-questions.json).
No saving is shown: the cost interval spans zero, and turns and input tokens
rose. The setup that never ran `forge code` also took more turns, so the
command alone does not explain the extra turns. Limits: the setups ran one
after another, not interleaved; question 1 was reworded and re-run in every
setup; `AGENTS.md` was removed from every clone; an earlier setup whose hook
approved commands automatically is excluded.

| Setup | Correct | Cost | Turns | Input tokens | Change from plain (95% interval) |
| --- | ---: | ---: | ---: | ---: | --- |
| Plain, no Forge | 18/18 | $1.54 | 127 | 1.36M | |
| Plain plus Forge's PostToolUse hook, which trims long output | 18/18 | $1.53 | 130 | 1.36M | 6 of 112 tool results trimmed. Cost 1% lower (10% lower to 11% higher); turns up 2% (8% lower to 14% higher); input tokens up 1% (12% lower to 15% higher) |

Raw values: [agent-trial-output-trimming](../research/performance/agent-trial-output-trimming.json).
No measurable difference: output seldom reached the limit in these short
sessions. The setups were interleaved, four sessions at a time. The hook was
Forge 0.8.21 at `3a00967`, which the receipt file does not record. That build
trimmed Bash output as the current one does, but did not yet trim Grep results,
and a trimmed Read could show wrong line numbers (both fixed in `2a3968f`).

The two plain setups answered the same questions in 103 and 127 turns, so
run-to-run spread is large next to every difference above.

Replaying the Bash results of one long recorded session through the trimming
hook trimmed 154 of 655 and cut their text from 3,556,557 to 1,975,185 bytes,
44% less ([user-value](../research/performance/user-value.json)). This is an
upper limit from one session: an agent can open the saved full output again.

## Rust port against the Python it replaced

The port removes the Python interpreter from the runtime path. It is not
uniformly faster.

| Command | Python | Native | Reading | Commit | Raw values |
| --- | ---: | ---: | --- | --- | --- |
| Backlog preview, 10 findings | 30.25 ms | 2.02 ms | 15 times faster; process start included | `018b148` | [backlog](../research/performance/forge-program-20261106-backlog.json) |
| Backlog preview, 1,000 findings | 32.06 ms | 5.30 ms | 6 times faster | `018b148` | same file |
| Test-import report (`forge analyze tests`) | 181.06 ms | 218.97 ms | 21% slower, after an optimization from 510.75 ms | `1195b04` | [test-report](../research/performance/forge-program-20261106-test-report.json) |
| `forge mutation evidence`, named test file | 40 ms | 40 ms | equal | `d1fc4dd` | [native-reporting](../research/performance/forge-program-20261106-native-reporting.json) |
| `forge mutation evidence`, changed files | 40 ms | 50 ms | slower | `d1fc4dd` | same file |
| Mutation coverage report | 100 ms | 180 ms | 80% slower | `d1fc4dd` | same file |
| Mutation canary report | 100 ms | 180 ms | 80% slower | `d1fc4dd` | same file |
| Console-script relocation, 16 scripts | 15.75 ms | 21.68 ms | 38% slower (1.38 times) | `ef50dcb` | [python-native-ef50dcb](benchmarks/product-value/python-native-ef50dcb.json) |
| Console-script relocation, 256 scripts | 30.01 ms | 321.72 ms | 10.7 times slower: the native path does pinning, locking and 768 fsync calls that the Python path did not | `ef50dcb` | same file |

All values are medians. The four mutation rows use six samples per arm on a
clock with 10 ms resolution, so differences under 10 ms are not resolved. The
backlog rows use 20 scored samples per arm and the test-import report 30.
Outputs matched byte for byte in every comparison. The native commands also
re-check inputs that the Python ones did not.

**Relocation method.** The fixture holds hardlinked files, LF and CRLF
shebangs and a symlink. Each size ran 3 warmups and 21 alternating Python and
native pairs. Wall time includes CLI start; CPU time and peak memory come from
`wait4`. All 96 timed and 96 idempotence attempts completed.

Native-only changes, each measured before and after on the native path:

| Change | Before | After | Commit | Raw values |
| --- | ---: | ---: | --- | --- |
| Equivalence capture with 1,000 extra files: skip an unused workspace copy | 421.2 ms p50 | 2.14 ms p50 | `fdd816e` → `8dbdc85` | [equivalence-capture](../research/performance/forge-program-20261106-equivalence-capture.json) |
| Secret scan of one 4,000-line file with 4,000 findings: index line starts once | 30.6 ms | 2.11 ms | first recorded in `f5bb18c` | no receipt file; `candidate_scan` bench in `native/conductor-native` |
| Relocation, 256 scripts: reuse verified directory capabilities | 321.040 ms wall p50, 34.245 ms CPU | 315.810 ms wall p50, 24.061 ms CPU | `ef50dcb` → `0cb1100` | [native-ef50dcb-0cb1100](benchmarks/product-value/native-ef50dcb-0cb1100.json) |
| Relocation, 16 scripts, same change | 21.397 ms wall p50, 3.214 ms CPU | 20.815 ms wall p50, 2.617 ms CPU | `ef50dcb` → `0cb1100` | same file |

Clean files (no findings) did not change in the scan benchmark: about 5.6 µs
before and after. The relocation change cut CPU by 29.74% and wall time by
1.63% at 256 scripts, a small wall change. Peak memory rose from 14.54 to
15.02 MiB at 16 scripts and from 20.71 to 21.34 MiB at 256, and the 16-script
wall p95 rose from 21.870 to 22.512 ms. `openat` and `openat2` calls fell from 31,717
([before](benchmarks/product-value/profile-ef50dcb.json)) to 1,583
([after](benchmarks/product-value/profile-0cb1100.json)); all 768 fsync calls
remained. No Python comparison was run after this change.

## Session cost on your own project

Forge ships no session-cost figures: they depend on the project, the models and
how its agents work. It gives you the tool to hold your own to a baseline.
`forge ledger audit` computes five metrics from the ledger's rollup files:
tokens per landed pull request, instruction bytes re-sent per session, median
hook time, the share of sub-agent dispatches over their token cap, and the
rework rate of the cheap tier. A metric with no data is reported as such, never
as a pass. Definitions are in [ledger](ledger.md).

```sh
forge ledger budget audit --host /path/to/host --record   # write the baseline
forge ledger budget audit --host /path/to/host            # compare with it
```

The baseline is `ledger/cost_budget_baseline.json` under the host, and only
`--record` changes it. A later audit reports a regression when a metric is worse
than its baseline by more than the tolerance; that is what the
`cost-budget-audit` step of candidate review fails on ([review](review.md)).

## Not measured

- **An agent task that edits code, with Forge and without it:** same model,
  budget and repository, with verified patches and wall time. Only short
  code-reading questions are measured ([Agent trials](#agent-trials)), and they
  show no saving. Lower task cost and better outcomes remain hypotheses.
- **Long build or test sessions**, where output trimming would apply most.
- **Hooks on against hooks off over a whole session.** The delay per call is
  measured, and one trial ran with only the trimming hook. PostToolUse after
  an Edit has not been timed on a current build.
- **Provider tokens or dollars saved** outside the two trials, which show none.
- **Concurrent MCP calls**, and whether a real coding client picks a Forge MCP
  tool when it is offered.
- **Cold start** on a machine with empty file caches.
- **Fewer stale-source edits** from hash-checked editing, and fewer lost
  outputs from persistent command sessions.

## Take a measurement yourself

`forge performance benchmark` runs a shell command repeatedly from the
repository root and writes a sealed receipt: wall time, CPU time and peak
memory for every sample, plus the hashes of the source files, inputs and
environment. It needs Linux and `rustc` on `PATH` (the receipt records
`rustc --version`). In this checkout:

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

On a host project, point `--command` at the workload and `--source` at the
checkout files it runs.

- Repeat `--source` for the code that runs and `--input` for workload data.
  `--env NAME=value` sets configuration; the receipt stores only a digest of
  the environment.
- Five to 1,000 successful samples are required. A failed or timed-out sample,
  a source, input or environment change during the run, or an existing output
  path produces no receipt. Sample logs go to `forge-performance/run-*` in the
  common Git directory; nothing prunes them.
- `compare` needs, on both sides, the same checkout path, platform (CPU model,
  kernel, architecture, CPU count, cgroup limits), `rustc` version, command,
  inputs, environment, set of source paths, warmups, timeout and sample count.
  It exits 1 if wall p50, wall p95, CPU p50 or peak memory regresses by more
  than the budget, 0 otherwise, and 2 on an error. `--output` saves both
  receipts and the budget for review, and is refused above 10%.
- Peak memory is the largest single process, not the sum of a process tree.
- Receipts are local and cooperative. They do not prove to a third party that
  the workload ran.

Candidate review's `performance-evidence` check (see [review](review.md))
accepts only a `forge.performance-evidence.v1` file holding both sealed
receipts and a budget. A file name containing `bench` or prose mentioning
latency is not evidence.

`forge performance profile --tool hyperfine|py-spy|cargo-flamegraph` runs an
external profiler that is already installed. Profiles help find a bottleneck;
they do not replace receipts.

## Add a result to this page

1. Add one row to the table it belongs to: what ran, result, commit, raw
   values. Put a slower result next to the faster ones.
2. Commit only the receipt the row links to, under `research/performance/`.
   `make docs-check` fails on a file there that no page or source file cites.
3. Replace the row when a measurement is repeated. Do not add a dated section.
