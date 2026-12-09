#![cfg(feature = "python-compat-tests")]
//! Rust-owned contracts for batched native-reuse inventory candidates.

#[path = "python_contracts/agent_comm_support.rs"]
#[allow(dead_code)]
mod comm_support;
#[path = "python_contracts/support.rs"]
#[allow(dead_code)]
mod support;

use comm_support::py_json;
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyBool, PyDict, PyList};
use rusqlite::{params, Connection};
use serde_json::json;
use std::path::Path;
use support::{module, path, Case};

#[pyclass]
struct FakeIndex {
    symbols: Vec<Py<PyAny>>,
}

#[pymethods]
impl FakeIndex {
    #[pyo3(signature = (**_kwargs))]
    fn symbols(&self, py: Python<'_>, _kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyList>> {
        Ok(PyList::new(py, &self.symbols)?.unbind())
    }

    fn callers(&self, py: Python<'_>, _qualified_name: &Bound<'_, PyAny>) -> PyResult<Py<PyList>> {
        Ok(PyList::new(py, ["consumer"])?.unbind())
    }
}

fn symbol<'py>(
    py: Python<'py>,
    (name, qualified, file, line_start, line_end, language, params): (
        &str,
        &str,
        &str,
        i32,
        i32,
        &str,
        &str,
    ),
) -> Bound<'py, PyAny> {
    module(py, "conductor.reuse.graph_index")
        .getattr("Symbol")
        .unwrap()
        .call1((
            "Function", name, qualified, file, line_start, line_end, language, params, false,
        ))
        .unwrap()
}

fn candidate_rows(py: Python<'_>, symbols: Vec<Py<PyAny>>) -> Bound<'_, PyAny> {
    let index = Py::new(py, FakeIndex { symbols }).unwrap();
    module(py, "conductor.reuse.repo_evidence")
        .getattr("native_reuse_candidates")
        .unwrap()
        .call1((index,))
        .unwrap()
}

fn graph_fixture(root: &Path, database: &Path) {
    let connection = Connection::open(database).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE nodes (name TEXT, file_path TEXT, line_start INTEGER, language TEXT, \
             params TEXT, kind TEXT, is_test INTEGER, qualified_name TEXT); \
             CREATE TABLE edges (kind TEXT, target_qualified TEXT, source_qualified TEXT);",
        )
        .unwrap();
    let rows = [
        (
            "parse_batch",
            "pkg/parser.py",
            17,
            "python",
            "(rows)",
            0,
            "pkg.parser.parse_batch",
        ),
        (
            "test_parse_batch",
            "tests/test_parser.py",
            9,
            "python",
            "()",
            1,
            "tests.test_parser.test_parse_batch",
        ),
        (
            "parse_batch_js",
            "web/parser.js",
            4,
            "javascript",
            "(rows)",
            0,
            "web.parser.parse_batch_js",
        ),
        (
            "external_parse_batch",
            "/outside/parser.py",
            3,
            "python",
            "(rows)",
            0,
            "outside.parser.parse_batch",
        ),
    ];
    for (name, file, line, language, parameters, test, qualified) in rows {
        let absolute = if file.starts_with('/') {
            file.to_owned()
        } else {
            root.join(file).to_str().unwrap().to_owned()
        };
        connection
            .execute(
                "INSERT INTO nodes VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![name, absolute, line, language, parameters, "Function", test, qualified],
            )
            .unwrap();
    }
    for index in 0..25 {
        connection
            .execute(
                "INSERT INTO edges VALUES (?, ?, ?)",
                params![
                    "CALLS",
                    "pkg.parser.parse_batch",
                    format!("consumer.{index}")
                ],
            )
            .unwrap();
    }
    connection
        .execute(
            "INSERT INTO edges VALUES (?, ?, ?)",
            params!["REFERENCES", "pkg.parser.parse_batch", "consumer.0"],
        )
        .unwrap();
    drop(connection);
}

