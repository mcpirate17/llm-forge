# Routing policy: which tier an `Agent` dispatch gets

This page covers how forge decides, from an `Agent` call's `subagent_type`,
`description` and any requested `model`, which model tier the dispatch may
run at; how the `PreToolUse` hook applies that decision; how the live token
cap stops a subagent that runs over; and how warn-only and standalone modes
change both. The ledger that records every dispatch is described in
[ledger.md](ledger.md).

## Policy table

The policy is data in `ledger/routing_policy.toml`, embedded at build time
via `include_str!` (`policy_version = "2026-10-19.1"`).
`tier_order` ranks the tiers cheapest to priciest: `haiku < sonnet < opus < fable`.

| class | matched by | tier | cap_tokens |
|---|---|---|---|
| explore | `subagent_type` in `{Explore, claude-code-guide, statusline-setup}`, or description starts with `clerical:` | sonnet | 150000 |
| general | `subagent_type` in `{general-purpose, claude}`, or absent/unknown | sonnet | 150000 |
| design | `subagent_type == Plan`, or description starts with `design:` or `rust:` | opus | 150000 |
| inherit | `subagent_type == fork`, or requested model `fable`/`inherit` | **deny** unless description contains `justify:` | 150000 |

The `inherit` class is checked first. The other classes are then tried in
table order, by `subagent_type` and then by description prefix. A
`subagent_type` that is absent or unknown, with no matching prefix, falls to
`general`, and the reason names the fallback. A requested `model` above the
matched class's tier is denied unless the description contains `justify:`
anywhere; a model at or below the class tier is allowed exactly as
requested. A requested model that is not in `tier_order` ranks above every
tier, so it is denied unless justified. `inherit`-class dispatches have no
tier of their own: a `fork` or an explicit `fable`/`inherit` model has no
cost ceiling, so they are denied unless justified.

### Deny messages

Deny reasons name the class, why it matched, the policy's tier for that
class, and the exact edit that clears it. The exact strings, kept in sync
with `route.rs` by `tests/routing_docs_sync.rs`:

```
class general (subagent_type matches the class); requested model opus exceeds policy tier sonnet. To pass: add model: "sonnet" or prefix the description with 'justify: <reason>'.
```

```
class inherit (subagent_type matches the inherit class); policy tier is deny. To pass: prefix the description with 'justify: <reason>'.
```

## `forge route`

The pure decision function, `route(policy, &AgentInput) -> Decision`, as a
subcommand for scripts and tests:

```
forge route --subagent-type general-purpose --requested opus --json
```

`--json` prints one object with `class`, `model`, `cap_tokens`, `decision`,
`reason` and `policy_version`; without it the command prints one line,
`allow|deny class=... model=... cap_tokens=... reason="..."`. Exit codes:
0 allow, 1 deny, 2 error. `--policy PATH` replaces the embedded table. A
malformed embedded or `--policy` table exits 2; it never allows silently.

## The dispatch-seam probe

The harness does not document two things the routing hook depends on:
whether a `PreToolUse` hook's `updatedInput` changes the `Agent` tool's
resolved `model`, and what identity fields a `PreToolUse` hook sees for a
tool call made inside a running subagent. Both were probed with a temporary
hook rather than assumed.

### Verdict A: `updatedInput.model` **takes**

With the coordinator on sonnet and an `Agent` call that named no model, a
hook that returned `updatedInput` with `model: "haiku"` put every assistant
row of the subagent's own transcript on haiku. Routing therefore needs no
per-class `.claude/agents/*.md` files; the `PreToolUse` hook is the only
routing mechanism.

**Does `updatedInput` patch or replace `tool_input`?** It **replaces the
whole `tool_input` object**. A bare `updatedInput: {"model": "haiku"}` made
the dispatch fail its own schema validation (`description` and `prompt`
missing). `updated_input_with_model` in `route.rs` therefore clones the
original `tool_input` and overrides only `model`, so
`subagent_type`/`description`/`prompt` ride along. In enforce mode
`hook_outcome_for_agent` returns `updatedInput` only when the call named no
model and the policy has one to set; it never overrides an explicit
request. Every enforce-mode allow also carries the `additionalContext` line
`forge route: <class> -> <model> (policy <version>)`.

### Verdict B: a hook inside a subagent sees the **parent's own** session identity, plus `agent_id`

A `PreToolUse` payload for a `Bash` call made by a subagent has this shape
(ids made up):

```json
{"agent_id":"a0123456789abcdef","session_id":"3f2b8c1e-5d4a-4e7b-9c6f-1a2b3c4d5e6f","tool_name":"Bash","transcript_path":"~/.claude/projects/<project>/<session>.jsonl"}
```

`session_id` and `transcript_path` are the **coordinator's own**, the
top-level session file, while `agent_id` names the subagent. A hook can tell
*that* a call happens inside a subagent and *which* one, but cannot read
that subagent's transcript from `transcript_path`; it has to derive
`<dirname(transcript_path)>/<session_id>/subagents/agent-<agent_id>.jsonl`.
The join key for "which dispatch is this a child of" is `agent_id`.

