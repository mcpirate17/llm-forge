# Search and retrieval

How an agent finds the right file, symbol or note without reading the whole repository. This page covers `forge code` (definitions, references, body folding, hash-checked edits), `forge code-index` (BM25 and vector indexes), `forge embedding-broker` and the embedding configuration, `forge graph` (local code graph and bounded context), `forge graph-test-select` (graph-based test selection), and retrieval over a project's own notes with `forge memory`, `forge cards` and `forge notes`.

## What needs a model

| Feature | Needs an embedding model / local server? |
|---|---|
| `forge code` (all subcommands) | No |
| `forge graph` (all subcommands) | No |
| `forge graph-test-select` | No (needs a Python interpreter only for selected pytest or contract tests) |
| `forge notes` (FTS5 search, table listing) | No |
| `forge code-index plan`, `build`, `status` | No (`build` imports vectors you computed elsewhere) |
| `forge code-index query` with `vector: null` | No (BM25 only) |
| `forge code-index refresh`, hybrid or semantic `query` | Yes: a pinned Ollama-compatible embedding server |
| `forge memory ingest`, `forge memory search`, `forge cards build`, `forge cards search` | Yes: same pinned embedding configuration |
| `forge memory build`, `query`, `verify` | No: they work offline from a prebuilt JSONL and a task-bound query vector |
| `forge embedding-broker` | Serves embeddings; it forwards to a backend (default Ollama) |

No command downloads a model. Only `embedding-broker` can start a server (the default local Ollama).

## Source definitions and folding: `forge code`

```sh
forge code --root /path/to/host inspect src/lib.rs --symbol parse
forge code --root /path/to/host fold src/lib.rs
forge code --root /path/to/host context src/lib.rs --symbol parse --json
```

- `inspect` reports definitions, signatures, scopes, references and dependency spellings for one file. Rust, Python, C, C++, JavaScript, TypeScript and TSX are supported; `--language cpp` selects C++ for a `.h` header. `--symbol` takes a simple or scope-qualified name, and every ambiguous match stays visible. Responses carry byte offsets, one-based lines and the source SHA-256.
- `fold` replaces function bodies with syntactically valid stubs and marks the result `context_only`. It never writes the file.
- `context` combines a source projection (signatures) with optional graph relationships for Python and Rust files. Markdown is the default; `--json` returns the file digest, projection format, symbols, callers, callees and explicit graph status. `--no-graph` skips the graph database. `--expected-hash SHA256` (from an earlier result) refuses a continuation if the file changed.
- These are syntax facts, not type-checked resolution.
- Limits: source 1 MiB; `context` output 4 MiB. Exceeding a bound fails without partial output. `inspect` and `fold` take `--max-bytes` (default 32768); `inspect` also takes `--max-results` (default 100). Oversized parse trees or slow parses are rejected, not silently truncated.

### Transactional edits

`forge code patch --request REQUEST.json` prepares an edit and changes nothing. Add `--apply` to commit it.

```json
{"path":"src/lib.rs","expected_sha256":"<current file SHA-256>",
 "edit":{"kind":"replace","search":"return 42;","replacement":"return 43;","expected_matches":1}}
```

- The other edit kind is `{"kind":"unified_diff","patch":"...","max_offset_lines":0}`.
- Preparation rejects a stale hash and validates the result with the language grammar or a JSON/TOML parser (other extensions: UTF-8 only, labelled `utf8_text`). Passing validation does not prove the code compiles; run the tests.
- Applying takes an advisory lock, rechecks the file, keeps the old bytes as a Git blob under `refs/forge/undo/<blob>`, and replaces the file atomically with permissions preserved. It needs an ordinary local `.git` directory and refuses multiply linked files and symlinks.
- Undo with `forge code restore FILE --expected-hash CURRENT_SHA256 --git-snapshot BLOB`, then repeat with `--apply`. Restore also needs the current hash and keeps the version it replaces. No Git executable is needed.

## Code indexes: `forge code-index`

An index is an immutable, source-bound snapshot combining SQLite FTS5 BM25 with optional vectors (exact cosine or HNSW). It lives in an index directory you choose: owned by you, mode 0700, outside the source root. Files added after the last refresh are absent until the next one.

