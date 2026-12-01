# Agent tool guide

Choose the smallest tool that answers the question. CLI help and the live MCP
catalog are authoritative for exact flags, schemas and enabled capabilities.

| Need | Entry point | Verify |
| --- | --- | --- |
| Function signature | forge code context | File, symbol, SHA-256, omitted bodies |
| Inspect or fold | forge code inspect / fold; code_inspect / code_fold (MCP) | Source hash, output bounds; folds are not executable |
| Dependencies | forge graph context | Freshness, unresolved edges |
| Relevant source | [Code retrieval](native-code-search.md) | Index identity and freshness |
| Prepare change | forge code patch | Expected hash, match count, candidate syntax |
| Recover edit | forge code restore | Current hash, retained blob |
| Continue commands | [Persistent harness](native-harness.md) | Session ID, cursor, exit and eviction |
| Limit context | [Context tools](native-context.md) | Tokenizer, protected groups and omissions |
| Review work | [Candidate review](native-candidate-review.md) | Scope, checks and missing evidence |

Run `forge harness catalog --socket /returned/state/socket` to inspect the live
policy-dependent tool catalog. Client approvals, operator grants, annotations
and schema validation are distinct. Never assume an optional tool is enabled.

[Native source tools](native-code-tools.md) · [Security](../SECURITY.md).
