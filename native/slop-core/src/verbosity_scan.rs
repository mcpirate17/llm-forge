//! Comment-heavy function detector for Python sources.
//!
//! A function whose own-line comments outnumber its code lines usually explains a
//! sequence the code should have made obvious, or narrates work that belongs in a
//! commit message. No linter reads comments, so ruff cannot say so.
//!
//! The docstring is neither comment nor code. Machine directives are not read.
//! Nested functions are measured on their own and excluded from the enclosing one.

use std::collections::BTreeSet;

#[cfg(feature = "python")]
use pyo3::prelude::*;
use tree_sitter::Node;

use crate::engine::{descendants, named};
#[cfg(feature = "python")]
use crate::findings::scan_files;
pub use crate::findings::SpanFinding as Finding;
use crate::style_scan::{comment_body, DIRECTIVES};

const RULE: &str = "comment/comment-heavy-function";

/// Fewer own-line comment lines than this is never worth a reader's attention.
const MIN_COMMENT_LINES: usize = 8;

/// The leading string statement of a function body, if it has one.
fn docstring<'t>(func: Node<'t>) -> Option<Node<'t>> {
    let body = func.child_by_field_name("body")?;
    let first = named(body).into_iter().find(|n| n.kind() != "comment")?;
    if first.kind() != "expression_statement" {
        return None;
    }
    named(first)
        .into_iter()
        .next()
        .filter(|n| matches!(n.kind(), "string" | "concatenated_string"))
}

fn is_directive(source: &str, node: Node) -> bool {
    let raw = &source[node.start_byte()..node.end_byte()];
    let lowered = comment_body(raw).to_lowercase();
    raw.starts_with("#!") || DIRECTIVES.iter().any(|d| lowered.starts_with(d))
}

struct Tally {
    code_rows: BTreeSet<usize>,
    comment_rows: BTreeSet<usize>,
}

/// Mark the rows of `node` that carry code or an own-line-candidate comment,
/// skipping the docstring and any nested function.
fn tally(node: Node, doc: Option<Node>, source: &str, out: &mut Tally, root: bool) {
    if !root && node.kind() == "function_definition" {
        return;
    }
    if doc.is_some_and(|d| d.id() == node.id()) {
        return;
    }
    match node.kind() {
        "comment" => {
            if !is_directive(source, node) {
                out.comment_rows.insert(node.start_position().row);
            }
            return;
        }
        // A multi-line literal is code on every row it covers.
        "string" => {
            out.code_rows
                .extend(node.start_position().row..=node.end_position().row);
            return;
        }
        _ => {}
    }
    if node.child_count() == 0 {
        out.code_rows.insert(node.start_position().row);
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        tally(child, doc, source, out, false);
    }
}

fn function_name<'a>(func: Node, source: &'a str) -> &'a str {
    func.child_by_field_name("name")
        .map(|n| &source[n.start_byte()..n.end_byte()])
        .unwrap_or("?")
}

fn scan_function(func: Node, source: &str, path: &str, out: &mut Vec<Finding>) {
    let mut t = Tally {
        code_rows: BTreeSet::new(),
        comment_rows: BTreeSet::new(),
    };
    tally(func, docstring(func), source, &mut t, true);
    // A trailing comment shares its row with code; only own-line comments count.
    let comments = t.comment_rows.difference(&t.code_rows).count();
    let code = t.code_rows.len();
    if comments >= MIN_COMMENT_LINES && comments > code {
        let line = func.start_position().row + 1;
        out.push(Finding {
            path: path.to_string(),
            line,
            end_line: func.end_position().row + 1,
            rule: RULE,
            message: format!(
                "`{}` has {comments} comment lines against {code} code lines; \
                 let the code say it, or move the explanation to a docstring",
                function_name(func, source)
            ),
        });
    }
}

pub fn scan_source(path: &str, source: &str) -> Result<Vec<Finding>, String> {
    let parsed = crate::source::PythonSource::new(source).map_err(|e| format!("{path}: {e}"))?;
    Ok(scan_parsed(path, &parsed))
}

