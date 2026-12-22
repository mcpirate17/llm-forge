# Context and structured output

How llm-forge cuts input and output tokens without calling a model: `forge context compose`, `tools`, `tokens`, `compact`, `recover`, `prompt`, `report` and `telemetry`; the code-inspection preflight in `forge hook`; and `forge schema` (`validate`, `grammar`, `serve`) for structured output. Measurements: [performance](performance.md).

## Bounded hook context

Hook output is budgeted by `HOOK_CONTEXT_MAX_BYTES` (default 16000, minimum 512). Duplicates are dropped, stable instructions come first, the rest are ordered by priority, and whole optional fragments are omitted rather than cut. Omitted fragments are written atomically as JSON under `CONTEXT_FRAGMENT_DIR`, or `$LEDGER_ROOT/context_fragments` (default `${XDG_STATE_HOME:-$HOME/.local/state}/llm-forge/ledger/context_fragments`); the injected marker lists their content hashes.

Required fragments (categories `instructions`, `policy`, `blocker`, `approval`, `error`, or `protected: true`) always survive and may exceed the budget; the response says so. If a spill write fails, the original context is kept.

A hook can emit `hookSpecificOutput.contextFragments` instead of `additionalContext`: objects with a string `content` and optional `id`, `version`, `category`, `priority`, `protected`.

Compose a saved array directly:

```sh
forge context compose --fragments fragments.json --spill-dir /path/to/spill --max-bytes 8000
```

The JSON result has the composed text, byte counts, omitted hashes and an overflow flag. Exit 2 means required context or recovery metadata exceeded the budget. `--max-tokens` is a conservative UTF-8-byte bound, not a tokenizer count.

## Deferred tool definitions

`forge context tools` searches an MCP `tools/list` snapshot (or plain tool array) and returns only what you ask for:

```sh
forge context tools --catalog tools.json --query graph --detail names
forge context tools --catalog tools.json --query graph_context --detail schema --max-bytes 8000
```

`--detail` is `names`, `summary` (adds descriptions) or `schema` (whole definitions); default `names`, `--max-results` 20. Output is deterministic and capped by `--max-bytes`; conflicting duplicate names are rejected, and omissions and incomplete MCP pagination are reported.

This is an adapter primitive: running it does not change any client's MCP catalog; the harness must expose discovery and fetch the selected schemas.

## Exact token counts and recoverable compaction

The tokenizer config points at a local Hugging Face `tokenizer.json`:

```json
{"path":"/path/to/tokenizer.json","tokenizer_sha256":"<hex>","model_sha256":"<hex>","add_special_tokens":false}
```

- Both hashes must be nonzero. The file must be a regular non-symlink file of at most 128 MiB, SHA-256 verified before parsing. Input is at most 1 MiB. Only BPE artifacts are accepted.
- Counts cover the exact supplied text only: chat templates, role framing and generation reserve are excluded unless already rendered into it.

```sh
forge context tokens --tokenizer tokenizer-config.json --input prompt.txt --ids
forge context compact --tokenizer tokenizer-config.json --request context.json --spill-dir /path/to/recovery
forge context recover --spill-dir /path/to/recovery --sha256 HASH
```

A compact request is ordered `entries` (`id`, `kind` such as `instructions`, `text`, `tool_call`, `tool_result`, `code`, `log`, `diff`) with `content`, plus `max_tokens`, `max_bytes`, `reserved_tokens` and `keep_recent`.

Entries stay chronological with unique IDs. Tool messages need an `exchange` ID, a result following its call; groups are kept or dropped whole. The newest `keep_recent` groups and all `instructions`, `policy`, `approval`, `error` and protected entries are kept.

If everything fits, the output is byte-exact and nothing is written. Otherwise forge first persists the whole original request, then reduces deterministically:

- `code` entries need an explicit language; function bodies are folded and signatures kept. A parse failure keeps the original and reports an error.
- `log` entries keep recognized compiler and Cargo JSON diagnostics, nearby source lines and a short tail; unknown formats are never assumed successful.
- `diff` entries keep headers and changed lines; the result is not an applicable patch.

Old optional groups are evicted until byte and exact-token budgets fit. Projections are context only; never execute them. If required content plus recovery metadata cannot fit, `protected_overflow` is true and the CLI exits 2 with the output and counts; resolve it before sending to a model.

Recovery store: `--spill-dir` must be an absolute, owned, mode-0700 directory. Artifacts are immutable mode-0400 JSON named by full SHA-256 and verified on read. Limits: 256 entries, just under 1 MiB of content, 8 MiB per artifact; the store holds 256 MiB and 4096 files by default (`--store-bytes`, max 4 GiB). Nothing is deleted automatically. Quota, write or checksum failure returns an error, never a reduced projection.

The persistent harness exposes `context_count`, `context_compact`, `context_recover` (`sha256`, `offset`, `limit` 1..65536 bytes; base64 chunks with next offset and EOF) and `context_prompt` when the operator policy has a `context` capability: the tokenizer config plus `max_input_bytes` (cap 256 KiB), `max_tokens` (cap 262144) and `recovery_bytes`.

## Prompt contracts and literal retention

`forge context prompt --request request.json` inspects supplied task text without a model:

```json
{"mode":"plan","prompt":"# Objective\nFix the planner.\n# Constraints\nDo not change the source set.\n","constraints":["Preserve unrelated changes."],"max_output_bytes":8192}
```

