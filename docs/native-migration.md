# Native implementation and test migration

Two independent milestones are tracked: at least 50% native production code and
at least 50% Rust test code. The longer-term test target is 100% Rust. These are
source composition metrics, not runtime coverage, behavioral coverage, or speed
claims. Adding tests cannot increase the production percentage.

Both independent 50% source-SLOC milestones are achieved at the latest verified
commit below.

## Baseline

The baseline is commit `edf2090da4eb0936ab7ad60a046c238202114d0c`.

| Scope | Python code lines | Rust code lines | Shell code lines | Native / Rust share |
| --- | ---: | ---: | ---: | ---: |
| Production | 56,559 | 39,018 | 185 | **40.7448% native** |
| Tests | 49,975 | 21,587 | 0 | **30.1655% Rust** |
| All tracked source, including examples | 106,534 | 60,704 | 185 | 36.2579% native |

Earlier pinned measurements are in this page's git history.

## Counting rules

Count code SLOC with **Tokei 15.0.0** against an explicit manifest derived from
`git ls-tree -r --name-only <commit>`. Only tracked implementation source belongs
in the denominator. The baseline contains Python, Rust, and shell; future C/C++
or other compiled languages must be included consistently in numerator and
denominator. Exclude generated code, dependencies, build output, data fixtures,
documentation, configuration and lockfiles. Examples are reported in the
all-source view, separately from production.

Classify paths under `tests/` or `testdata/`, Python `test_*.py`, `*_test.py` and
`conftest.py`, and Rust `*_tests.rs` or `tests.rs` as test source. Also parse Rust
with `syn` and remove test-only items from production: `#[test]`, `#[cfg(test)]`,
and compound `cfg` expressions that require `test`. A mixed `any(test, feature)`
or `not(test)` does not make an item exclusively test code. Inline test helpers
inside a test-only module belong to tests too.

Mask those items in place while preserving newlines and measure each full file
again. Attribute the difference between the original and masked Rust code count
to tests. This keeps production plus tests additive; measuring extracted snippets
alone changes Tokei's classification of some documentation comments. At baseline,
87 test-only item ranges in 72 production Rust files account for 13,112 code
lines; separate Rust test files contain another 8,475.

Count an archived commit, not a changing working directory. Record the commit,
tool versions, path manifests, AST ranges and raw Tokei JSON with every update.
Do not pad implementations, move live code into excluded paths, or remove needed
behavior to raise these percentages.

## Latest verified commit

Commit `15be2ad01e66f8e57606187a66ff8708efe965f6`, measured from a
plain `git archive` with the unchanged path classification, Tokei 15.0.0,
and syn-based inline Rust test treatment. The archive stream SHA-256 is
`6e1acce3c5efe087b2ef18bc314dda48d054f04ddfd3980c58e681a25118a7b3`.

| Scope | Python code lines | Rust code lines | Shell code lines | Native / Rust share |
| --- | ---: | ---: | ---: | ---: |
| Production | 51,622 | 53,835 | 204 | **50.9507% native** |
| Tests | 235 | 125,134 | 0 | **99.8126% Rust** |
| All tracked source, including examples | 51,857 | 179,068 | 204 | 77.5273% native |

The manifests contain 379 production files, 405 test files, and two Rust
examples, or 786 counted source files. The examples contribute 99 Rust code
lines only to the all-source view. The splitter found 103 test-only ranges in
88 production Rust files: 43,979 original code lines become 30,847 after
masking. The 13,132-line delta belongs to tests. Production Rust is 66,967 raw
lines minus 13,132 = 53,835; Rust tests are 112,002 separate lines plus
13,132 = 125,134.

Primary `src/conductor` harness migration is complete: all executable Python
test suites and their shared `conftest.py` are retired. Remaining Python test
SLOC is explicit fixture and input programs; production still contains Python
implementation. These counts are source composition only: no speed comparison
was run for this cohort, and the evidence archive it was measured from is not
kept in the repository.

## Behavioral migration

Forge has its own structural indexer: `forge graph index` parses host
Python and Rust source and writes `.forge/graph.db`. The context and reference
queries use this native snapshot, with explicit limits and stale-file checks.
The index records only structurally resolved calls; it makes no semantic
similarity claim. See [native graph behavior](native-graph.md) for commands,
resolution rules, and fallback behavior. The external index is still a
separate compatibility input when the native snapshot is absent.

Native hook routes preserve explicit partial dispatch selections and custom host
hook behavior. Compatibility entrypoints may remain thin Python bindings while
their algorithms execute in Rust. Such bindings still count as Python source.

Test retirement requires passing native replacements. Put the old-to-new case
mapping in the pull request description, not in a page under `docs/`: once the
Python file is gone the mapping describes nothing a reader can open. Python
process and extension integration tests remain until their boundaries have
native replacements.

`forge mutation results --adapter cargo-libtest --report results.txt
--test tests/math.rs::test_add` parses existing reports without starting a test
runner. The `pytest-junit` and `ctest-junit` adapters consume XML. Reports are
limited to 64 MiB. Exit 0 means complete attribution, 1 means incomplete
attribution, and 2 reports invalid input or an operational error. A failed test
can still have complete attribution; inspect the JSON outcomes.