| Subcommand | Purpose |
|---|---|
| `plan` | Report file and chunk counts, byte totals and syntax errors for a source scope. No model call, no index written. |
| `refresh` | Extract, embed and atomically publish a new generation. Needs the embedding server. |
| `build` | Import a JSONL of vectors you computed elsewhere. |
| `query` | Search a snapshot from a request JSON file. |
| `status` | Verify checksums and print the current generation's identity. |

### Plan and refresh

`plan` takes `--options OPTIONS.json` with `paths` (explicit relative paths), `chunk_bytes` (128..16384) and `max_source_bytes` (at most 1 GiB), plus optional `allow_syntax_errors`. Duplicate, traversal and non-normalized paths fail. Chunks follow AST symbol boundaries, then line boundaries. Syntax errors in a recognized language fail unless `allow_syntax_errors` is true (the file is then split by lines).

`refresh --index DIR --source-root ROOT --config REFRESH.json [--force-reembed]` takes `sources` (the plan options), `embedding` (see below), optional `batch` (`max_inputs` 1..32, `max_bytes` up to 65536; defaults 32 and 65536), optional `graph` (HNSW settings) and `deadline_seconds` (1..3600). The report lists the manifest, source bytes, diagnostics, `reused_rows`, `new_rows`, batch count and input tokens.

- Rows are reused only when the prior generation verifies and path, source SHA-256, span, text and space all match; a fully reusable refresh makes no model request. `--force-reembed` recomputes everything. Generations made by `build` are re-embedded on their next refresh.
- A chunk larger than the model context is an error, not a silent cut.
- Source hashes are rechecked before publication; drift aborts it. The deadline is cooperative outside HTTP: a single filesystem or SQLite call is not interrupted.

### Import with `build`

Input is JSONL: one header, then exactly `rows` records sorted by `(path, start_byte, end_byte)`, unique.

```json
{"version":1,"rows":1,"space":{"dimension":2,"model_sha256":"<64 hex chars naming the embedding recipe>"}}
{"path":"src/lib.rs","source_sha256":"<file SHA-256>","start_byte":0,"end_byte":120,"vector":[0.1,0.2]}
```

Spans are UTF-8 boundaries of at most 16 KiB. Text is always read from the source root, never taken from the file. `build` cannot tell whether the numbers came from the named model, so `model_sha256` must be truthful. An optional header `config` sets HNSW neighbors (default 16), construction ef (default 200) and seed.

### Query

```sh
forge code-index query --index /path/to/index --source-root /path/to/host --request query.json
```

```json
{"text":"persistent terminal","vector":null,"space":null,"mode":"exact","limit":10,"candidates":100,"ef":160}
```

- `vector` and `space` come together, or both null for BM25 only. A vector's space must equal the index's space.
- `mode` is `exact` (default) or `hnsw`. Require `limit <= candidates <= ef <= 4096`, `limit` 1..100. Text is at most 4 KiB and 64 terms; FTS operators are quoted, never executed.
- BM25 and vector candidates are merged, reranked by exact cosine, then fused by reciprocal rank (constant 60). Results include cosine and lexical rank.
- Every hit is reread from current source and must match its indexed hash; changed or unreadable files are dropped and counted (with up to four read-error details). Budgets: 64 MiB of source reads per query, response under 1 MiB; exhaustion and truncation are explicit flags. Fewer than `limit` hits can also mean stale files.
- HNSW is approximate and can lose whole neighborhoods; keep `exact` unless you have measured recall on your own embeddings.

### Storage and concurrency

Each publish writes a new generation, then atomically replaces the `current` pointer; readers lease a generation, so a refresh never changes what they have mapped. A busy lock is a retryable error; a failed build leaves `current` untouched. Limits: 1,000,000 rows, 8,192 dimensions; little-endian host.

The harness `code_search` tool queries named `code_indexes` from the operator policy (kind `lexical`, `hybrid` or `semantic`; `lexical` needs no provider). See [harness.md](harness.md).

## Embedding configuration