#[test]
fn native_reuse_rows_batch_filters_and_caps_callers() {
    let case = Case::new();
    let database = case.root().join("graph.db");
    graph_fixture(case.root(), &database);
    Python::attach(|py| {
        let index = module(py, "conductor.reuse.graph_index")
            .getattr("GraphIndex")
            .unwrap()
            .call1((path(py, case.root()), path(py, &database)))
            .unwrap();
        let rows = index.call_method0("native_reuse_rows").unwrap();
        let expected = py_json(
            py,
            json!([{
                "name":"parse_batch", "file":"pkg/parser.py", "line_start":17,
                "language":"python", "params":"(rows)", "caller_count":20
            }]),
        );
        assert!(rows.eq(expected).unwrap());
        // CALLS and REFERENCES from the same source count once. An uncapped
        // inventory exposes all 25, while existing consumers still receive 20.
        for (limit, expected_count) in [(json!(null), 25), (json!(5), 5), (json!(0), 0)] {
            let options = PyDict::new(py);
            options
                .set_item("caller_limit", py_json(py, limit))
                .unwrap();
            let rows = index
                .call_method("native_reuse_rows", (), Some(&options))
                .unwrap();
            assert_eq!(rows.len().unwrap(), 1);
            let count: i64 = rows
                .get_item(0)
                .unwrap()
                .get_item("caller_count")
                .unwrap()
                .extract()
                .unwrap();
            assert_eq!(count, expected_count);
        }
        for invalid in [json!(-1), json!(true), json!("20"), json!(1.5)] {
            let options = PyDict::new(py);
            options
                .set_item("caller_limit", py_json(py, invalid))
                .unwrap();
            let error = index
                .call_method("native_reuse_rows", (), Some(&options))
                .unwrap_err();
            assert!(error.is_instance_of::<pyo3::exceptions::PyValueError>(py));
        }
    });
}

#[test]
fn native_reuse_normalizes_suffix_noise_and_uses_callers() {
    let _case = Case::new();
    Python::attach(|py| {
        let python = symbol(
            py,
            (
                "interaction_metrics",
                "python::interaction_metrics",
                "research/eval/metrics.py",
                10,
                20,
                "python",
                "(x)",
            ),
        );
        let native = symbol(
            py,
            (
                "interaction_metrics_f32_py",
                "cpp::interaction_metrics_f32_py",
                "aria_core/bindings/bind_graph.cpp",
                440,
                453,
                "cpp",
                "(x)",
            ),
        );
        let stable_id = native.getattr("stable_id").unwrap();
        let candidates = candidate_rows(py, vec![python.unbind(), native.unbind()]);
        assert_eq!(candidates.len().unwrap(), 1);
        let first = candidates.get_item(0).unwrap();
        assert!(first
            .get_item("native_targets")
            .unwrap()
            .eq(PyList::new(py, [stable_id]).unwrap())
            .unwrap());
        assert!(first.get_item("severity").unwrap().eq("high").unwrap());
        assert!(first
            .get_item("evidence_complete")
            .unwrap()
            .is(PyBool::new(py, true)));
    });
}

#[test]
fn native_reuse_filters_common_symbol_names() {
    let _case = Case::new();
    Python::attach(|py| {
        let python = symbol(
            py,
            (
                "forward",
                "python::forward",
                "runner.py",
                1,
                2,
                "python",
                "()",
            ),
        );
        let native = symbol(
            py,
            (
                "forward_native",
                "rust::forward_native",
                "runner.rs",
                1,
                2,
                "rust",
                "()",
            ),
        );
        let candidates = candidate_rows(py, vec![python.unbind(), native.unbind()]);
        assert!(candidates.eq(PyList::empty(py)).unwrap());
    });
}