/// Reuse a source whose native ASTs have already been validated.
pub fn scan_parsed(path: &str, parsed: &crate::source::PythonSource<'_>) -> Vec<Finding> {
    let source = parsed.text();
    let tree = parsed.tree();
    let mut findings = Vec::new();
    for node in descendants(tree.root_node()) {
        if node.kind() == "function_definition" {
            scan_function(node, source, path, &mut findings);
        }
    }
    findings.sort();
    findings
}

/// Scan Python files and return one dict per finding, with the function's span.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (paths, repo=None))]
pub fn verbosity_scan_files(paths: Vec<String>, repo: Option<String>) -> PyResult<Vec<Finding>> {
    let wanted = |_: &str| true;
    scan_files(
        "verbosity scan",
        &paths,
        repo.as_deref(),
        wanted,
        scan_source,
    )
}

#[cfg_attr(feature = "python", pyo3::pyfunction)]
pub fn verbosity_scan_rules() -> Vec<&'static str> {
    vec![RULE]
}

#[cfg(test)]
mod tests {
    use super::scan_source;

    fn flagged(source: &str) -> usize {
        scan_source("probe.py", source).expect("probe parses").len()
    }

    fn comments(n: usize) -> String {
        (0..n)
            .map(|i| format!("    # step {i} of the plan\n"))
            .collect()
    }

    #[test]
    fn a_function_with_more_comment_lines_than_code_is_flagged() {
        let src = format!("def f(x):\n{}    return x\n", comments(9));
        let found = scan_source("probe.py", &src).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].line, found[0].end_line), (1, 11));
        assert!(found[0]
            .message
            .starts_with("`f` has 9 comment lines against 2 code lines"));
        assert_eq!(super::verbosity_scan_rules(), [found[0].rule]);
    }

    #[test]
    fn a_docstring_cannot_outweigh_the_comments_but_other_long_strings_can() {
        let text = format!("\"\"\"{}\"\"\"", "words\n".repeat(12));
        let notes = comments(9);
        assert_eq!(
            flagged(&format!("def f(x):\n    {text}\n{notes}    return x\n")),
            1
        );
        assert_eq!(
            flagged(&format!(
                "def f(x):\n    # why\n    {text}\n{notes}    return x\n"
            )),
            1
        );
        assert_eq!(
            flagged(&format!("def f(x):\n    y = {text}\n{notes}    return x\n")),
            0
        );
    }

    #[test]
    fn as_many_comments_as_code_is_not_too_many() {
        for (code, expected) in [(7, 1), (8, 0)] {
            let code = "    y = x\n".repeat(code);
            assert_eq!(
                flagged(&format!("def f(x):\n{}{code}", comments(9))),
                expected
            );
        }
    }

    #[test]
    fn a_long_docstring_is_neither_comment_nor_code() {
        let doc: String = (0..30).map(|i| format!("    line {i}\n")).collect();
        let src = format!("def f(x):\n    \"\"\"Doc.\n{doc}    \"\"\"\n    return x\n");
        assert_eq!(flagged(&src), 0);
    }

    #[test]
    fn seven_comment_lines_is_below_the_floor() {
        let src = format!("def f(x):\n{}    return x\n", comments(7));
        assert_eq!(flagged(&src), 0);
    }

    #[test]
    fn directives_are_not_counted() {
        let tags: String = (0..9).map(|_| "    # noqa: E501\n".to_string()).collect();
        let src = format!("def f(x):\n{tags}    return x\n");
        assert_eq!(flagged(&src), 0);
    }

    #[test]
    fn commented_function_with_enough_code_is_not_flagged() {
        let code: String = (0..10).map(|i| format!("    y{i} = x\n")).collect();
        let src = format!("def f(x):\n{}{code}    return x\n", comments(9));
        assert_eq!(flagged(&src), 0);
    }

    #[test]
    fn a_nested_function_is_measured_apart_from_its_parent() {
        let src = format!(
            "def outer(x):\n    def inner(y):\n{}        return y\n    return inner\n",
            comments(9).replace("    #", "        #")
        );
        let found = scan_source("probe.py", &src).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line, 2);
    }
}
