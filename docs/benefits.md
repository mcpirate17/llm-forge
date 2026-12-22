# What Forge helps with, and what we have measured

Every measurement cited here names its source revision and workload in
[performance](performance.md). None certifies later code or establishes a general speedup. An implementation or test
count is not a performance result.

## Does moving the implementation to Rust improve performance?

It removes Python interpreter/environment requirements from the native runtime
path and enables shared native parsers, state, caches and process supervision.
Those are concrete packaging and implementation properties. Their net effect on
a particular tool call still requires measurement: file reads, fsync, subprocess
startup, model inference and additional correctness checks can dominate.

The evidence establishes improvements in some **native algorithms and
repeated-input caches**. A matched console-launcher migration benchmark found
slower native wall time. No general native-versus-Python speedup, agent-wide
token-savings percentage or faster verified task completion is established.
A port can cost more on a small workload if it adds safeguards; report that result
rather than comparing unequal work or dropping inconvenient samples.

## What functionality is available, and why use it?

| User job | Concrete shipped capability | Benefit to test in a real workflow |
| --- | --- | --- |
| Read unfamiliar code | Bounded AST facts/folds, caller/callee context and source-bound retrieval | Fewer irrelevant bytes returned; fewer whole-file rereads |
| Make a precise change | Expected-hash editing, exact match/diff controls, syntax validation, dry-run and guarded recovery | Less accidental replacement or stale-source editing |
| Continue a long-running command | Persistent PTYs, output cursors, stable session/write identifiers and durable task records | Fewer duplicate launches or lost outputs after reconnect |
| Stay within context limits | Pinned BPE counting, protected groups, deterministic compaction and recoverable originals | Smaller supplied context with fewer harmful omissions |
| Enforce project rules | Client-specific native hooks plus policy/source/resource checks | Consistent checks without requiring the model to remember each one |
| Inspect what actually happened | Scoped review/check/performance receipts, explicit missing/failed observations | More reviewable evidence and less ambiguous completion reporting |

These are current product capabilities, not a claim that every capability was
newly invented by the migration. The native migration changes ownership and
runtime dependencies. Persistent service orchestration, recovery and capability
boundaries also provide functionality beyond replacing a Python function.
The product's value depends on clients actually calling these paths.

## Measurements available now

[Performance: what is measured](performance.md) is the one table of results.
This page does not repeat the numbers. In short:

- **Where a measured cost went down:** a signature answer in place of a whole
  file (2,455 tokens down to 383), repeated context compaction, and warm MCP
  calls for source reads. Forge's own hooks also got cheaper when they moved from
  Python to Rust (about 50 ms to about 1 ms for Read and Bash checks, 55 ms to
  41 ms for Edit; from pull request descriptions, no receipt). That is less
  overhead from Forge, not a saving against running without it.
- **Where Forge is slower:** native relocation of console launchers (1.38 times
  Python at 16 scripts, 10.72 times at 256) and the confined `python_test_report`
  over MCP (about 80 ms against about 2.3 ms from the CLI).
- **What nobody has measured:** an agent finishing the same task with and
  without Forge. Until that exists, no faster-agent or smaller-bill claim holds.