fn native_graph_fixture(database: &Path) {
    std::fs::create_dir_all(database.parent().unwrap()).unwrap();
    let connection = Connection::open(database).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE files (file_path TEXT PRIMARY KEY, file_hash TEXT NOT NULL, \
             language TEXT NOT NULL, facts_json TEXT NOT NULL, unresolved INTEGER NOT NULL, \
             dynamic INTEGER NOT NULL DEFAULT 0); \
             CREATE TABLE nodes (qualified_name TEXT PRIMARY KEY, name TEXT NOT NULL, \
             kind TEXT NOT NULL, file_path TEXT NOT NULL, line_start INTEGER NOT NULL, \
             line_end INTEGER NOT NULL, signature TEXT, file_hash TEXT NOT NULL, \
             is_test INTEGER NOT NULL); \
             CREATE TABLE edges (source_qualified TEXT NOT NULL, target_qualified TEXT NOT NULL, \
             kind TEXT NOT NULL, line INTEGER NOT NULL); \
             CREATE TABLE index_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO files VALUES ('src/lib.rs', 'h1', 'rust', '{}', 0, 0), \
             ('src/util.rs', 'h2', 'rust', '{}', 0, 0)",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO nodes VALUES \
             ('src/lib.rs::<module>', 'src/lib.rs', 'File', 'src/lib.rs', 1, 1, NULL, 'h1', 0), \
             ('src/util.rs::<module>', 'src/util.rs', 'File', 'src/util.rs', 1, 1, NULL, 'h2', 0), \
             ('src/util.rs::parse', 'parse', 'Function', 'src/util.rs', 4, 12, '(input: &str) -> usize', 'h2', 0), \
             ('src/util.rs::test_parse', 'test_parse', 'Test', 'src/util.rs', 20, 25, '()', 'h2', 1)",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO edges VALUES \
             ('src/lib.rs::main', 'src/util.rs::parse', 'CALLS', 9), \
             ('src/lib.rs::<module>', 'src/util.rs::<module>', 'IMPORTS', 1)",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO index_meta VALUES ('schema_version', '3'), ('git_head_sha', 'deadbeef')",
            [],
        )
        .unwrap();
}

#[test]
fn graph_index_bridges_native_schema_3_forge_db() {
    let case = Case::new();
    let native_db = case.root().join(".forge/graph.db");
    native_graph_fixture(&native_db);
    Python::attach(|py| {
        let index = module(py, "conductor.reuse.graph_index")
            .getattr("GraphIndex")
            .unwrap()
            .call1((path(py, case.root()),))
            .unwrap();
        let status = index.call_method0("status").unwrap();
        assert!(status
            .getattr("available")
            .unwrap()
            .extract::<bool>()
            .unwrap());
        assert_eq!(
            status
                .getattr("schema_version")
                .unwrap()
                .extract::<i64>()
                .unwrap(),
            3
        );
        let rows = index.call_method0("native_reuse_rows").unwrap();
        let expected = py_json(
            py,
            json!([{
                "name": "parse",
                "file": "src/util.rs",
                "line_start": 4,
                "language": "rust",
                "params": "(input: &str) -> usize",
                "caller_count": 1
            }]),
        );
        assert!(rows.eq(expected).unwrap());
        let symbols = index.call_method0("symbols").unwrap();
        assert_eq!(symbols.len().unwrap(), 2);
        let import_count: i64 = index
            .call_method1("edge_count", ("IMPORTS_FROM",))
            .unwrap()
            .extract()
            .unwrap();
        assert_eq!(import_count, 1);
        let imports = index.call_method0("import_edges").unwrap();
        assert_eq!(imports.len().unwrap(), 1);
        let first_import = imports.get_item(0).unwrap();
        let import_path: String = first_import.get_item(2).unwrap().extract().unwrap();
        assert_eq!(
            import_path,
            case.root()
                .canonicalize()
                .unwrap()
                .join("src/lib.rs")
                .to_str()
                .unwrap()
        );
    });
}
