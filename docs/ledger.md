# The cost ledger: `forge ledger`

This page covers the cost ledger: the tables it writes, the commands that
read transcripts and fill them, the budget ratchet that fails a change when
the numbers regress, retention, the hook that keeps the ledger current, and
the outcome join to landed pull requests. Every spend decision (model
routing, hook budgets, cache policy) needs one instrument: tokens by
category, attributed per turn, rolled up per session, per agent and per
landed PR. `forge ledger` is that instrument; the code lives in
`native/forge/src/ledger/`. For host budget operations, use
`forge ledger budget rollup|audit|report|gate --host <path>`; the separate
per-tier routing table is `forge ledger report`. The design is in
[design/cost_ledger.md](design/cost_ledger.md).

**Model, in one paragraph.** Harness transcripts are the source of truth:
one JSONL file per session, one line per event. The reader streams a file and
reduces it to per-turn summaries (tokens by category, chars by block type);
the rollup turns those into day files under a ledger root,
`<ledger_root>/<table>/<utc-date>.jsonl`, one JSON object per line,
idempotent per key per day (rerunning replaces that session's or hook's
rows for that day, never duplicates them). `agent_rollup` joins sessions to
landed commits through the `Agent:`/`Claude-Session:` trailers; `audit`
ratchets five metrics over a trailing window against a tracked baseline. A
native SessionEnd handler keeps the ledger current without anyone running
make: when a session ends, its transcript is complete and will never change,
so the hook rolls it up then (2 s bound, best-effort to stderr).
`FORGE_LEDGER_DISABLE=1` turns off both that rollup and the daily prune.

## Tables

`<ledger_root>` (explicit `--ledger-root` or env `LEDGER_ROOT`, else
`${XDG_STATE_HOME}/llm-forge/ledger/`, falling back to
`${HOME}/.local/state/llm-forge/ledger/`; an empty or relative value is an
error) holds five tables plus `archive/`, the live cap state under `live/`
([routing.md](routing.md)) and hook telemetry under `telemetry/`.
Day-file names are UTC dates; a session's rows land under the day of its
own timestamps.

### `turn_attribution`

One row per usage-bearing turn: `session_id`, `turn_index`, `turn_uuid`,
`timestamp`, `model`, `input_tokens`, `output_tokens`,
`cache_read_input_tokens`, `cache_creation_input_tokens`,
`bytes_by_block_type` (per-turn char counts; every split field is chars:
`tool_use` counts the serialized `input` JSON plus the tool name, `image`
counts base64 payload chars with URL sources at 0; `thinking` is excluded
from the split per design section 3), `estimated_tokens_by_block_type` (the
turn's billed input tokens redistributed across blocks by byte share,
`thinking` excluded), `estimate_method`, `estimate_error_pct` (see
[Calibration](#forge-ledger-calibrate-step-3): `null` while uncalibrated;
an estimate never travels without its error *or* its named absence).

### `session_rollup`

One row per session: `session_id`, `project` (the transcript file's parent
directory name; for a subagent file, the project directory three levels up,
so `<project>/<uuid>/subagents/agent-x.jsonl` reports `<project>`, not
`subagents`), `first_ts`, `last_ts`, `n_turns`, `n_compactions`,
`total_input`, `total_output`, `total_cache_read`, `total_cache_creation`,
`resend_bytes`, `resend_events`, `harness_session_ids` (every
`session_[a-zA-Z0-9]+` id the transcript itself mentions, the first
`agent_rollup` join key), `commit_subject_digests` (sha256-truncated
digests of the commit subjects this session's `Bash` commands typed:
`git commit -m`, a `-F -` heredoc's first line, `gh pr create --title`;
never the text, and refused outright for subjects shorter than 12
normalized characters; the second `agent_rollup` join key), `models`
(distinct model values, sorted). A subagent row (`agent-<id>`) keeps its
own digest list; the join credits a subagent match to its parent too.

**Subagent identity rule.** Every line of a subagent transcript
(`<session-uuid>/subagents/agent-<17 hex>.jsonl`) carries its PARENT's uuid
as `sessionId`; keying a subagent by that value would collapse every
subagent of one parent into a single row. A subagent's rows therefore key
themselves `agent-<agentId>` (unique per file, from the first line that
carries an `agentId`) and name the parent in `parent_session_id`, with
`is_subagent: true`. All three fields are omitted when unset. The join
dedupes by `session_id`, so each subagent counts as its own session, and a
subagent that alone burns past the cap shows in `agent_rollup.cap_breaches`.

Compaction detection prefers the harness's `isCompactSummary` marker (one per
compaction, unambiguous); the `cache_read_input_tokens` sharp-drop heuristic
only applies to a session with zero markers.