Method, limits and raw samples for the relocation, signature and tracing runs are
in [product-value measurements](native-product-value-measurements.md); context
figures in [context measurements](native-context.md#release-measurements);
retrieval in [real-code retrieval](native-code-retrieval-measurement.md) and its
[compact artifact](benchmarks/native-retrieval-6630b37.json).

## Comparisons still needed

Additional comparisons must record source/binary identities, workload, host/load,
warmups, samples and complete outcome totals. Missing controls remain visible.

| Comparison | Required reporting | Current audit status |
| --- | --- | --- |
| Old Python vs native console-launcher relocation, first application | Same synthetic existing-env/script bytes and mode/COW outputs; subprocess wall p50/p95, CPU, RSS, failures; include interpreter startup and extra native guard/fsync work | Original slowdown retained; subsequent native/native run reduced CPU, with small wall-time changes. No post-optimization Python comparison was run. |
| Same APIs, idempotent rerun | Existing relocated bytes, zero rewrites; keep setup outside timed scope and distinguish cold/new process from persistent code | Correctness replays completed; not the primary latency comparison |
| Prompt/context fixture projection | Exact supplied input/output and tokenizer identity, retained/dropped groups, recovery round-trip, runtime | Compaction and real-source signature counts are [measured](performance.md#context-an-agent-does-not-have-to-read); task-quality controls remain missing |
| Persistent MCP vs direct CLI | Same tool/outputs, cold service+adapter setup separately from warm calls, catalog/policy/transport included as declared | **Measured for two tools; the results point in opposite directions.** Warm `code fold` ([PR #189](https://github.com/mcpirate17/llm-forge/pull/189)): MCP 39.9 µs against a fresh CLI process at 1.061 ms per operation (median batch mean, five runs, 1,550 measured calls per arm), after a one-time 37.4 ms service launch and 1.4 ms adapter start. Operator-enabled `python_test_report` ([PR #213](https://github.com/mcpirate17/llm-forge/pull/213)): MCP 80.0–80.6 ms against CLI 2.22–2.36 ms (inner medians, five scored observations), because every MCP call launches a fresh worker capped at 500 milliCPU and 128 MiB while the CLI has no cap. See [transport](performance.md#cost-of-one-forge-call) and [confined test report](performance.md#cost-of-one-forge-call). These are transport costs of single tools on a warm shared host. Concurrent calls, a real coding client's tool selection and any task-level effect are **not measured**. |
| Hooks enabled vs disabled | Matched event sequence, per-event p50/p95, injected provider tokens, denied/failed events and tool-task outcomes | **NOT YET MEASURED.** Only the per-call cost of the hook itself is [measured](performance.md#cost-added-to-every-tool-call) |
| Agent task with vs without Forge | Same model/budget/repo/task, verified patch outcomes, wall time, actual usage, repeated trials and failed/censored cases | **NOT YET MEASURED** |

A relocation comparison is narrow but useful. Its correctness checks must retain
hardlink COW, source preservation, destination mode, CRLF/body bytes and
idempotence. Native-only link/locking/exchange safeguards are additional work;
the normal-case output match does not imply identical security semantics.

## Responsible token, cost and time estimates

For an exact pinned tokenizer and supplied text:

```text
gross rendered-token reduction = input_count - output_count
projection reduction fraction = 1 - output_count / input_count
```

Include separators, markers and any actually rendered framing. Report reserved
output budget separately. Do not substitute graph CLI's conservative byte upper
bound for a model-tokenizer count, or treat provider cached-input tokens as
uncached billed input.

For a proposed deployment, two first-order estimates are possible only after
measuring that deployment's inputs:

```text
estimated prompt-cost delta = changed billed tokens × applicable billed rate
estimated prefill-time delta ≈ changed prefill tokens / measured prefill rate
```

These are conditional estimates, not current Forge results. Cache pricing,
output tokens, extra retrieval/embedding work, model batching, nonlinear context
costs and rereads can change or reverse the net benefit. Never convert a 94.3%
fixture projection into “94.3% cheaper” or “94.3% faster.” Measure actual provider
usage and time to a verified result to answer those questions.

For example, the measured signature projection omitted 2,072 tokens. At an
**assumed** uncached prefill rate of 1,000 tokens/second, that represents about
2.1 seconds of input processing; at an assumed 10,000 tokens/second, about
0.21 seconds. These illustrate the formula, not a measured model or expected
hardware range. Cached prompts, extra retrieval and later rereads can reduce
or erase the net saving.

## Adoption gaps that constrain the product claim

- A binary install does not configure MCP, start a harness, trust hooks or teach
  an agent when to discover a tool. Client-visible catalog and real calls must
  be verified after setup.
- The strict persistent harness needs compatible Linux/systemd/cgroup controls,
  an explicit policy and selected executables. A source-inspection-only trial is
  easier than full execution deployment.
- Hook support is client/surface-specific. Claude/Codex guard adapters and
  Qwen/Grok startup messaging are not equivalent coverage; local command hooks
  are not automatically supported by cloud orchestration.
- Tokenizer/model identity and optional embedding endpoints require operator
  setup. Local tools can still return source to a remote agent provider.
- External schema-9 graph consumers and direct host Make callers remain a
  separate cutover. Graph seed/shared-publication and reuse-analysis drafts are
  not released capabilities and must not appear as completed value.
- Historical correctness/gate receipts are scoped evidence. They do not prove
  active client adoption or downstream model efficacy.

The most credible product promise today is **bounded, inspectable local tools
that an existing coding agent can actually use**. Better task outcomes and lower
net spend remain hypotheses until matched workflow measurements establish them.