The same JSON object configures `code-index refresh`, `memory` and `cards`:

```json
{"endpoint":"http://127.0.0.1:11434","model":"my-embed:latest","runner":"",
 "artifact_sha256":"<model artifact digest>","dimension":1024,
 "context_tokens":8192,"threads":2,"gpu_layers":0,"timeout_seconds":60}
```

- `endpoint` must be a literal loopback or private IP and port. The client talks to the Ollama embed API, never follows redirects or proxies, and never pulls or starts a model. Endpoint and model are never taken from model-generated tool arguments.
- It checks the installed model inventory (digest, no remote-backend fields) before and after inference. A batch is at most 32 inputs, 16 KiB per input, 64 KiB total; responses must match in model, order, count and dimension.
- `gpu_layers` defaults to 0. The space fingerprint (`model_sha256` in an index) covers the artifact digest, model name, dimension, context, runner, threads and GPU layers; changing any of them makes a new space. Endpoint and deadline do not. Index and query must use the same space; a mismatch is refused (this is not attestation of the server).
- `memory` additionally requires `context_tokens=2048` and `gpu_layers` 0 or 99.

## Embedding broker: `forge embedding-broker`

A loopback HTTP service that routes embedding requests to configured backends. Optional: the commands above talk to their configured endpoint directly.

```sh
forge embedding-broker ensure     # start only if nothing is listening on 127.0.0.1:7317
forge embedding-broker status     # read health; creates no state, starts nothing
forge embedding-broker warm       # ensure, then run one warm-up embedding
forge embedding-broker serve --lifetime-seconds 3600
```

- Default bind `127.0.0.1:7317`. `serve` runs until SIGINT/SIGTERM or `--lifetime-seconds`.
- `--state-dir` must be a user-owned directory, mode 0700 or stricter. `--routes` and `--quality` override the embedded defaults.
- It starts the default Ollama at `127.0.0.1:11434` if needed; `--no-ollama-start` forbids that. Other backends must already be running.
- Endpoints: `/health`, `/v1/models`, `/v1/embeddings` (one text or up to 128). Request body 1 MiB, 4 concurrent backend jobs, 16 connections. `--timeout-seconds` (default 300) bounds a backend call, 1..3600.
- Routes: a caller pinned to a route fingerprint never falls back to another vector space. Paid routes need HTTPS, verified TLS and an API key from a named environment variable; reported costs are estimates, not billing. Endpoint URLs with credentials, queries or fragments are rejected.

## Local code graph: `forge graph`

A syntax-level graph of definitions and calls, stored in SQLite. It is the cheapest way to answer "who calls this?" and to pick a bounded excerpt. No model, interpreter or service is involved.

```sh
forge graph --host /path/to/host index
forge graph --host /path/to/host context src/module.rs --symbol process --max-tokens 2048 --max-depth 2
forge graph --host /path/to/host refs --text 'Check src/module.rs:42 before editing'
forge graph --host /path/to/host refresh && forge graph --host /path/to/host wait --timeout-seconds 10
```

