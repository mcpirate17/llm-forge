//! Tests that cannot fail: a `test_*` function that asserts nothing, and an
//! assert whose condition is a constant.
//!
//! A test with no assertion passes whatever the code under test does, so it
//! counts toward coverage and toward "N tests passed" while checking nothing.
//! Mutation testing finds these one campaign at a time; this reads the parse
//! tree and names them at the commit that writes them.
//!
//! Findings carry the function's line span (`line`..=`end_line`), so the CLI can
//! hold a candidate to a test it edited anywhere inside, not only on its `def`.

#[cfg(feature = "python")]
use pyo3::prelude::*;
use tree_sitter::Node;

use crate::engine::{descendants, named};
#[cfg(feature = "python")]
use crate::findings::scan_files;
pub use crate::findings::SpanFinding as Finding;
use crate::style_scan::is_test_path;

/// Escape hatches, spelled like the `guardrail: allow-*` ones style_scan honours.
const ALLOW_NO_ASSERT: &str = "guardrail: allow-no-assert";
const ALLOW_ALWAYS_TRUE: &str = "guardrail: allow-always-true";

/// Helper-name prefixes that mean "this call fails the test when it is wrong".
const HELPER_PREFIXES: &[&str] = &["check", "expect", "verify", "require"];

/// Calls that assert by raising, matched on the whole dotted name.
const RAISING_CALLS: &[&str] = &[
    "pytest.raises",
    "pytest.warns",
    "pytest.deprecated_call",
    "pytest.fail",
    "raises",
    "warns",
    "deprecated_call",
    "fail",
    "self.fail",
];

struct Source<'a> {
    src: &'a str,
    lines: Vec<&'a str>,
}

impl<'a> Source<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            lines: src.lines().collect(),
        }
    }

    fn text(&self, node: Node) -> &'a str {
        &self.src[node.byte_range()]
    }

    /// True when `token` sits on any of the one-based `rows` or the line above it.
    fn hatched(&self, token: &str, rows: &[usize]) -> bool {
        rows.iter().any(|&row| {
            [row, row.saturating_sub(1)]
                .into_iter()
                .filter(|&n| n > 0)
                .any(|n| self.lines.get(n - 1).is_some_and(|l| l.contains(token)))
        })
    }
}

fn start_line(node: Node) -> usize {
    node.start_position().row + 1
}

fn end_line(node: Node) -> usize {
    node.end_position().row + 1
}

/// True when a call named `callee` fails the surrounding test on a bad result.
fn asserting_callee(callee: &str) -> bool {
    if RAISING_CALLS.contains(&callee) {
        return true;
    }
    asserting_name(callee.rsplit('.').next().unwrap_or(callee))
}

/// True when `last` is named like an assertion helper. Used for calls and for
/// bare references, because `run_cases(_check_a, _check_b)` hands the checkers to
/// a runner that calls them.
fn asserting_name(last: &str) -> bool {
    let name = last.trim_start_matches('_').to_lowercase();
    if name.starts_with("assert") {
        return true;
    }
    // `check` must be a word of its own: `checkpoint(...)` and `expected_x(...)`
    // are not assertion helpers, `check_close(...)` and `expectEqual(...)` are.
    HELPER_PREFIXES.iter().any(|prefix| {
        name.strip_prefix(prefix).is_some_and(|rest| {
            rest.is_empty()
                || rest.starts_with('_')
                || last
                    .trim_start_matches('_')
                    .chars()
                    .nth(prefix.len())
                    .is_some_and(|c| c.is_uppercase())
        })
    })
}

/// True when anything under `body` can fail the test.
fn asserts(source: &Source, body: Node) -> bool {
    for node in descendants(body) {
        match node.kind() {
            // An explicit `raise` is a deliberate failure path.
            "assert_statement" | "raise_statement" => return true,
            "call" => {
                if let Some(callee) = node.child_by_field_name("function") {
                    if asserting_callee(source.text(callee)) {
                        return true;
                    }
                }
            }
            "identifier" if asserting_name(source.text(node)) => return true,
            _ => {}
        }
    }
    false
}

fn contains_call(node: Node) -> bool {
    descendants(node).any(|n| matches!(n.kind(), "call" | "await" | "yield"))
}