### `hook_rollup`

One row per hook name per telemetry file: `hook_name`, `event`, `n_calls`,
`p50_ms`, `p90_ms`, `total_output_bytes`. Input is the context-telemetry
JSONL the hooks themselves write (see
[Telemetry](#telemetry-context_telemetry)); filed under the day the rollup
command ran.

### `agent_rollup`

One row per agent: `agent_name`, `tier` (substring match over `models`:
`fable`/`mythos` > `opus` > `sonnet` > `haiku` > `glm`, else `unknown`;
disagreement across an agent's sessions is `mixed`), `n_sessions`,
`n_landed_prs`, `total_tokens` (`token_basis: "billed_noncache"` = input +
output + cache_creation; cache_read is billed once, steeply discounted, kept
separately in `total_cache_read`), `token_basis`, `tokens_per_landed_pr`
(`null` when `n_landed_prs` is 0), `cap_breaches` (credited sessions over
`--cap`, default 150000 billed tokens), `join_method` (the strongest evidence
behind any credit: `session_url` > `commit_subject` > `time_window` >
`unjoined`).

Join order, per landed commit: (1) `session_url`: the commit's
`harness_session_ids` intersect a session's own; exact evidence. (2)
`commit_subject`, only when (1) finds nothing: a same-project session
whose `commit_subject_digests` contain the commit subject's digest. The
session that typed a commit holds its subject in a `Bash` tool_use (the
`git commit -m` value, a `-F -` heredoc's first non-empty line, or the
`gh pr create --title` value; a squash-merge's ` (#N)` suffix is stripped
before hashing on the landed side), both sides hash with the same
normalization (`subject.rs`), and only the digest ever crosses the reader
boundary. A subagent row that matches credits BOTH itself and its parent
session (per the subagent identity rule), so a dispatch and the subagent
that typed for it are never split across agent rows. More than one session
holding the same digest (a coordinator and its worker both typing the PR
title) credits all of them and flags the commit `ambiguous`: reported,
not guessed. (3) `time_window`, only when (2) also finds nothing: a
same-project session whose `[first_ts, last_ts]` overlaps
`[merged_at - 6h, merged_at]`, with two restrictions from the real-data
check: a fallback-eligible session must carry no `harness_session_ids` of
its own, and a `glm`-named commit only falls back to a session whose
`models` mention `glm`. More than one overlapping session credits all of
them and flags the commit `ambiguous`. (4) `unjoined`: printed to stderr,
a finding, never hidden by loosening the match. Every step only ever looks
at sessions whose `project` equals this run's `--project`.

### `task_dispatch`

One row per `Agent` tool_use in a *top-level* transcript (nested dispatches,
a subagent dispatching its own subagent, are out of scope until a consumer
needs their parent linkage): `parent_session_id` (the dispatching line's
session), `dispatch_ts`, `tool_use_id`, `agent_id` (the day-file key, from
the matching `tool_result`'s `agentId: <17 hex>` line, `null` when the
result never arrived or named no id), `subagent_type`, `description` (the
only text stored; `prompt` and block content never cross the reader
boundary), `model_requested` (`null` when the call set no model), then the
transcript-side fields, all `null` when unjoined: `model_used` (distinct
model values in the subagent's file, sorted), `tier` (the same tier table as
`agent_rollup`), `n_turns`, `billed_tokens` (`billed_noncache`: input +
output + cache_creation), `total_cache_read`, `over_cap` (billed >
`--cap`), `first_ts`, `last_ts`, and the warn-only fields from
[routing.md](routing.md): `decision` (the routing policy's own
`"allow"`/`"deny"` verdict for this dispatch, `route::Decision::decision`),
`mode` (`"warn"` or `"enforce"`, whichever `FORGE_MODE` the writer
resolved), `applied` (whether that verdict actually changed the live call:
always `true` in `enforce` mode; in `warn` mode, `true` only for a plain
allow with nothing to override, `false` whenever warn mode downgraded a
would-be deny or left a would-be reroute unapplied). All three are `null`
on a row an offline `forge ledger rollup --repo` sweep builds from a bare
transcript, which has no routing verdict of its own to report; only the
`SubagentStop`-triggered `rollup-agent` upsert (below) populates them.
`decision`/`applied` are independent of `over_cap`: one is the routing
verdict, the other the cap fact, and warn mode can downgrade either without
touching the other. The outcome join (below) adds `landed`,
`required_rework` and `ci_red_on_first_push`. An unjoined row keeps its
dispatch fields and nulls the rest: an honest null, never a zero that reads
like a measured empty session. Filed under the day of `dispatch_ts`; a
dispatch with no timestamp is a loud error, not a guessed day.

This is the routing evidence: which tier a dispatch *asked for*
(`model_requested`) vs. which actually ran (`model_used`), at what cost per
dispatch, over cap or not.

### `archive/<year-month>.jsonl`

Retention's landing zone for aged aggregate rows; see
[`forge ledger prune`](#forge-ledger-prune-step-6).

## `forge ledger read`

```
forge ledger read <path>... [--json | --summary] [--kind transcript|telemetry]
```

Parses JSONL files into summaries, streaming line by line so a large
transcript never loads whole into memory. Never panics on a malformed or
truncated line; such lines are counted and reported (`skipped_lines`, with
line numbers). `--json` output is the input the rollups consume. Without
`--kind`, the input kind is detected from the first parseable line: a
transcript line always carries `uuid`; telemetry lines carry a top-level
`event` and none.

## `forge ledger rollup`

```
forge ledger rollup <path>... [--out <ledger_root>] [--repo <path> --project <name>] \
    [--cap <n>] [--since <date> | --last <n>] [--branch <name>] [--no-subagents] [--dry-run]
```

A path may be a file or a directory walked non-recursively for its immediate
`*.jsonl` children, plus each child directory's `subagents/agent-*.jsonl`
(where the harness keeps subagent transcripts); `--no-subagents` skips
those. `--dry-run` prints the rows as JSONL and writes nothing.

`--repo` scans that repository's `git log --first-parent <branch>` (see
[`forge ledger landed`](#forge-ledger-landed-step-4)) and joins it to this
run's `session_rollup` rows into `agent_rollup`; without it `agent_rollup` is
not computed. `--project` (required with `--repo`) is the transcript
directory basename this repo's commits may join against. It has no default,
because guessing wrong either drops every join silently or crosses a
project boundary. One invocation joins exactly one project. A project name
that begins with `-` (every munged path does) needs the `=` form,
`--project=-path-to-host`, or the value parses as a flag. `--cap`,
`--since`/`--last` and `--branch` pass through to the landed scan.

## `forge ledger landed` (step 4)

```
forge ledger landed --repo <path> [--since <date> | --last <n>] [--branch <name>]
```

One JSON row per landed first-parent commit: `sha`, `merged_at` (committer
date, UTC, `YYYY-MM-DDTHH:MM:SSZ`), `pr_number` (trailing `(#N)`
in the subject, `null` when absent), `agent_names` (every `Agent: <name>`
trailer, sorted, deduplicated; a squash commit can carry several),
`harness_session_ids`, `subject_digest` (the subject's digest under the
reader's normalization, `(#N)` stripped; empty when the subject is too
short), `files_changed`, `insertions`, `deletions`.

`--branch` names the integration branch. Default: the ref
`refs/remotes/origin/HEAD` points at, falling back to `main` when a repo has
no origin/HEAD at all, so a repository that integrates on another branch
needs no flag. `--since` accepts `YYYY-MM-DD` (at the current UTC time of
day), an RFC3339 timestamp, or relative intervals such as `7 days ago`; it
does not implement Git's full `--since` syntax.

## `forge ledger calibrate` (step 3)

The rollup's split assumes uniform chars-per-token across block types; this
step measures how wrong that is and ships the bound beside every estimate.
Two halves, split along the network boundary:

```
forge ledger calibrate sample <transcript>... --per-session N --seed S
uv run python -m conductor.ledger_calibrate <sample.jsonl> <transcript>... \
    [--model M] [--sleep-ms 200] [--offline] [--out F] [--cache C]
```

The sampler picks turns deterministically, stratified per *declared*
`session_id`, shapes only. The Python shim re-reads each sampled turn's
API-visible window (messages since the last compaction marker, up to the
turn's own line) and either calls `count_tokens` per block-type group
(**online**; responses cached in a job-local JSON, so a rerun costs zero
calls; without `ANTHROPIC_API_KEY` it prints exactly what is missing and
exits 2; it never fabricates a bound) or computes
`chars_per_token = window chars / billed input` per turn (**`--offline`**:
no network, no SDK, no key).

The result lands in `native/forge/tests/fixtures/ledger/calibration.json`
(`{generated_utc, model, n_turns, per_block_type | null, whole_input_mape |
null, chars_per_token {median, p10, p90}}`), which `rollup.rs` embeds at
build time: a measured `per_block_type` renames every `turn_attribution`
row's `estimate_method` from `byte_proportional_uncalibrated_cpt4` to
`byte_proportional_calibrated_<date>` and stamps the per-block error into
`estimate_error_pct`; a `null` one keeps the uncalibrated label and a `null`
error. A corrupt fixture fails the build rather than silently downgrading.

Transcripts do not carry the system prompt, tool definitions or attachment
records, yet all of it is billed as input, so the offline ratio calibrates
*transcript chars per billed input token* including that overhead. That is
the constant the resend heuristic wants, and why it can sit far below the
naive ~4.

**Rendering rule.** Every estimate is quoted as `± N%` (the MAPE) *only*
when the fixture's `per_block_type` is non-null; while it is null the bound
is stated as **"bound not measured"**, never as a bare figure.

## `forge ledger audit` (step 5)

```
forge ledger audit --ledger-root <dir> --baseline <file> [--window-days N] [--record]
```

Five metrics over a trailing `N`-day window (default 7), recorded or
checked:

| Metric | Direction | Definition |
|---|---|---|
| `median_hook_ms` | lower is better | weighted median of `hook_rollup.p50_ms`, weighted by `n_calls`. |
| `resend_bytes_per_session` | lower is better | mean of `session_rollup.resend_bytes`. |
| `tokens_per_landed_pr` | lower is better | `sum(total_tokens) / sum(n_landed_prs)` over `agent_rollup` rows whose `join_method` is not `unjoined`. |
| `cap_breach_rate` | lower is better | `task_dispatch` rows with `over_cap == true` / rows with a non-null `billed_tokens`. |
| `cheap_tier_rework_rate` | lower is better | `task_dispatch` rows with `tier` in `{haiku, glm}` and `required_rework == true` / rows with `tier` in `{haiku, glm}` and `required_rework` non-null. |

Never rounds a tie up to `PASS`; never invents a value for a metric with no
rows. `cheap_tier_rework_rate`'s denominator is zero for every window until
a `ledger/ci_history/<owner>_<repo>.json` cache file exists (the outcome
join, below): `required_rework` stays `null` on every row until then, and
the command names that specifically on stderr rather than leaving a bare
"no data" line.

| Status | Meaning |
|---|---|
| `PASS` | `value` strictly improved on the baseline. |
| `RATCHET_HELD` | within tolerance (5% at record time) but not improved; a tie is `RATCHET_HELD`, never `PASS`. |
| `REGRESSION` | `value` exceeds `baseline * (1 + tolerance_pct / 100)`. |
| `NO_BASELINE` | no recorded baseline entry for this metric (including a baseline entry recorded as explicit `null`): a metric that has never produced a real value, whether or not this window has data either. |
| `NO_DATA` | a recorded (non-null) baseline exists, but no rows in this window (`value` is `null`): an established metric's live measurement gap. |

`NO_BASELINE` and `NO_DATA` are deliberately distinct: a metric recorded
once with real data and then hitting a data gap is `NO_DATA` (a live break
worth noticing), while a metric that has *never* had a real baseline,
because `--record` wrote `null` for it or because the baseline file
predates it, is `NO_BASELINE` every time, even on a window with no data.
`cheap_tier_rework_rate` is the running example: its baseline is `null`
until a `ci_history` cache is populated, so checks report it as
`NO_BASELINE`.

Overall status ranks
`REGRESSION > NO_DATA > NO_BASELINE > RATCHET_HELD > PASS`; a check exits 0
on `PASS` or `RATCHET_HELD` and 1 otherwise. If *every* row across
`hook_rollup`, `session_rollup` and `agent_rollup` (the three original
tables; `task_dispatch` is not part of this check, see `audit.rs`'s module
doc) is zero, the command fails loud: exit `3`, nothing written, `--record`
included. `--record` is the only way the baseline file
(`ledger/cost_budget_baseline.json`) changes; a metric with no data
at record time is written as an explicit `null` (one stderr line naming it
as debt) rather than recorded as `0` or omitted, so every one of the five
names is always a key in `metrics`. The file also carries `recorded_utc`,
`window` and `ledger_root_sha` (sha256 over every day file read, `task_dispatch`
files included), so a receipt names exactly which rows it was computed from.

### Gate: `forge ledger budget gate`

```sh
forge ledger budget gate --host <path> [--ledger-root <dir>]
```

This emits gate-phase JSON. `NO_DATA` and `NO_BASELINE` are unmeasured states,
not measured regressions. Only an actual `REGRESSION` sets `ok` false. A
command error (for example an invalid host, unreadable ledger or malformed
baseline) remains a refusal and does not become a passing gate result. Gate
uses the same budget defaults and window options as `audit`, but does not roll
transcripts up implicitly.

In candidate review the gate reads the baseline from the commit under review,
so it compares only when your project tracks the file. It holds one operator's
usage: track it when one person or team shares the numbers, and otherwise
ignore it and run `audit` locally. This repository ignores it.

## `forge ledger prune` (step 6)

```
forge ledger prune --ledger-root DIR [--keep-days 90] [--apply]
```

Retention, exactly the design's "Storage" paragraph: daily files older than
the window are retired. `session_rollup`/`agent_rollup` (the aggregates)
are archived first, one JSONL per calendar month under
`<ledger_root>/archive/<year-month>.jsonl`, idempotently (a row already
archived from the same day is skipped; each row gains a `ledger_day` field).
Raw `turn_attribution`/
`hook_rollup` day files are not worth keeping past the window they were
computed to support and are deleted without archiving. `task_dispatch` day
files are not pruned. **Dry-run is the default**: it lists every archive and
delete it would perform and touches nothing; `--apply` is the only way this
command removes a file. `forge hook SessionEnd` also deletes, at most once a
day, the `turn_attribution`/`hook_rollup` day files older than 90 days; it
never archives or deletes the other tables. Non-day filenames inside a table directory are a loud
error, not a skip: that directory is owned by the writer, and anything else
means the layout assumption is wrong.

## Continuous population: the SessionEnd handler (step 6)

`forge hook SessionEnd` re-invokes itself (`current_exe`) as
`forge ledger rollup <transcript_path> [<telemetry dir>]`, bounded by a 2 s
wall clock: the wait happens on a channel and the child is killed by pid on
overrun. Every failure is one stderr line: SessionEnd owns no verdict, so a
ledger problem never changes the hook's exit code. The telemetry directory
(default `<ledger_root>/telemetry/context_telemetry/`, below) rides along
when it exists, which is what populates `hook_rollup` and makes
`median_hook_ms` computable. `FORGE_LEDGER_DISABLE=1` skips the rollup and the
daily automatic prune; the hook still runs its separate session-journal step.

## Telemetry: `context_telemetry`

The hooks' own telemetry (one `HookTiming` JSON line per `forge hook` call:
`timestamp`, `event`, `hook_event`, `tool`, `elapsed_ms`, `delegated`
(always `false`; no event delegates to an interpreter), `ts`; plus
`HookContext` records from the hooks that add context) writes to
`<ledger_root>/telemetry/context_telemetry/events.jsonl`.
`CONTEXT_TELEMETRY_PATH` overrides it (an empty value is an error). Keeping
telemetry under the ledger root means a read-only checkout is never a
hook's write target, and lets the SessionEnd rollup feed `hook_rollup` from
the same root it writes tables to. The file rotates at 10 MiB, five
rotations kept.

## Native budget commands (step 6)

```
forge ledger budget rollup --host HOST [--ledger-root DIR] [--transcripts DIR]
forge ledger budget audit --host HOST [--ledger-root DIR] [--baseline FILE] [--window-days N]
forge ledger budget audit --host HOST --record [--ledger-root DIR] [--baseline FILE] [--window-days N]
forge ledger budget report --host HOST [--ledger-root DIR] [--baseline FILE] [--window-days N]
forge ledger budget gate --host HOST [--ledger-root DIR] [--baseline FILE] [--window-days N]
```

`--host` selects the repository, transcript project and default tracked
baseline (`HOST/ledger/cost_budget_baseline.json`). `--ledger-root` overrides
the state root, resolved as under Tables above. With no explicit
paths, `rollup` reads this host's transcript project under the transcripts
directory (`--transcripts`, else `LEDGER_TRANSCRIPTS`, else
`~/.claude/projects/`) and joins the host's landed commits. It does not
fetch CI history. Pass `audit --record` only to replace the baseline.
`report` prints the cost budget metric table; `gate` prints gate-phase JSON
and rejects only measured regressions. `forge ledger report` is a separate
per-tier routing table.

The `make ledger-rollup`, `make ledger-report`, `make cost-budget-audit` and
`make cost-budget-record` targets are convenience wrappers around these
native operations. `make ci-history` is a separate opt-in cache refresh;
ledger rollup never invokes it.

## Known limits

- **Resend detection is a heuristic, not a measurement**: a turn whose own
  byte total does not exceed the previous turn's yet still pays
  `cache_creation_input_tokens > 0` is counted as re-caching bytes already
  seen; the reader keeps no bytes to prove identity.
- **The token split is byte-proportional and uncalibrated**: billed input is
  redistributed across blocks by byte share at a constant 4 chars/token
  (`cpt4`) while the fixture's `per_block_type` is `null`. The offline
  calibration corrects the constant the resend heuristic wants, not the
  per-block-type split itself: bound not measured until a `count_tokens`
  run.
- **The `time_window` join over-credits long-lived sessions by
  construction**: a session resumed across days overlaps every commit merged
  during its life, so the fallback is restricted to sessions carrying no
  `harness_session_ids` of their own (and `glm` commits to `glm` sessions);
  commits that then match nothing are reported `unjoined` rather than
  credited to a bystander. The `commit_subject` tier sits above it and
  takes most of that load (the session that typed the subject wins over
  every mere time-overlap), but it cannot fix everything: a commit typed in
  a session whose transcript is gone (deleted, or never walked by the
  rollup) has no digest to match, and a subject shorter than 12 normalized
  characters is refused a digest on BOTH sides (`fix` or `wip` matches
  far too much for the join to mean anything), so those commits still fall
  through to `time_window` or `unjoined`.
- **Split-file sessions under-count**: one session id whose transcript log
  spans two physical files becomes two `session_rollup` rows; the
  `agent_rollup` join dedupes by `session_id`, so only one row's tokens
  count (under-count, never double-count). Merging them belongs to
  `rollup.rs`, not the join.
- **Compaction/resend never double-signal**: the sharp-drop heuristic only
  runs when a session has zero `isCompactSummary` markers.
- **Sessions are filed by working directory**: the harness files each
  transcript under a directory named after the session's working
  directory, so a rollup of one repository's transcript directory misses
  sessions that worked on it from another directory.

## The outcome join

`native/forge/src/ledger/outcome.rs::apply()` runs inside `forge ledger
rollup --repo <repo> --project <name>`, right after the `agent_rollup`
commit-join, and fills three fields on every `task_dispatch` row whose
`parent_session_id` is set: `landed: Option<bool>`, `required_rework:
Option<bool>`, `ci_red_on_first_push: Option<bool>`. **Absent the cache
file below, all three stay `null`, never `false`.** The join reads a cache
file instead of calling `gh` live.

### `ci_history` cache schema

One file per repo, `<repo>/ledger/ci_history/<owner>_<name>.json` (the
`owner_name` slug parsed from `origin`'s GitHub remote URL, case preserved,
`.git` stripped: `native/forge/src/ledger/outcome.rs::owner_repo_slug`).
When `repo` has no git metadata, no `origin` remote, or an `origin` that is
not a GitHub URL, that is the same "no data yet" case as the file being
absent, not a hard error.

```json
{
  "fetched_utc": "2026-01-01T00:00:00Z",
  "prs": {
    "12": {
      "branch": "feature/example",
      "first_push_sha": "aaa111",
      "first_push_ci": "red",
      "commits": [
        {"sha": "aaa111", "subject": "feat: first cut",
         "trailers": {"Agent": "glm-worker"}},
        {"sha": "bbb222", "subject": "fix: CI",
         "trailers": {"Agent": "coordinator",
                       "Claude-Session": "https://claude.ai/code/session_01X"}}
      ]
    }
  }
}
```

- `prs`: keyed by PR number as a string (matches `gh pr view --json number`
  and the `(#N)` references in commit subjects).
- `commits`: the **pre-squash** commit list on the PR branch. `git log
  --first-parent main` only ever sees the single post-squash commit, which
  is why this join needs its own cache rather than reading local git
  history.
- `first_push_ci`: `"green"` / `"red"` / `"unknown"`: the check-run
  conclusion for the PR's first pushed commit, before any fix-up commits.
- `trailers.Agent` / `trailers.Claude-Session`: the `Agent:`/
  `Claude-Session:` commit trailers; both optional per commit.

Field derivation in `apply()`:
- `landed`: `true` iff the row's `parent_session_id` matches a
  `CommitJoin` `agent_rollup` already computed for this rollup (the
  session's work is credited to a landed commit); `false` when the cache
  exists but no join was found (an honest negative, not a gap); never set
  at all when the cache file itself is missing.
- `ci_red_on_first_push`: the landed PR's `first_push_ci`, mapped
  `green -> false`, `red -> true`, `unknown -> null`. `null` when the PR
  landed but is not yet in the cache (fetcher lag).
- `required_rework`: `false` when the PR is a single commit; otherwise
  `true` iff any commit after the first carries an `Agent:` trailer whose
  presumed tier ranks strictly above the row's own `tier`. The presumed tier
  is an approximation, not a per-commit measurement: a name containing
  `glm` (any case) counts as `haiku`, any other name as `sonnet` (see
  [roadmap.md](roadmap.md)). The first commit is treated as the dispatch's
  own work; the cache has no other way to say which commit was whose.

### Legacy explicit `ci_history` fetcher

`native/forge` never writes this file, and git ignores it: it is a local
cache. `conductor.ci_history_fetch`
(Python glue over `gh` and local `git`) is the writer, and
`make ci-history` is the entry point:

```
python -m conductor.ci_history_fetch --repo <path> --out ledger/ci_history/<owner>_<name>.json \
    [--since-days N] [--max-prs N] [--dry-run]
```

One `gh pr list --state merged --json number,headRefName,mergedAt` names the
PRs (always with an explicit `--limit`: gh's own default of 30 is not
"all merged PRs", and a PR missing from the cache reads as unknown to the
join); per uncached PR, `gh pr view --json commits,headRefName,number` for
the pre-squash commit list, `gh api .../commits/<first-sha>/check-runs`
for `first_push_ci` (green iff every completed run succeeded, red iff any
failed, else unknown), and one `git fetch origin refs/pull/<n>/head` so each
commit's full message can be read locally. Trailers come from
`git interpret-trailers --parse` on those messages, never a regex, and
absent trailers serialize as absent keys, never empty strings.

**Incremental rule:** a PR already in the cache whose `mergedAt` is no later
than the file's `fetched_utc` is left alone, so a re-run costs one
`pr list` plus whatever is new; everything fetched lands on top under a
fresh `fetched_utc`, written atomically (temp file + rename). Failures are
graded: an unusable environment (no `gh`, unauthenticated, an unreadable
existing file) exits 2 having written nothing; a PR that could not be
resolved is named on stderr while every resolvable PR is still written, and
the run exits 1. Ledger rollup reads any existing cache and never invokes
the fetcher or requires `gh`. `--dry-run` prints the plan (cached PRs left
alone and the calls it would make) without touching `gh`.

A verdict will be `unknown` whenever the PR's oldest commit was never a
branch tip on GitHub: check runs attach to the tip at push time, so a PR
opened by pushing two or more commits at once has no check runs for its
first commit, whatever CI did later.

### `decision`/`mode`/`applied`, and `forge ledger report`'s warn-only columns

`forge ledger report`'s per-tier table ([routing.md](routing.md)) reads these
three fields to report two more rates, each `null` unless the tier has at
least one `mode == "warn"` row (the same "unmeasured is null" rule as
`rework_rate`/`ci_red_rate`):

- `would_deny`: share of a tier's warn-mode rows where `decision == "deny"`
  and `applied == false`: dispatches warn mode let through that enforce
  mode would have denied.
- `would_route`: share of a tier's warn-mode rows where `decision ==
  "allow"` and `applied == false`: dispatches the policy had a model
  opinion on that warn mode left unapplied.

### Row identity: `task_dispatch` is keyed by `agent_id`

`native/forge/src/ledger/agent_upsert.rs` (`forge ledger rollup-agent`, the
`SubagentStop`-triggered upsert in [routing.md](routing.md)) has no access
to the parent transcript, so it never learns the real `tool_use_id` a later
full `forge ledger rollup --repo` sweep would use. It writes a synthetic
`tool_use_id` (`agent-<agent_id>`) into the row as a plain field, but both
this live path and the full sweep (`rollup.rs::build_task_dispatch`, which
learns `agent_id` from the dispatch's `tool_result` `agentId:` line) key
their `task_dispatch` day-file upsert by `agent_id`, the one field they
always agree on. A live row followed by a full sweep of the same dispatch
therefore collapses to exactly one row (`write_day_file`'s supersede-by-key
behavior does the merge; no reconciliation pass is needed).

## Index layout: native memory snapshots

Schema-3 JSONL is the source for workspace memory. Compile it explicitly
with `forge memory build --source memory.jsonl`; native queries never rebuild
or fall back to parsing all vectors. The default artifact is `SOURCE.sidecar`.

Version 2 uses magic `FORGEM02`, a 384-byte little-endian header, a packed f32
row-major matrix and one u64 JSONL byte offset per row. The header binds the
vector space, dimensions, row count, complete source SHA-256 and source device,
inode, length, mtime and ctime. Separate header and payload SHA-256 checksums
detect corruption. Open validates lengths, finite vectors and ordered offsets.

Compilation requires an owned output directory without group/world write bits.
A nonblocking writer lease protects publication; a unique temporary inode is
made read-only, fsynced, atomically renamed, then its directory is fsynced.
Failed builds preserve the old snapshot. Queries use positional reads on a held
source descriptor and check its identity before and after ranking. Replacing a
snapshot does not invalidate readers already holding its mapping.

`forge memory verify` audits the complete source hash. Routine queries use the
source identity stamp and decode only winning rows. Source edits require an
explicit rebuild, and version-1 artifacts must be rebuilt. Mapped inodes must
remain immutable; unconfined same-UID writers and parent directories are
operator-trusted.

See [harness.md](harness.md) for how task briefs use these snapshots.