| Mode | Returns |
|---|---|
| `inspect` | Ordered byte spans, hashes and categories of recognized sections and requirement lines; not the prompt text |
| `suggest` | Adds optional clarification questions where no evidence was recognized; not a claim that anything is missing |
| `plan` | Adds an ordered checklist and an execution contract holding the prompt and your constraints verbatim, in order; not scheduling or authorization |
| `compare` | Needs a nonblank `candidate`; reports literal containment for the whole prompt, each constraint and each non-objective evidence span |

A literal match does not prove semantic preservation or correctness: a quoted or contradicted requirement still matches. Objective and opaque spans have no individual check.

The lexer recognizes Markdown headings and colon labels (objective, constraints, acceptance, verification, performance) and prefixes such as `must`, `do not`, `never`; fenced, blockquote and quote-leading lines are opaque. It is not a natural-language parser, and caller constraints are provenance, not higher-priority policy.

Requests reject unknown fields, `candidate: null`, a candidate outside compare mode and blank input. Limits: 512 KiB request, 64 KiB total text, 32 constraints, 256 spans; `max_output_bytes` 512 bytes to 256 KiB. Overflow refuses rather than truncating protected content.

## Actual model usage

```sh
forge context report /path/to/context-events.jsonl --json
```

Besides byte and tool-overhead summaries, `model_usage` reports provider-supplied input, output, cached-input, cache-creation and reasoning tokens.

- Unknown counters stay null with per-field coverage counts; cache and reasoning subsets are not double counted; byte estimates never become model tokens; total-only usage goes to `reported_total_tokens`.
- IDs are hashed; prompt and response text are never collected. Records with the same provider/session/request identity reconcile by maximum; unkeyed records are reported separately.
- Cost per validated task is null when counters or identities are missing.

Telemetry: `forge context telemetry record` (one PostToolUse object on stdin), `hook-context --hook NAME` (echoes stdin unchanged, then records metadata only, never message or tool bodies) and `summary [PATH ...] [--json]` (at most 32 regular files, 10 MiB each, 64 MiB total; defaults to the active log, so pass rotated files explicitly). Stdin over 1 MiB is rejected; malformed input is still echoed, then exits nonzero.

## Code inspection preflight

The Bash guard in `forge hook` ([harness](harness.md)) rejects oversized `rg`/`grep` discovery before it runs, with a retry instruction; a Codex `exec_command` gets the same check. Directory-wide discovery needs one output bound of at most 80 lines across the whole command (a per-file `rg -m` is not one), and must not hide failures. For optional searches, treat only `rg` status 1 as no matches and bound output with `sed -n '1,80p'` rather than `head`, which can SIGPIPE under `pipefail`. Graph queries ([search](search.md)) are the cheaper route to symbols and callers.

## Structured output: `forge schema`

`forge schema` compiles a bounded JSON Schema profile in Rust and checks tool-call arguments with no model, Python or GPU. The library exports `forge::tool_schema::{CompiledSchema, ToolRegistry, ValidatedCall}`.

```sh
echo '{"path":"src/main.rs","limit":20}' | forge schema validate --schema inspect.schema.json
forge schema grammar --schema inspect.schema.json > inspect.gbnf
```

where the schema is `{"type":"object","properties":{"path":{"type":"string"},"limit":{"type":"integer","minimum":1}},"required":["path"],"additionalProperties":false}`.

`validate` reads `--input FILE` or stdin. Success prints `valid:true`, `repaired` and the exact JSON. Invalid data prints `valid:false` with an error code and byte offset and exits 1; a bad schema or I/O failure exits 2. `--repair-fences` strips one sole Markdown JSON fence (LF endings) and validates the content; nothing else is altered.

For a catalog (`{"tools":[{"name","description","inputSchema"}]}`), `grammar --catalog` emits one grammar and `serve` checks calls:

```sh
printf '%s\n' '{"name":"inspect","arguments":{"path":"src/main.rs"}}' |
  forge schema serve --catalog tools.json
```

`serve` compiles the catalog once and answers one JSONL call per line with a `valid` field. A bad or non-UTF-8 line, or one over 1 MiB, gets an error response and the next line still runs; exit status reflects transport only.

Unknown tools, extra envelope fields and stringified argument objects are rejected. **Nothing is executed.** Host dispatchers do not use this boundary automatically; host permission checks still apply.

### Supported schema profile

- Every node has one explicit string `type` (object, array, string, number, integer, boolean, null). Objects need `additionalProperties:false`, with `properties` and `required`. Arrays need one `items` schema and take `minItems`/`maxItems`. Strings take `minLength`/`maxLength`, `enum` and `const`. Numbers take inclusive `minimum`/`maximum`, compared exactly in decimal; `integer` accepts `1.0` and `1e2`.
- `$schema`, if present, must be 2020-12. `title`, `description`, `default`, `examples`, `deprecated` are annotations only.
- Everything else fails registration, including `$ref`, `oneOf`/`anyOf`, `pattern`, `format`, `multipleOf`, schema-valued `additionalProperties` and type unions.

Limits: 1 MiB per input, schema or catalog; nesting depth 32; 4,096 nodes per schema; 128 properties per object; 256 tools per catalog; 256 string enum choices of at most 4,096 bytes; explicit string and array length bounds at most 4,096.

### Grammar contract

`grammar` emits llama.cpp GBNF with sorted object fields; whitespace is spaces and tabs so a call fits one JSONL line. Length and string-enum constraints are included. It is a generation aid, not validation: numeric bounds are not enforced (numbers use canonical integer syntax, at most six exponent digits). Always validate the complete response before dispatch, even when the backend claims constrained decoding.