fn nonzero_number(text: &str) -> bool {
    let lower = text.to_lowercase();
    let digits = match lower.get(..2) {
        Some("0x" | "0b" | "0o") => &lower[2..],
        _ => lower.split('e').next().unwrap_or(&lower),
    };
    digits
        .chars()
        .any(|c| !matches!(c, '0' | '_' | '.' | 'j' | 'l'))
}

/// Why `expr` is true whatever the program does, or None.
fn constant_truth(source: &Source, expr: Node) -> Option<String> {
    let mut expr = expr;
    while expr.kind() == "parenthesized_expression" {
        expr = named(expr).first().copied()?;
    }
    let text = source.text(expr);
    match expr.kind() {
        "true" => Some("`True`".to_string()),
        "integer" | "float" if nonzero_number(text) => Some(format!("the number `{text}`")),
        // Text around an `{interpolation}` is there whatever the value is.
        "string" if named(expr).iter().any(|c| c.kind() == "string_content") => {
            Some("a non-empty string".to_string())
        }
        "tuple" | "list" if expr.named_child_count() > 0 => {
            Some(format!("a non-empty {}", expr.kind()))
        }
        "comparison_operator" => identical_operands(source, expr),
        _ => None,
    }
}

/// `x == x` and `x is x`, where the operand is a plain expression: a call may
/// return a fresh value each time, so `f() == f()` is a real determinism check.
fn identical_operands(source: &Source, cmp: Node) -> Option<String> {
    let mut cursor = cmp.walk();
    let children: Vec<Node> = cmp.children(&mut cursor).collect();
    if children.len() != 3 || !matches!(children[1].kind(), "==" | "is") {
        return None;
    }
    let (left, right) = (children[0], children[2]);
    if contains_call(left) || source.text(left) != source.text(right) {
        return None;
    }
    Some(format!(
        "`{}` compared with itself",
        source
            .text(left)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    ))
}

fn scan_assert(source: &Source, node: Node, path: &str, out: &mut Vec<Finding>) {
    let Some(condition) = named(node).first().copied() else {
        return;
    };
    let Some(why) = constant_truth(source, condition) else {
        return;
    };
    let line = start_line(node);
    if source.hatched(ALLOW_ALWAYS_TRUE, &[line]) {
        return;
    }
    out.push(Finding {
        path: path.to_string(),
        line,
        end_line: end_line(node),
        rule: "test/always-true-assert",
        message: format!(
            "this assert is true whatever the code does ({why}): assert the value the \
             code under test produced -- or write down why with `# {ALLOW_ALWAYS_TRUE}`"
        ),
    });
}

fn scan_test(source: &Source, def: Node, outer: Node, path: &str, out: &mut Vec<Finding>) {
    let Some(name) = def.child_by_field_name("name").map(|n| source.text(n)) else {
        return;
    };
    let Some(body) = def.child_by_field_name("body") else {
        return;
    };
    if !name.starts_with("test_") || asserts(source, body) {
        return;
    }
    // The hatch may sit above the decorators as well as above the `def`.
    if source.hatched(ALLOW_NO_ASSERT, &[start_line(def), start_line(outer)]) {
        return;
    }
    out.push(Finding {
        path: path.to_string(),
        line: start_line(def),
        end_line: end_line(def),
        rule: "test/no-assertion",
        message: format!(
            "`{name}` has no assert, no pytest.raises/warns/fail, no self.assert* and no \
             assert/check/expect/verify/require helper call, so it passes whatever the code \
             does: assert the result -- or write down why with `# {ALLOW_NO_ASSERT}`"
        ),
    });
}

/// Module-level `test_*` functions and those of `Test*` classes, nested ones too, decorators peeled.
fn collect_tests<'t>(source: &Source, parent: Node<'t>, out: &mut Vec<(Node<'t>, Node<'t>)>) {
    for node in named(parent) {
        let inner = if node.kind() == "decorated_definition" {
            node.child_by_field_name("definition").unwrap_or(node)
        } else {
            node
        };
        match inner.kind() {
            "function_definition" => out.push((inner, node)),
            "class_definition" => {
                let named_test = inner
                    .child_by_field_name("name")
                    .is_some_and(|n| source.text(n).starts_with("Test"));
                if let (true, Some(body)) = (named_test, inner.child_by_field_name("body")) {
                    collect_tests(source, body, out);
                }
            }
            _ => {}
        }
    }
}