- `index` parses the host's files with Tree-sitter and writes `.forge/graph.db` (override with `--db`). It prints JSON counts for files, definitions, resolved calls, unresolved calls and dynamic calls. Python and Rust get call and import resolution; C/C++ includes and JS/TS relative imports give conservative direct edges. A `CALLS` edge exists only for an unambiguous local definition, an explicitly imported Python definition, or a Rust `crate::module::function` path mapping to one file. Dynamic or ambiguous calls get no edge (they are counted). Cross-language calls, build includes, macros and bundler aliases are not modelled, so C/C++ and JS/TS coverage is incomplete; test selection broadens when it sees that.
- A failed parse or read keeps the previous database (atomic rename). Reindexing drops deleted files. The scanner skips symlinks, hidden directories, `target`, `node_modules`, `__pycache__`, `venv`, `build` and `dist`, honors `.gitignore`, `.ignore` and `.rgignore`, and stops with a file-specific error on invalid UTF-8, oversized files (1 MiB) or syntax errors. Limit: 30,000 Python/Rust files, 128 MiB total.
- `context FILE [--symbol NAME]` returns JSON: a bounded source excerpt, callers, callees and `graph_status`. Bounds: `--max-edges` 1..50 per direction (default 12), `--max-nodes` 1..100 (24), `--max-depth` 0..3 (1), `--max-bytes` 512..32768 (8192). `--max-tokens` treats every serialized UTF-8 byte as a token, a conservative upper bound rather than a tokenizer count. Omission counts ending `_at_least` are lower bounds.
- A changed file's indexed relationships are suppressed and the requested symbol is reparsed from current source. Status `unindexed` means the file or symbol is absent from the index, `unverified` means hash evidence was missing or conflicting, and `ok` means only that the returned rows' source hashes match, not that coverage is complete. `--expected-generation` and `--expected-source-hash` reject an expansion if the snapshot moved.
- `refs --text TEXT | --body-file FILE` finds up to `--max-refs` (1..4, default 2) code paths in a message prefix (`--scan-bytes` 256..16384, default 4096; output `--max-bytes` 256..4000, default 1200) and returns the same bounded projection (`input_truncated` marks a prefix read).
- Projections are cached in `.forge/context-cache`; each hit rechecks dependency hashes, but newly added callers need a reindex. `cache_status` shows cache use.
- Queries prefer `.forge/graph.db`, falling back to an existing `.code-review-graph/graph.db`, which indexing never writes unless passed as `--db`.

### Background refresh

`forge graph refresh` durably queues a refresh and returns at once; `forge graph wait` blocks until it finishes (`--timeout-seconds`, default 3) and exits nonzero on timeout or a persistent failure. Edit, delete and Git tree-rewrite hooks use the same queue.

- One worker runs at a time (300-second lifetime); later requests stay queued and a crash is recovered from the pending marker. No long-lived service is installed.
- A failed build keeps the previous graph and leaves a persistent stale marker. Default `context` and `refs` queries wait for pending work and refuse a known-stale generation. Fix the cause and run `forge graph refresh` again; a successful batch clears the marker. Reads with an explicit `--db` bypass this check.

## Graph test selection: `forge graph-test-select`

Advisory selection of tests for changed code: Python tests, native Cargo manifests and contract targets. It never produces a governance PASS receipt, and a selected subset is not proof that every relevant test was chosen or passed.

```sh
forge graph-test-select --repo . --json
forge graph-test-select --repo . path/to/module.py --json
forge graph-test-select --repo . --run --python /path/to/python \
  --runtime-dir /path/to/private/scratch --pytest-arg=-q
```

- Without paths it uses staged, unstaged, deleted and untracked Git paths.
- It walks reverse dependencies with cycle, depth and node caps. When source is dirty or unindexed, coverage is unknown, or a cap is hit, it broadens to the declared test inventory and reports `complete=false` with reasons. A missing or corrupt graph database fails loudly.
- `--run` executes the plan under the native supervisor (not with `--json`). It needs `--python` (an explicit interpreter, used as given without resolving symlinks) when Python or contract tests are selected, `--runtime-dir` (an existing private directory, mode 0700, outside the checkout) for build scratch, and `FORGE_CARGO_BIN` naming the Cargo/rustc/rustdoc directory when Cargo tests are selected.
- Missing prerequisites, unsafe paths, timeouts and child errors give a nonzero status. Scratch is removed on success and kept (path reported) on failure.

## Notes, cards and memory

Three separate stores serve a project's own documents. Pick by need:

| Need | Command | Model? |
|---|---|---|
| Keyword search over Markdown notes and task files, and a list of tables | `forge notes` | No |
| Semantic lookup of whole knowledge-card files | `forge cards` | Yes |
| Semantic lookup of chunks from many configured source trees | `forge memory` | Yes |

Notes root: `CONDUCTOR_NOTES_ROOT`, or `notes_root` in `forge.toml` ([install](install.md)), default `research/notes`. Notes database: `CONDUCTOR_NOTES_DB` or `notes_db`, default `research/notes.db`.

### `forge notes`

```sh
forge notes index --host .
forge notes search --host . --json "mutation campaigns" --limit 3
forge notes tables --host . --json "design"
```

