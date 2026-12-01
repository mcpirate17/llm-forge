# End-to-end agent evaluation

## Question
Does adding Forge improve verified task outcomes, time, tokens or cost compared
with the same agent without Forge? This is a proposed experiment, not a result.

## Protocol
Pin public permissively licensed repositories and tasks with independent
acceptance tests: signature discovery, cross-file navigation, precise bug fix,
long-running command/reconnect and context-heavy work. Define prompts, tests,
time budgets and stopping rules before testing. Hold out evaluation tasks.

Pair baseline and Forge runs using identical model, client, settings, approval
scope, starting tree, hardware and task. Record exact Forge version/config.
Randomize order, repeat trials, separate cold/warm caches and include setup/index
time and cost. Do not widen permissions or select a weaker baseline.

Record actual tool calls, successful and refused results, failures, timeouts
and incomplete runs. A launched adapter is not tool adoption.

| Metric | Definition |
| --- | --- |
| Verified success | Independent acceptance tests pass in budget |
| Token use | Provider usage or labelled tokenizer estimates |
| Cache use | Cache reads/writes and billing semantics |
| Wall time | Task start to verified stop; setup reported separately |
| Cost | Actual billed usage or labelled estimates |
| Reliability | Invalid edits, retries, failed tests and recovery events |
| Adoption | Actual successful/attempted/refused Forge calls |
| Context quality | Required facts retained and significant omissions |

Publish paired task-level results, uncertainty, redacted raw measurements,
acceptance checks and reproducible commands. Report all attempts and successful
pairs separately; never hide failures. Treat small samples as exploratory.
See [component evidence](benefits.md) and [performance](performance.md).
The live evaluation harness and experiments remain implementation work.