## Enforcement

Routing decides a dispatch's tier when it starts. The live cap check watches
the dispatch while it runs, and `SubagentStop` finalizes its ledger row.

### Which branch of live cap enforcement shipped, and why

Verdict B settled this: a `PreToolUse` fired inside a running subagent
carries the **parent's** `session_id`/`transcript_path` and a populated
`agent_id`, and no field points at the subagent's own transcript.
`native/forge/src/cap_enforce.rs` therefore ships the **derived-path
branch**: for any `PreToolUse` whose payload carries a non-empty `agent_id`,
it derives the subagent's transcript path (`subagent_transcript::derive`)
and reads it incrementally. A payload with no `agent_id` (any call outside
a subagent) returns without reading a file. The ledger root is resolved
from the environment before that, though: if it cannot be resolved (an
empty `LEDGER_ROOT`, or no usable `XDG_STATE_HOME`/`HOME`), every
`PreToolUse` is denied with `Cannot resolve cap state: ...`, even with
`FORGE_CAP_DISABLE=1`.

State lives at `<ledger_root>/live/<agent_id>.json`: the byte offset
already read, the running `billed_total` (input + output + cache_creation,
cache reads excluded, the same basis as `agent_rollup`), and the `warned`
and `deny_warned` flags so each notice fires at most once. The whole check
(state load, incremental read, route lookup, state save) is bounded to
200 ms wall clock; on overrun the partial read is still saved and the call
is allowed with one stderr line, so a slow disk never manufactures a
denial.

The class and cap come from the matching `task_dispatch` row for that
`agent_id` (its `subagent_type` and `description`) when one exists on disk;
otherwise from `forge route` on the payload's own `agent_type`. If the
embedded policy cannot be parsed at this point, the call is allowed.

### Exact deny/warn messages

At 80% of the class cap, once per agent, the call is allowed with an
`additionalContext` warning:

```
at 80% of the 150000 token cap for class general (120000 billed): consider wrapping up soon
```

Over the cap, the call is denied outright:

```
over the 150000 token cap for class general (162345 billed): stop, write your final report now; the parent will re-dispatch what is left
```

Both interpolate the resolved `cap_tokens`, `class`, and the state's current
`billed_total`, never a hardcoded number.

Warnings add context after the matching native guards run; they do not
override a command denial or skip claim checks. Over-cap denials stop the
call before any guard runs.

### `SubagentStop`: finalizing the row

`native/forge/src/subagent_stop.rs` handles `SubagentStop` in
`dispatch.rs::run_hook`. Every failure is one stderr line, never a
propagated error: this hook owns no verdict and must never block the
harness.

1. Reads the payload's `agent_id` and `agent_type`, and takes the
   subagent's transcript from the payload's `agent_transcript_path` when
   present, else derives it as the live check does.
2. Runs `forge ledger rollup-agent <transcript> --agent-id <id>
   [--subagent-type <type>]` as a child bounded to 2 s, over that one
   transcript only, never the whole session tree that `SessionEnd`'s
   rollup walks. `FORGE_LEDGER_DISABLE=1` skips this step.
3. `rollup-agent` upserts the matching `task_dispatch` row with final
   `billed_tokens`, `tier`, and `over_cap = billed_tokens > cap_tokens`
   (cap resolved via `forge route` on `subagent_type`/`description`). A
   second `SubagentStop` for the same agent rewrites the same row.
4. Deletes `<ledger_root>/live/<agent_id>.json`, whether or not the rollup
   succeeded: the agent has stopped, so there is no cap left to enforce.

**Row identity** (also in [ledger.md](ledger.md)): `rollup-agent` cannot see
the parent transcript, so it never learns the real `tool_use_id` a later
full `forge ledger rollup --repo` sweep would record. It writes a synthetic
`agent-<agent_id>` into the row's `tool_use_id` field only; the day-file
upsert is keyed by `agent_id`, the one field both paths agree on. A live row
followed by a full sweep of the same dispatch collapses to one row.

### Escape hatches

`FORGE_LEDGER_DISABLE=1` skips the ledger rollups (the escape hatch for a
broken ledger root); it does not affect the live `PreToolUse` cap check.
That check has its own hatch, `FORGE_CAP_DISABLE=1` (`cap_enforce.rs`),
which returns a bare no-op however far over cap the subagent is, without
touching the rollups. All three:

| Variable | Skips |
|---|---|
| `FORGE_ROUTE_DISABLE=1` | routing (`forge route`, `PreToolUse`'s `additionalContext`/`updatedInput`) |
| `FORGE_LEDGER_DISABLE=1` | the `SessionEnd`/`SubagentStop`-triggered ledger rollup |
| `FORGE_CAP_DISABLE=1` | the live `PreToolUse` cap check only (`cap_enforce.rs`) |

## How the gate ratchets routing

`forge ledger audit` (and `make cost-budget-audit`) ratchets two routing
numbers the same way it ratchets `median_hook_ms`,
`resend_bytes_per_session` and `tokens_per_landed_pr` ([ledger.md](ledger.md)):

| Metric | Direction | Definition |
|---|---|---|
| `cap_breach_rate` | lower is better | `task_dispatch` rows with `over_cap == true` / rows with a non-null `billed_tokens`: how often a dispatch was billed past its class cap despite the live deny path. |
| `cheap_tier_rework_rate` | lower is better | rows with `tier` in `{haiku, glm}` and `required_rework == true` / rows with `tier` in `{haiku, glm}` and `required_rework` non-null: whether cheap-tier work stays cheaper once rework is counted. |

Both live in `native/forge/src/ledger/audit.rs` and follow the same status
rules (`PASS`/`RATCHET_HELD`/`REGRESSION`/`NO_BASELINE`/`NO_DATA`).
`cheap_tier_rework_rate` depends on the outcome join: `required_rework` is
`null` on every row until a `ci_history` cache exists (written by
`make ci-history`, see [ledger.md](ledger.md)). A baseline recorded without
that cache holds an explicit `null` for the metric, which reads as
`NO_BASELINE` on every check, not as a `NO_DATA` regression.

## Warn-only mode and standalone install

Two environment levers, read fresh by each process, let you install forge
where you want to see what routing and cap enforcement *would* do before
they change behaviour, or where only the routing and cap events should run.

### `FORGE_HOOK_STANDALONE=1`: only `PreToolUse` and `SubagentStop`

`dispatch.rs::run_hook` checks this first. Set, every event other than
`PreToolUse` and `SubagentStop` exits 0 with no output. For an `Agent` call
the hook runs only the routing outcome (`route::hook_outcome_for_agent`);
without standalone it also runs the code-review-graph refresh report. `Bash`,
`Read` and edit calls still go through forge's native guards, and the live
cap check runs on every `PreToolUse` in both modes.

### `FORGE_MODE=warn` (default `enforce`)

An unset `FORGE_MODE` means `enforce`. Any value other than `"warn"` or
`"enforce"` prints one stderr line
(`forge: FORGE_MODE="<value>" is neither "warn" nor "enforce"; behaving as enforce`)
and behaves as `enforce`, so an unrecognized value never relaxes
enforcement. `forge hooks install` writes `FORGE_MODE=warn` into each hook
command unless given `--mode enforce`.

**Forge never approves a command** (`hook_protocol.rs`), in either mode. A
command that passes the guards gets no `permissionDecision`, so the client
still asks when its own settings say to. The exception is a routed agent
dispatch whose model Forge fills in, which the client applies as an allow.

**Guards** (`warn_mode.rs`): a denial from the claim, graph-use, whole-file
read, current-work, search-bounds or raw-pip guard becomes
`additionalContext: "forge warn-only: not blocked, continuing -- <reason>"`,
shown once per kind and session. The answer carries no `permissionDecision`,
so the client's own permission prompts still apply. Four shell commands keep
blocking in both modes because their damage cannot be undone: force push,
`git reset --hard`, `git clean`, and recursive deletes outside the project.
A malformed hook payload is also still refused.

**Routing** (`route::hook_outcome_for_agent`): a verdict that would deny
the dispatch instead allows it, with
`additionalContext: "forge warn-only: would deny -- <reason>"`; a verdict
that would set the model instead allows the call unchanged (no
`updatedInput`), with
`additionalContext: "forge warn-only: would route <subagent_type> to <model> (class <class>)"`;
a plain allow with nothing to change stays silent. The dispatch's
`task_dispatch` row still carries the computed `decision` (`"allow"`/`"deny"`)
plus `mode` and `applied` ([ledger.md](ledger.md)); `applied` is `false`
whenever warn mode left the verdict unapplied.

**Live cap enforcement** (`cap_enforce.rs`): an over-cap verdict that would
deny the call instead allows it, once per agent, with
`additionalContext: "forge warn-only: would deny -- over the <cap> token cap for class <class> (<billed> billed); continuing, this dispatch is recorded as over_cap"`.
The enforce-mode text tells the agent to stop and write its report; the
warn text must not, or the notice enforces by suggestion. The
`deny_warned` flag in the live state silences every call after the first.
The 80% warning and the `over_cap` fact on the `SubagentStop` row do not
depend on `FORGE_MODE`; warn mode only downgrades what would have been a
hard deny.

## Installing

```
forge hooks install --host <project-root>
```

This writes an entry for each of forge's hook events, prefixed with
`FORGE_MODE`, and keeps every other entry in the settings file. Add
`--standalone` only to try routing and caps by themselves: it writes just
`PreToolUse` (matcher `.*`) and `SubagentStop`, with
`FORGE_HOOK_STANDALONE=1`, and leaves out output trimming. Status,
uninstall, the backup file and the switch from warn to enforce are in
[install.md](install.md).