/// Scan one file. Non-test paths produce no findings.
pub fn scan_source(path: &str, source_text: &str) -> Result<Vec<Finding>, String> {
    let parsed =
        crate::source::PythonSource::new(source_text).map_err(|e| format!("{path}: {e}"))?;
    Ok(scan_parsed(path, &parsed))
}

/// Reuse a source whose native ASTs have already been validated.
pub fn scan_parsed(path: &str, parsed: &crate::source::PythonSource<'_>) -> Vec<Finding> {
    let source_text = parsed.text();
    let tree = parsed.tree();
    if !is_test_path(path) {
        return Vec::new();
    }
    let source = Source::new(source_text);
    let mut findings = Vec::new();

    let mut tests = Vec::new();
    collect_tests(&source, tree.root_node(), &mut tests);
    for (def, outer) in tests {
        scan_test(&source, def, outer, path, &mut findings);
    }

    for node in descendants(tree.root_node()) {
        if node.kind() == "assert_statement" {
            scan_assert(&source, node, path, &mut findings);
        }
    }
    findings.sort();
    findings
}

/// Scan Python files and return one dict per finding, with `end_line`.
///
/// `repo`, when given, is stripped from each path so findings are addressed the
/// way the gate and a reviewer both name files.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (paths, repo=None))]
pub fn test_value_scan_files(paths: Vec<String>, repo: Option<String>) -> PyResult<Vec<Finding>> {
    let wanted = |_: &str| true;
    scan_files(
        "test value scan",
        &paths,
        repo.as_deref(),
        wanted,
        scan_source,
    )
}

