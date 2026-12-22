//! What the scanners report, and the one way their Python entry points read files.
#[cfg(feature = "python")]
use pyo3::{exceptions::PyValueError, IntoPyObject, PyResult};

/// A line-addressed rule violation, ordered the way the gate prints it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "python", derive(IntoPyObject))]
pub struct Finding {
    pub path: String,
    pub line: usize,
    pub rule: &'static str,
    pub message: String,
}

/// A finding about a whole function, so an edit anywhere inside it can be matched.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "python", derive(IntoPyObject))]
pub struct SpanFinding {
    pub path: String,
    pub line: usize,
    pub end_line: usize,
    pub rule: &'static str,
    pub message: String,
}

/// Scan `paths`, named relative to `repo` when it is given, and sort the findings.
/// Files whose name `wanted` refuses are not read.
#[cfg(feature = "python")]
pub(crate) fn scan_files<F: Ord>(
    what: &str,
    paths: &[String],
    repo: Option<&str>,
    wanted: impl Fn(&str) -> bool,
    scan: impl Fn(&str, &str) -> Result<Vec<F>, String>,
) -> PyResult<Vec<F>> {
    let mut findings = Vec::new();
    for raw in paths {
        let path = std::path::Path::new(raw);
        let shown = match repo {
            Some(root) => path.strip_prefix(root).map_err(|_| {
                PyValueError::new_err(format!("{what} path {raw} is outside repository {root}"))
            })?,
            None => path,
        };
        let relative = shown.to_string_lossy().replace('\\', "/");
        if !wanted(&relative) {
            continue;
        }
        let bytes = std::fs::read(path)
            .map_err(|e| PyValueError::new_err(format!("{what} cannot read {raw}: {e}")))?;
        let text = String::from_utf8_lossy(&bytes);
        findings.extend(scan(&relative, &text).map_err(PyValueError::new_err)?);
    }
    findings.sort();
    Ok(findings)
}

#[cfg(all(test, feature = "python"))]
mod tests {
    use crate::consolidation::tests::Repo;

    #[test]
    fn file_scans_name_sort_and_refuse_alike() {
        let empty = "def test_b():\n    pass\n";
        let loops = "def f(x: Tensor):\n    for row in x:\n        pass\n";
        let wordy = format!("def f():\n{}    return 1\n", "    # why\n".repeat(9));
        Repo::new(
            "file-scans",
            &[
                ("tests/b.py", empty),
                ("tests/a.py", empty),
                ("hot/a.py", loops),
                ("cold/a.py", loops),
                ("wordy.py", &wordy),
                ("a.rs", "fn f() {\n    todo!()\n}\n"),
                ("swallow.py", "try:\n    f()\nexcept E:\n    pass\n"),
                ("bad.py", "def (:\n"),
            ],
        )
        .check(
            cr#"
tests = [path("tests/b.py"), path("tests/a.py")]
def where(rows):
    return [(r["path"], r["line"], r["rule"]) for r in rows]
hot = lambda paths, repo=None: hot_loop_scan_files(paths, ["hot"], repo)
assert where(style_scan_files(tests, repo)) == [
    (f"tests/{n}.py", 1, "dead/empty-function") for n in "ab"]
assert style_scan_files(tests)[0]["path"] == path("tests/a.py")
assert list(style_scan_files(tests)[0]) == ["path", "line", "rule", "message"]
[a, b] = test_value_scan_files(tests, repo)
assert list(a) == ["path", "line", "end_line", "rule", "message"]
assert (a["path"], a["line"], a["end_line"]) == ("tests/a.py", 1, 2)
[row] = verbosity_scan_files([path("wordy.py")], repo)
assert (row["path"], row["line"], row["end_line"]) == ("wordy.py", 1, 11)
# Folders that are not hot are not read at all, so a missing file there is no error.
assert where(hot([path("hot/a.py"), path("cold/a.py"), path("cold/none.py")], repo)) == [
    ("hot/a.py", 2, "perf/python-tensor-loop")]
assert where(rust_scan_files([path("a.rs")])) == [(path("a.rs"), 2, "dead/rust-stub")]
assert where(fallback_scan_files([path("swallow.py")])) == [
    (path("swallow.py"), 3, "failure/silent-fallback")]
def fails(call, *words):
    try:
        call()
    except ValueError as error:
        assert all(w in str(error) for w in words), error
    else:
        raise AssertionError(words)
for scan in (style_scan_files, test_value_scan_files, verbosity_scan_files):
    fails(lambda: scan([path("none.py")], repo), "cannot read", "none.py")
    fails(lambda: scan([path("bad.py")], repo), "bad.py: ")
    fails(lambda: scan(["/elsewhere/a.py"], repo), "outside repository")
for scan in (rust_scan_files, fallback_scan_files):
    fails(lambda: scan([path("none")]), "cannot read")
"#,
        );
    }
}