- `index` rebuilds `notes_fts` and `note_tables` in one transaction and prints note and table counts. The database file must already exist as a regular, single-link file you own (at most 4 GiB); `index` does not create it or its parent directory. Failed rebuilds keep the old index. It refuses unexpected table schemas, custom triggers, symlinked paths and unsafe journal/WAL files.
- Indexed: Markdown under the notes root and the host's `tasks/` (excluding `tasks/audit/`). If the `--vault` directory (default `~/Documents/CodexVault`) has a `research/` child, its `research/`, `dashboards/` and `runbooks/` trees are indexed too. Caps: 10,000 files, 2 MiB per note.
- `search` quotes each term and matches them together. Default `--limit` 20 (1..1000); an empty query returns no hits. `--json` prints `{path, title, snippet}` objects.
- `tables FILTER` matches note basenames with SQL `LIKE` (`%` and `_` are wildcards; an empty filter matches every note). It returns at most `--limit` rows (default 20, range 1 to 1000). `--json` fields: `note`, `table_idx`, `section_heading`, `n_cols`, `n_rows`, `headers`. Table bodies are not printed.
- Search and `tables` read an existing index. Rerun `index` after notes change.

### `forge cards`

Cards are whole top-level `kb_*.md` and `KB-*.md` files in the notes root.

```sh
forge cards build --host /path/to/host --output /path/to/cards.json --embedding /path/to/embedding.json
forge cards search --index /path/to/cards.json --embedding /path/to/embedding.json --task "mutation campaigns" --top-k 3
```

The output parent must exist. Publication is atomic and a failed build or changed input keeps the previous index. A card over 16 KiB is refused, not shortened. At most 4,096 cards. `search` refuses an index built with a different embedding recipe. `--notes` overrides the notes directory.

### `forge memory`

```sh
forge memory ingest --host /path/to/host --store /path/to/private/memory-store --embedding /path/to/embedding.json
forge memory search --store /path/to/private/memory-store --embedding /path/to/embedding.json --task "compiler diagnostics" --top-k 8
forge memory inspect --store /path/to/private/memory-store
```

- The store path must be absolute with an existing parent; the leaf is private to you. Scoring is exact over a memory-mapped snapshot.
- The source catalog comes from `--catalog`, else the host's `memory_sources` setting, else `conductor/memory_sources.toml`, else a small embedded relative-only catalog. A configured but missing catalog is an error. Entries select roots, filename filters and `heading` or `whole` chunking (at most 256 sources).
- The first ingest must select every source. Later `--source ID` runs update only those and keep the rest. Unchanged files are reused by SHA-256 without model calls. `--full` re-embeds the selected files. Changing the embedding model or numeric settings requires selecting every source. A missing root that had rows fails unless `--allow-missing-roots` is given; an empty result never replaces the current index.
- Limits: 512 MiB input per run, 1,000,000 rows, 1 MiB per row. `--timeout-seconds` 1..3600 (default 120). The report separates embedded, reused, preserved and removed rows.
- A failed read or embedding keeps the old generation.
- Offline: `forge memory build`, `query` (takes a precomputed query vector) and `verify` work from a JSONL source and need no model server.
- `forge session close` can ingest memory too (`--memory-embedding`, `--memory-store`; `--no-memory-index` skips it).

## Measuring retrieval on your own repository

Label 20 to 30 queries with the files and line ranges a correct answer must reach, before seeing any ranking. With a pinned embedding configuration and a fresh index directory, run `plan`, `refresh`, then `query` as BM25 only, hybrid `exact` and hybrid `hnsw`. Count a hit when a returned span overlaps a labelled range on the same path, report hit@10 per mode, and compare HNSW's row IDs with the exact run for its recall.

```sh
forge code-index plan    --source-root /path/to/host --options /path/to/plan.json
forge code-index refresh --index /path/to/index --source-root /path/to/host --config /path/to/refresh.json
forge code-index query   --index /path/to/index --source-root /path/to/host --request /path/to/query.json
```

Measured costs are in [performance.md](performance.md).