/// Every rule this module can emit.
#[cfg_attr(feature = "python", pyo3::pyfunction)]
pub fn test_value_scan_rules() -> Vec<&'static str> {
    vec!["test/always-true-assert", "test/no-assertion"]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(source: &str) -> Vec<String> {
        scan_source("tests/test_probe.py", source)
            .expect("probe parses")
            .into_iter()
            .map(|f| format!("{}:{}-{}", f.rule, f.line, f.end_line))
            .collect()
    }

    fn fires(source: &str, rule: &str) -> bool {
        rules(source).iter().any(|r| r.starts_with(rule))
    }

    fn clean(source: &str) -> bool {
        rules(source).is_empty()
    }

    #[test]
    fn a_test_with_no_assertion_is_flagged_with_its_span() {
        let found = rules("def test_a():\n    x = 1\n    run(x)\n");
        assert_eq!(found, vec!["test/no-assertion:1-3"]);
    }

    #[test]
    fn a_test_method_in_a_test_class_is_flagged() {
        assert!(fires(
            "class TestA:\n    def test_a(self):\n        run()\n",
            "test/no-assertion"
        ));
    }

    #[test]
    fn a_test_class_inside_a_test_class_is_collected_as_pytest_does() {
        let nested = |name: &str| {
            format!(
                "class TestA:\n    class {name}:\n        def test_a(self):\n            run()\n"
            )
        };
        assert_eq!(rules(&nested("TestB")), ["test/no-assertion:3-4"]);
        assert!(clean(&nested("Helper")));
    }

    #[test]
    fn a_method_of_a_non_test_class_or_a_non_test_name_is_ignored() {
        assert!(clean(
            "class Helper:\n    def test_a(self):\n        run()\n"
        ));
        assert!(clean("def helper():\n    run()\n"));
    }

    #[test]
    fn every_assertion_form_clears_the_rule() {
        for body in [
            "assert run()",
            "with pytest.raises(ValueError):\n        run()",
            "with pytest.warns(UserWarning):\n        run()",
            "with pytest.deprecated_call():\n        run()",
            "pytest.fail('no')",
            "self.assertEqual(run(), 1)",
            "self.assertTrue(run())",
            "self.fail('no')",
            "assert_close(run(), 1)",
            "torch.testing.assert_close(run(), 1)",
            "_assert_ok(run())",
            "check_result(run())",
            "self.checkOutput(run())",
            "expect_equal(run(), 1)",
            "verify_all(run())",
            "require_gpu()",
            "mock.assert_called_once()",
            "raise AssertionError('no')",
            "def inner():\n        assert run()\n    inner()",
            "run_cases(_check_a, verify_b)",
        ] {
            let src = format!("def test_a(self):\n    {body}\n");
            assert!(
                !fires(&src, "test/no-assertion"),
                "body {body:?} should count"
            );
        }
    }

    #[test]
    fn a_look_alike_helper_name_does_not_count() {
        for body in [
            "torch.utils.checkpoint(run)",
            "expected_value(run())",
            "required = run()",
        ] {
            let src = format!("def test_a():\n    {body}\n");
            assert!(
                fires(&src, "test/no-assertion"),
                "body {body:?} should not count"
            );
        }
    }

    #[test]
    fn the_hatch_on_the_def_or_above_it_or_above_a_decorator_waives() {
        assert!(clean(
            "def test_a():  # guardrail: allow-no-assert\n    run()\n"
        ));
        assert!(clean(
            "# guardrail: allow-no-assert\ndef test_a():\n    run()\n"
        ));
        assert!(clean(
            "# guardrail: allow-no-assert\n@mark\ndef test_a():\n    run()\n"
        ));
        assert!(fires(
            "# guardrail: allow-no-assert\n\n\ndef test_a():\n    run()\n",
            "test/no-assertion"
        ));
    }

    #[test]
    fn a_decorated_test_is_still_checked() {
        assert!(fires(
            "@pytest.mark.parametrize('x', [1])\ndef test_a(x):\n    run(x)\n",
            "test/no-assertion"
        ));
    }

    #[test]
    fn constant_truths_are_always_true_asserts() {
        for cond in [
            "True",
            "(True)",
            "1",
            "2.5",
            "0x10",
            "'ok'",
            "f'x is {x}'",
            "(a, 'msg')",
            "[1]",
            "x == x",
            "x is x",
            "a.b[0] == a.b[0]",
        ] {
            let src = format!("def test_a():\n    assert {cond}\n");
            assert!(
                fires(&src, "test/always-true-assert"),
                "assert {cond} should fire"
            );
        }
        assert!(fires(
            "def test_a():\n    assert True, 'msg'\n",
            "test/always-true-assert"
        ));
    }

    #[test]
    fn a_real_condition_is_not_an_always_true_assert() {
        for cond in [
            "False",
            "0",
            "0.0",
            "0x0",
            "''",
            "()",
            "[]",
            "None",
            "x",
            "x == y",
            "f() == f()",
            "x != x",
            "f'{x}'",
            "x is not x",
            "run()",
        ] {
            let src = format!("def test_a():\n    assert {cond}\n");
            assert!(
                !fires(&src, "test/always-true-assert"),
                "assert {cond} should not fire"
            );
        }
    }

    #[test]
    fn the_always_true_hatch_waives_and_the_assert_still_counts_as_one() {
        let src = "def test_a():\n    assert True  # guardrail: allow-always-true\n";
        assert!(clean(src));
        assert_eq!(
            rules("def test_a():\n    assert True\n"),
            vec!["test/always-true-assert:2-2"]
        );
    }

    #[test]
    fn an_always_true_assert_outside_a_test_function_is_found() {
        assert!(fires(
            "def helper():\n    assert 1\n",
            "test/always-true-assert"
        ));
    }

    #[test]
    fn non_test_paths_and_broken_files_are_handled() {
        assert!(scan_source("src/mod.py", "def test_a():\n    run()\n")
            .unwrap()
            .is_empty());
        assert!(scan_source("tests/test_x.py", "def test_a(:\n").is_err());
        assert!(
            scan_source("pkg/foo_test.py", "def test_a():\n    run()\n")
                .unwrap()
                .len()
                == 1
        );
    }

    #[test]
    fn rules_match_the_implementation() {
        let listed = test_value_scan_rules();
        let src = "def test_a():\n    assert True\n";
        for found in scan_source("tests/test_x.py", src).unwrap() {
            assert!(listed.contains(&found.rule));
        }
        assert!(listed.contains(&"test/no-assertion"));
    }
}
