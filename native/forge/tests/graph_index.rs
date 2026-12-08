//! End-to-end native graph indexing fixtures. No Python interpreter or external indexer.

#[path = "support/forge_binary.rs"]
mod forge_binary;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "forge-native-graph-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, path: &str, content: &str) {
        let target = self.0.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, content).unwrap();
    }

    fn run(&self, args: &[&str]) -> Value {
        let output = Command::new(forge_binary::path())
            .args(["graph", "--host"])
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn fails(&self, args: &[&str], expected: &str) {
        let output = Command::new(forge_binary::path())
            .args(["graph", "--host"])
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
    }

    fn db(&self) -> PathBuf {
        self.0.join(".forge/graph.db")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn names(rows: &Value) -> Vec<String> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| row["qualified_name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn python_imports_and_local_calls_have_directed_edges() {
    let fixture = Fixture::new();
    fixture.write("pkg/target.py", "def café():\n    return 1\n");
    fixture.write(
        "pkg/caller.py",
        "from pkg.target import café\n\ndef invoke():\n    return café()\n",
    );
    let report = fixture.run(&["index"]);
    assert_eq!(report["authority"], "forge-native-structural-graph");
    assert_eq!(report["files"], 2);
    assert_eq!(report["resolved_calls"], 1);
    assert_eq!(report["embeddings"], "absent");
    assert!(fixture.db().is_file());
    assert!(!fixture.0.join(".code-review-graph/graph.db").exists());

    let target = fixture.run(&["context", "pkg/target.py", "--symbol", "café"]);
    assert_eq!(target["graph_status"], "ok");
    assert_eq!(names(&target["callers"]), vec!["pkg/caller.py::invoke"]);
    assert_eq!(target["callers"][0]["line"], 4);
    let caller = fixture.run(&["context", "pkg/caller.py", "--symbol", "invoke"]);
    assert_eq!(names(&caller["callees"]), vec!["pkg/target.py::café"]);
}

#[test]
fn native_languages_have_local_calls_literal_dependencies_and_conservative_coverage() {
    let fixture = Fixture::new();
    fixture.write("src/shared.h", "int helper(void);\n");
    fixture.write("src/sample.c", "#include \"shared.h\"\nint helper(void) { return 1; } int caller(void) { return helper(); }\n");
    fixture.write(
        "src/sample.cpp",
        "namespace sample { int helper() { return 1; } int caller() { return helper(); } }\n",
    );
    fixture.write(
        "web/dependency.ts",
        "export function target() { return 1; }\n",
    );
    fixture.write("web/caller.ts", "import { target } from './dependency.js';\nfunction helper() { return 1; } function caller() { return helper(); }\n");
    fixture.write(
        "web/sample.js",
        "function helper() { return 1; } function caller() { return helper(); }\n",
    );
    let report = fixture.run(&["index"]);
    assert_eq!(report["files"], 6);
    assert_eq!(report["resolved_calls"], 4);
    let db = rusqlite::Connection::open(fixture.db()).unwrap();
    let edges: Vec<(String,String)> = db.prepare("SELECT source_qualified,target_qualified FROM edges WHERE kind='IMPORTS' ORDER BY source_qualified")
        .unwrap().query_map([], |row| Ok((row.get(0)?,row.get(1)?))).unwrap().collect::<Result<_,_>>().unwrap();
    assert_eq!(
        edges,
        vec![
            (
                "src/sample.c::<module>".into(),
                "src/shared.h::<module>".into()
            ),
            (
                "web/caller.ts::<module>".into(),
                "web/dependency.ts::<module>".into()
            )
        ]
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM files WHERE unresolved=1", [], |row| {
            row.get::<_, usize>(0)
        })
        .unwrap(),
        6
    );
    assert_eq!(
        db.query_row(
            "SELECT value FROM index_meta WHERE key='coverage_complete'",
            [],
            |row| row.get::<_, String>(0)
        )
        .unwrap(),
        "false"
    );
    let context = fixture.run(&["context", "src/sample.cpp", "--symbol", "sample::helper"]);
    assert_eq!(
        names(&context["callers"]),
        vec!["src/sample.cpp::sample::caller"]
    );
}

#[test]
fn rust_crate_path_resolves_and_ambiguous_bare_name_stays_unresolved() {
    let fixture = Fixture::new();
    fixture.write("src/util.rs", "pub fn target() -> i32 { 1 }\n");
    fixture.write("other/util.rs", "pub fn target() -> i32 { 2 }\n");
    fixture.write(
        "src/main.rs",
        "mod util;\nfn invoke() -> i32 { crate::util::target() }\nfn unknown() -> i32 { target() }\n",
    );
    let report = fixture.run(&["index"]);
    assert_eq!(report["resolved_calls"], 0); // two util.rs paths make crate mapping ambiguous
    assert_eq!(report["unresolved_calls"], 2);

    fs::remove_file(fixture.0.join("other/util.rs")).unwrap();
    let report = fixture.run(&["index"]);
    assert_eq!(report["resolved_calls"], 1);
    assert_eq!(report["unresolved_calls"], 1);
    let target = fixture.run(&["context", "src/util.rs", "--symbol", "target"]);
    assert_eq!(names(&target["callers"]), vec!["src/main.rs::invoke"]);
    let unknown = fixture.run(&["context", "src/main.rs", "--symbol", "unknown"]);
    assert!(unknown["callees"].as_array().unwrap().is_empty());
}

#[test]
fn edits_are_stale_until_refresh_and_deletion_prunes_relationships() {
    let fixture = Fixture::new();
    fixture.write(
        "pkg/a.py",
        "from pkg.b import target\ndef invoke():\n    target()\n",
    );
    fixture.write("pkg/b.py", "def target():\n    return 1\n");
    fixture.run(&["index"]);
    fixture.write("pkg/b.py", "def target():\n    return 2\n");
    let stale = fixture.run(&["context", "pkg/b.py", "--symbol", "target"]);
    assert_eq!(stale["graph_status"], "stale (indexed source hash differs)");
    assert!(stale["callers"].as_array().unwrap().is_empty());

    fixture.run(&["index"]);
    let fresh = fixture.run(&["context", "pkg/b.py", "--symbol", "target"]);
    assert_eq!(fresh["graph_status"], "ok");
    fs::remove_file(fixture.0.join("pkg/b.py")).unwrap();
    let report = fixture.run(&["index"]);
    assert_eq!(report["files"], 1);
    assert_eq!(report["resolved_calls"], 0);
    assert_eq!(report["unresolved_calls"], 1);
    let caller = fixture.run(&["context", "pkg/a.py", "--symbol", "invoke"]);
    assert!(caller["callees"].as_array().unwrap().is_empty());
}

#[test]
fn parse_failure_preserves_previous_complete_snapshot() {
    let fixture = Fixture::new();
    fixture.write("pkg/valid.py", "def working():\n    return 1\n");
    fixture.run(&["index"]);
    let before = fs::read(fixture.db()).unwrap();
    fixture.write("pkg/broken.py", "def broken(:\n    pass\n");
    fixture.fails(&["index"], "parse source: pkg/broken.py");
    assert_eq!(fs::read(fixture.db()).unwrap(), before);
    let context = fixture.run(&["context", "pkg/valid.py", "--symbol", "working"]);
    assert_eq!(context["graph_status"], "ok");
    assert!(!Path::new(&fixture.0.join(".code-review-graph/graph.db")).exists());
}

#[test]
fn dirty_peer_invalidates_cache_and_current_symbol_locations_are_reparsed() {
    let fixture = Fixture::new();
    fixture.write(
        "pkg/a.py",
        "from pkg.b import target\ndef invoke():\n    return target()\n",
    );
    fixture.write("pkg/b.py", "def target():\n    return 1\n");
    fixture.run(&["index"]);
    let first = fixture.run(&["context", "pkg/b.py", "--symbol", "target"]);
    assert_eq!(first["cache_status"], "miss");
    assert_eq!(
        fixture.run(&["context", "pkg/b.py", "--symbol", "target"])["cache_status"],
        "hit"
    );
    fixture.write("pkg/a.py", "def invoke():\n    return 2\n");
    let dirty = fixture.run(&["context", "pkg/b.py", "--symbol", "target"]);
    assert_eq!(dirty["cache_status"], "miss");
    assert_eq!(
        dirty["graph_status"],
        "stale (relationship endpoint differs)"
    );
    assert!(dirty["callers"].as_array().unwrap().is_empty());
    fixture.write(
        "pkg/b.py",
        "def unrelated():\n    return 0\n\ndef target():\n    return 3\n",
    );
    let moved = fixture.run(&["context", "pkg/b.py", "--symbol", "target"]);
    assert_eq!(moved["source"]["line_start"], 4);
    assert!(moved["source"]["text"]
        .as_str()
        .unwrap()
        .contains("return 3"));
    assert!(!moved["source"]["text"]
        .as_str()
        .unwrap()
        .contains("unrelated"));
    fixture.fails(
        &[
            "context",
            "pkg/b.py",
            "--expected-source-hash",
            first["source_hash"].as_str().unwrap(),
        ],
        "source hash changed",
    );
    fs::remove_file(fixture.0.join("pkg/a.py")).unwrap();
    assert!(
        fixture.run(&["context", "pkg/b.py", "--symbol", "target"])["callers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn shared_adapter_selects_indirect_tests_and_unknown_inventory_broadens() {
    use conductor_native::graph_context::dispatch;
    use serde_json::json;
    let fixture = Fixture::new();
    fixture.write("pkg/leaf.py", "def leaf():\n    return 1\n");
    fixture.write(
        "pkg/wrapper.py",
        "from pkg.leaf import leaf\ndef wrapper():\n    return leaf()\n",
    );
    fixture.write(
        "tests/test_indirect.py",
        "from pkg.wrapper import wrapper\ndef test_indirect():\n    return wrapper() == 1\n",
    );
    fixture.write(
        "tests/test_other.py",
        "def test_other():\n    return True\n",
    );
    fixture.run(&["index"]);
    let input = json!({"repo": fixture.0, "paths": ["pkg/leaf.py"]});
    let plan = dispatch("test_selection", &input).unwrap();
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(plan["paths"], json!(["tests/test_indirect.py"]));
    let relations = dispatch(
        "relationships",
        &json!({"repo": fixture.0, "file_path": "pkg/leaf.py", "target_symbol": "leaf"}),
    )
    .unwrap();
    assert_eq!(relations["status"], "ok");
    assert_eq!(
        relations["callers"][0]["qualified_name"],
        "pkg/wrapper.py::wrapper"
    );
    fixture.write(
        "tests/test_added.py",
        "from pkg.leaf import leaf\ndef test_added():\n    return leaf()\n",
    );
    let dirty = dispatch("test_selection", &input).unwrap();
    assert_eq!(dirty["complete"], false);
    assert_eq!(dirty["scope"], "full-test-inventory-fallback");
    assert!(dirty["paths"]
        .as_array()
        .unwrap()
        .contains(&json!("tests/test_added.py")));
    assert!(dirty["paths"]
        .as_array()
        .unwrap()
        .contains(&json!("tests/test_other.py")));
    fixture.run(&["index"]);
    let refreshed = dispatch("test_selection", &input).unwrap();
    assert_eq!(refreshed["complete"], true);
    assert_eq!(
        refreshed["paths"],
        json!(["tests/test_added.py", "tests/test_indirect.py"])
    );
}

const CANDIDATE_FILES: [(&str, &str); 4] = [
    ("pkg/leaf.py", "def leaf():\n    return 1\n"),
    (
        "pkg/wrapper.py",
        "from pkg.leaf import leaf\ndef wrapper():\n    return leaf()\n",
    ),
    (
        "tests/test_indirect.py",
        "from pkg.wrapper import wrapper\ndef test_indirect():\n    return wrapper() == 1\n",
    ),
    (
        "tests/test_other.py",
        "def test_other():\n    return True\n",
    ),
];

fn candidate_plan(base: &Fixture, edits: &[(&str, &str)], paths: &[&str]) -> (Value, Fixture) {
    use conductor_native::graph_context::dispatch;
    use serde_json::json;
    let candidate = Fixture::new();
    for (path, text) in CANDIDATE_FILES {
        candidate.write(path, text);
    }
    for (path, text) in edits {
        candidate.write(path, text);
    }
    let plan = dispatch(
        "test_selection",
        &json!({"repo": base.0, "paths": paths, "inventory_root": candidate.0}),
    )
    .unwrap();
    (plan, candidate)
}

fn candidate_base() -> Fixture {
    let base = Fixture::new();
    for (path, text) in CANDIDATE_FILES {
        base.write(path, text);
    }
    base.run(&["index"]);
    base
}

#[test]
fn covered_candidate_snapshot_selects_only_reverse_dependencies() {
    let base = candidate_base();
    let (plan, _candidate) = candidate_plan(
        &base,
        &[("pkg/leaf.py", "def leaf():\n    return 2\n")],
        &["pkg/leaf.py"],
    );
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(plan["scope"], "transitive-reverse-dependencies");
    assert_eq!(plan["paths"], serde_json::json!(["tests/test_indirect.py"]));
}

#[test]
fn candidate_snapshot_selects_unknown_new_tests_explicitly() {
    let base = candidate_base();
    let (plan, _candidate) = candidate_plan(
        &base,
        &[
            ("pkg/leaf.py", "def leaf():\n    return 2\n"),
            ("tests/test_new.py", "def test_new():\n    return True\n"),
        ],
        &["pkg/leaf.py", "tests/test_new.py"],
    );
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(
        plan["paths"],
        serde_json::json!(["tests/test_indirect.py", "tests/test_new.py"])
    );
}

#[test]
fn candidate_snapshot_the_graph_cannot_verify_falls_back() {
    let base = candidate_base();
    for (edits, reason) in [
        // a test the graph never saw that the diff does not declare
        (
            vec![("tests/test_new.py", "def test_new():\n    return True\n")],
            None,
        ),
        // a changed source the declared paths do not mention
        (
            vec![
                ("pkg/leaf.py", "def leaf():\n    return 2\n"),
                ("pkg/wrapper.py", "def wrapper():\n    return 3\n"),
            ],
            Some("candidate source differs from the graph outside the declared changed paths"),
        ),
        // a new non-test source file
        (
            vec![
                ("pkg/leaf.py", "def leaf():\n    return 2\n"),
                ("pkg/extra.py", "def extra():\n    return 1\n"),
            ],
            Some("candidate adds a source file the graph has never indexed"),
        ),
    ] {
        let (plan, _candidate) = candidate_plan(&base, &edits, &["pkg/leaf.py"]);
        if let Some(reason) = reason {
            assert_eq!(plan["complete"], false, "{plan}");
            assert_eq!(plan["scope"], "full-test-inventory-fallback");
            assert!(plan["reasons"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!(reason)));
            assert!(plan["paths"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("tests/test_other.py")));
        } else {
            // an undeclared but unseen test is selected, never silently dropped
            assert!(plan["paths"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("tests/test_new.py")));
        }
    }
    // a declared source the candidate deletes still resolves through the graph
    let candidate = Fixture::new();
    for (path, text) in &CANDIDATE_FILES[1..] {
        candidate.write(path, text);
    }
    let plan = conductor_native::graph_context::dispatch(
        "test_selection",
        &serde_json::json!({"repo": base.0, "paths": ["pkg/leaf.py"], "inventory_root": candidate.0}),
    )
    .unwrap();
    assert_eq!(plan["paths"], serde_json::json!(["tests/test_indirect.py"]));
}

#[test]
fn bounded_subgraphs_keep_requested_source_and_reject_old_expansion_generations() {
    let fixture = Fixture::new();
    fixture.write("pkg/leaf.py", "def leaf():\n    return 1\n");
    for index in 0..8 {
        fixture.write(
            &format!("pkg/caller{index}.py"),
            "from pkg.leaf import leaf\ndef caller():\n    return leaf()\n",
        );
    }
    fixture.run(&["index"]);
    let output = fixture.run(&[
        "context",
        "pkg/leaf.py",
        "--symbol",
        "leaf",
        "--max-tokens",
        "1024",
        "--max-nodes",
        "1",
        "--max-depth",
        "2",
    ]);
    let bytes = serde_json::to_vec(&output).unwrap().len();
    assert!(bytes <= 1024);
    assert!(output["estimated_tokens"].as_u64().unwrap() as usize >= bytes);
    assert_eq!(output["tokenizer"], "utf8-byte-upper-bound");
    assert!(output["source"]["text"]
        .as_str()
        .unwrap()
        .contains("def leaf"));
    assert!(
        output["callers"].as_array().unwrap().len() + output["callees"].as_array().unwrap().len()
            <= 1
    );
    let depth_zero = fixture.run(&["context", "pkg/leaf.py", "--max-depth", "0"]);
    assert!(depth_zero["callers"].as_array().unwrap().is_empty());
    fixture.write("pkg/leaf.py", "def leaf():\n    return 2\n");
    fixture.run(&["index"]);
    fixture.fails(
        &[
            "context",
            "pkg/leaf.py",
            "--expected-generation",
            output["generation"].as_str().unwrap(),
        ],
        "graph generation changed",
    );
}

#[test]
fn unchanged_index_reuses_all_facts_and_an_edit_only_parses_one_file() {
    let fixture = Fixture::new();
    for index in 0..200 {
        let source = (0..30)
            .map(|name| format!("def op{name}():\n    return {name}\n"))
            .collect::<String>();
        fixture.write(&format!("pkg/module{index}.py"), &source);
    }
    let cold = fixture.run(&["index"]);
    let snapshot = fs::read(fixture.db()).unwrap();
    let reused = fixture.run(&["index"]);
    assert_eq!(cold["parsed_files"], 200);
    assert_eq!(reused["parsed_files"], 0);
    assert_eq!(reused["reused_files"], 200);
    assert_eq!(fs::read(fixture.db()).unwrap(), snapshot);
    fixture.write("pkg/module17.py", "def changed():\n    return 17\n");
    let edited = fixture.run(&["index"]);
    assert_eq!(edited["parsed_files"], 1);
    assert_eq!(edited["reused_files"], 199);
    eprintln!("graph refresh fixture (200 files/6000 definitions): cold={} ms, unchanged={} ms, one-edit={} ms", cold["elapsed_ms"], reused["elapsed_ms"], edited["elapsed_ms"]);
}

#[test]
fn same_size_import_edit_retargets_edges_and_invalidates_generation() {
    let fixture = Fixture::new();
    fixture.write("pkg/a.py", "def op(): return 1\n");
    fixture.write("pkg/b.py", "def op(): return 2\n");
    fixture.write(
        "pkg/caller.py",
        "from pkg.a import op\ndef caller(): return op()\n",
    );
    fixture.run(&["index"]);
    let before = fixture.run(&["context", "pkg/caller.py", "--symbol", "caller"]);
    assert_eq!(names(&before["callees"]), vec!["pkg/a.py::op"]);
    fixture.write(
        "pkg/caller.py",
        "from pkg.b import op\ndef caller(): return op()\n",
    );
    let report = fixture.run(&["index"]);
    assert_eq!(report["parsed_files"], 1);
    assert_eq!(report["reused_files"], 2);
    let after = fixture.run(&["context", "pkg/caller.py", "--symbol", "caller"]);
    assert_eq!(names(&after["callees"]), vec!["pkg/b.py::op"]);
    assert_ne!(before["generation"], after["generation"]);
    assert_eq!(after["cache_status"], "miss");
}

#[test]
fn large_unresolved_inventory_uses_per_file_flags_without_metadata_overflow() {
    use conductor_native::graph_context::dispatch;
    use serde_json::json;
    let fixture = Fixture::new();
    let mut noisy_paths = Vec::new();
    for index in 0..160 {
        let path = format!("pkg/component_with_a_long_but_valid_name_{index:03}.py");
        fixture.write(&path, &format!("from pkg.absent_{index:03} import noisy\n"));
        noisy_paths.push(path);
    }
    assert!(serde_json::to_vec(&noisy_paths).unwrap().len() > 4096);
    fixture.write("pkg/clean.py", "def clean(): return 1\n");
    fixture.write(
        "tests/test_clean.py",
        "from pkg.clean import clean\ndef test_clean(): return clean()\n",
    );
    fixture.run(&["index"]);
    assert_eq!(
        fixture.run(&["context", "pkg/clean.py", "--symbol", "clean"])["graph_status"],
        "ok"
    );
    let clean = dispatch(
        "test_selection",
        &json!({"repo": fixture.0, "paths": ["pkg/clean.py"]}),
    )
    .unwrap();
    assert_eq!(clean["complete"], true, "{clean}");
    assert_eq!(clean["paths"], json!(["tests/test_clean.py"]));
    assert_eq!(clean["metadata"]["unresolved_files_count"], "160");
    assert!(clean["metadata"].get("unresolved_files").is_none());
    let noisy = dispatch(
        "test_selection",
        &json!({"repo": fixture.0, "paths": [noisy_paths[0]]}),
    )
    .unwrap();
    assert_eq!(noisy["complete"], false);
    assert!(noisy["reasons"].as_array().unwrap().contains(&json!(
        "affected source has unresolved or dynamic dependencies"
    )));
    assert_eq!(fixture.run(&["index"])["parsed_files"], 0);
}

fn plan_with_extras(
    extras: &[(&str, &str)],
    edits: &[(&str, &str)],
    paths: &[&str],
) -> serde_json::Value {
    let base = Fixture::new();
    let candidate = Fixture::new();
    for (path, text) in CANDIDATE_FILES.iter().chain(extras) {
        base.write(path, text);
        candidate.write(path, text);
    }
    base.run(&["index"]);
    for (path, text) in edits {
        candidate.write(path, text);
    }
    conductor_native::graph_context::dispatch(
        "test_selection",
        &serde_json::json!({"repo": base.0, "paths": paths, "inventory_root": candidate.0}),
    )
    .unwrap()
}

const LEAF_EDIT: (&str, &str) = ("pkg/leaf.py", "def leaf():\n    return 2\n");

#[test]
fn a_declared_new_module_has_no_dependents_and_does_not_force_fallback() {
    let plan = plan_with_extras(
        &[],
        &[LEAF_EDIT, ("pkg/extra.py", "def extra():\n    return 1\n")],
        &["pkg/leaf.py", "pkg/extra.py"],
    );
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(plan["paths"], serde_json::json!(["tests/test_indirect.py"]));
}

#[test]
fn a_test_behind_a_nonliteral_import_is_left_to_its_record_and_a_literal_one_is_an_edge() {
    let dynamic = [
        (
            "pkg/loader.py",
            "import importlib\ndef load(name):\n    return importlib.import_module(name)\n",
        ),
        (
            "tests/test_loader.py",
            "from pkg.loader import load\ndef test_load():\n    return load('x')\n",
        ),
    ];
    // Only a recorded run of test_loader could show it reaches pkg/leaf.py.
    let plan = plan_with_extras(&dynamic, &[LEAF_EDIT], &["pkg/leaf.py"]);
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(plan["paths"], serde_json::json!(["tests/test_indirect.py"]));
    let literal = [
        (
            "pkg/loader.py",
            "import importlib\ndef load():\n    return importlib.import_module('pkg.leaf')\n",
        ),
        (
            "tests/test_loader.py",
            "from pkg.loader import load\ndef test_load():\n    return load()\n",
        ),
        (
            "tests/test_skip.py",
            "import pytest\nleaf = pytest.importorskip('pkg.leaf')\ndef test_skip():\n    assert leaf\n",
        ),
    ];
    let plan = plan_with_extras(&literal, &[LEAF_EDIT], &["pkg/leaf.py"]);
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(
        plan["paths"],
        serde_json::json!([
            "tests/test_indirect.py",
            "tests/test_loader.py",
            "tests/test_skip.py"
        ])
    );
}

#[test]
fn a_stdlib_or_unrelated_call_does_not_widen_selection() {
    let extras = [
        (
            "pkg/util.py",
            "import json\ndef dump(x):\n    return json.dumps(x)\n",
        ),
        (
            "tests/test_util.py",
            "from pkg.util import dump\ndef test_dump():\n    return dump(1)\n",
        ),
    ];
    let plan = plan_with_extras(&extras, &[LEAF_EDIT], &["pkg/leaf.py"]);
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(plan["paths"], serde_json::json!(["tests/test_indirect.py"]));
}

#[test]
fn a_conftest_falls_back_and_a_data_file_selects_nothing() {
    let conftest = [("tests/conftest.py", "import pytest\n")];
    let plan = plan_with_extras(
        &conftest,
        &[("tests/conftest.py", "import pytest\nX = 1\n")],
        &["tests/conftest.py"],
    );
    assert_eq!(plan["complete"], false, "{plan}");
    assert!(plan["reasons"].to_string().contains("conftest.py"));
    let reader = [(
        "tests/test_reader.py",
        "def test_reader():\n    return open('tests/data/table.json').read()\n",
    )];
    let plan = plan_with_extras(
        &reader,
        &[("tests/data/table.json", "{}")],
        &["tests/data/table.json"],
    );
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(plan["paths"], serde_json::json!([]));
}

#[test]
fn a_changed_lock_file_falls_back_to_every_test() {
    let plan = plan_with_extras(
        &[("uv.lock", "version = 1\n")],
        &[("uv.lock", "version = 2\n")],
        &["uv.lock"],
    );
    assert_eq!(plan["complete"], false, "{plan}");
    assert!(plan["reasons"].to_string().contains("lock file"), "{plan}");
}

#[test]
fn a_changed_c_cpp_or_cuda_file_falls_back_even_when_a_test_names_it() {
    let native = [
        ("csrc/ops.cpp", "int ops() { return 1; }\n"),
        ("csrc/ops.h", "int ops();\n"),
        ("csrc/scan.cu", "__global__ void scan() {}\n"),
        (
            "tests/test_build.py",
            "def test_build():\n    assert 'csrc/ops.cpp'\n",
        ),
    ];
    for (path, text) in [
        ("csrc/ops.cpp", "int ops() { return 2; }\n"),
        ("csrc/ops.h", "int ops(void);\n"),
        ("csrc/scan.cu", "__global__ void scan() { }\n"),
    ] {
        let plan = plan_with_extras(&native, &[(path, text)], &[path]);
        assert_eq!(plan["complete"], false, "{path}: {plan}");
        assert!(
            plan["reasons"].to_string().contains("C, C++ or CUDA"),
            "{path}: {plan}"
        );
        assert!(
            plan["paths"].to_string().contains("tests/test_build.py"),
            "{path}: {plan}"
        );
    }
}

#[test]
fn a_changed_build_definition_falls_back_but_a_document_does_not() {
    let build = [
        ("pkg/setup.py", "from setuptools import setup\nsetup()\n"),
        ("native/CMakeLists.txt", "project(ops)\n"),
        ("native/flags.cmake", "set(OPT -O2)\n"),
        ("native/meson.build", "project('ops', 'c')\n"),
        ("native/Makefile", "all:\n\ttrue\n"),
        ("sub/GNUmakefile", "all:\n\ttrue\n"),
        ("x/rules.mk", "OPT = -O2\n"),
        ("README.md", "one\n"),
        (
            "tests/test_build.py",
            "def test_build():\n    assert 'pkg/setup.py'\n",
        ),
    ];
    for (path, text) in [
        (
            "pkg/setup.py",
            "from setuptools import setup\nsetup(name='ops')\n",
        ),
        ("native/CMakeLists.txt", "project(ops C)\n"),
        ("native/flags.cmake", "set(OPT -O3)\n"),
        ("native/meson.build", "project('ops', 'cpp')\n"),
        ("native/Makefile", "all:\n\tfalse\n"),
        ("sub/GNUmakefile", "all:\n\tfalse\n"),
        ("x/rules.mk", "OPT = -O3\n"),
    ] {
        let plan = plan_with_extras(&build, &[(path, text)], &[path]);
        assert_eq!(plan["complete"], false, "{path}: {plan}");
        assert!(
            plan["reasons"].to_string().contains("build definition"),
            "{path}: {plan}"
        );
    }
    let plan = plan_with_extras(&build, &[("README.md", "two\n")], &["README.md"]);
    assert_eq!(plan["complete"], true, "{plan}");
}

#[test]
fn a_test_that_runs_a_changed_script_by_path_is_selected() {
    let script = [
        ("scripts/run.sh", "echo one\n"),
        (
            "tests/test_run.py",
            "import subprocess\ndef test_run():\n    subprocess.run(['bash', 'scripts/run.sh'], check=True)\n",
        ),
    ];
    let plan = plan_with_extras(
        &script,
        &[("scripts/run.sh", "echo two\n")],
        &["scripts/run.sh"],
    );
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(plan["paths"], serde_json::json!(["tests/test_run.py"]));
}

#[test]
fn a_test_importing_a_package_reexport_is_selected_for_the_defining_module() {
    let adaptation = ("lib/adaptation.py", "def adapt():\n    return 1\n");
    let test = (
        "tests/test_reexport.py",
        "from lib import adapt\ndef test_adapt():\n    return adapt() == 1\n",
    );
    let edit = ("lib/adaptation.py", "def adapt():\n    return 2\n");
    for init in [
        "from .adaptation import adapt\n",
        "from lib.adaptation import adapt\n",
        "from .adaptation import adapt as adapt\n",
        "try:\n    from .adaptation import adapt\nexcept ImportError:\n    adapt = None\n",
        "from .adaptation import *\n",
    ] {
        let extras = [("lib/__init__.py", init), adaptation, test];
        let plan = plan_with_extras(&extras, &[edit], &["lib/adaptation.py"]);
        assert_eq!(plan["complete"], true, "{init}: {plan}");
        assert_eq!(
            plan["paths"],
            serde_json::json!(["tests/test_reexport.py"]),
            "{init}"
        );
    }
    let src_layout = [
        ("src/conductor/__init__.py", ""),
        ("src/conductor/widget.py", "def go():\n    return 1\n"),
        (
            "tests/test_widget.py",
            "from conductor.widget import go\ndef test_go():\n    return go() == 1\n",
        ),
    ];
    let plan = plan_with_extras(
        &src_layout,
        &[("src/conductor/widget.py", "def go():\n    return 2\n")],
        &["src/conductor/widget.py"],
    );
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(plan["paths"], serde_json::json!(["tests/test_widget.py"]));
}

fn select_in(fixture: &Fixture, paths: &[&str]) -> Value {
    conductor_native::graph_context::dispatch(
        "test_selection",
        &serde_json::json!({"repo": fixture.0, "paths": paths}),
    )
    .unwrap()
}

const EXTENSION: [(&str, &str); 8] = [
    (
        "native/fast/Cargo.toml",
        "[package]\nname = \"fast-core\"\nversion = \"0.1.0\"\n[lib]\ncrate-type = [\"cdylib\"]\n",
    ),
    (
        "native/fast/pyproject.toml",
        "[build-system]\nbuild-backend = \"maturin\"\n[tool.maturin]\nmodule-name = \"fast_native\"\n",
    ),
    (
        "native/fast/src/lib.rs",
        "mod kernel;\npub fn entry() -> i32 { kernel::run() + std::cmp::max(1, 2) }\n",
    ),
    (
        "native/fast/src/kernel.rs",
        "pub fn run() -> i32 { Vec::<i32>::new().len() as i32 }\n",
    ),
    (
        "native/fast/build.rs",
        "fn main() { println!(\"cargo:rerun-if-changed=src\"); }\n",
    ),
    (
        "pkg/fast.py",
        "import fast_native\ndef go():\n    return fast_native.entry()\n",
    ),
    (
        "tests/test_fast.py",
        "from pkg.fast import go\ndef test_go():\n    assert go()\n",
    ),
    (
        "tests/test_skip.py",
        "import pytest\nnative = pytest.importorskip('fast_native')\ndef test_skip():\n    assert native\n",
    ),
];

#[test]
fn every_file_of_a_maturin_crate_selects_the_tests_that_import_its_module() {
    let fixture = Fixture::new();
    for (path, text) in EXTENSION {
        fixture.write(path, text);
    }
    fixture.write(
        "tests/test_other.py",
        "def test_other():\n    assert True\n",
    );
    fixture.run(&["index"]);
    for changed in [
        "native/fast/src/kernel.rs",
        "native/fast/src/lib.rs",
        "native/fast/build.rs",
    ] {
        let plan = select_in(&fixture, &[changed]);
        assert_eq!(plan["complete"], true, "{changed}: {plan}");
        assert_eq!(
            plan["paths"],
            serde_json::json!(["tests/test_fast.py", "tests/test_skip.py"]),
            "{changed}"
        );
    }
    // Renaming the module in a manifest that is not an indexed file still rebuilds.
    fixture.write(
        "native/fast/pyproject.toml",
        "[build-system]\nbuild-backend = \"maturin\"\n[tool.maturin]\nmodule-name = \"renamed\"\n",
    );
    assert_eq!(fixture.run(&["index"])["parsed_files"], 0);
    let plan = select_in(&fixture, &["native/fast/src/kernel.rs"]);
    assert_eq!(plan["complete"], false, "{plan}");
}

#[test]
fn a_metadata_named_crate_is_reached_through_a_literal_submodule_import() {
    let fixture = Fixture::new();
    fixture.write(
        "store/Cargo.toml",
        "[package]\nname = \"store-native\"\nversion = \"0.1.0\"\n[package.metadata.maturin]\n[lib]\ncrate-type = [\"cdylib\"]\n",
    );
    fixture.write(
        "store/src/lib.rs",
        "pub fn open() -> String { String::new() }\n",
    );
    fixture.write(
        "tests/test_store.py",
        "import importlib\ndef test_open():\n    assert importlib.import_module('store_native.sub')\n",
    );
    fixture.write(
        "tests/test_other.py",
        "def test_other():\n    assert True\n",
    );
    fixture.run(&["index"]);
    let plan = select_in(&fixture, &["store/src/lib.rs"]);
    assert_eq!(plan["complete"], true, "{plan}");
    assert_eq!(plan["paths"], serde_json::json!(["tests/test_store.py"]));
}

#[test]
fn a_crate_the_graph_cannot_close_runs_every_test() {
    let fixture = Fixture::new();
    fixture.write("scripts/orphan.rs", "pub fn one() -> i32 { 1 }\n");
    fixture.write(
        "cli/Cargo.toml",
        "[package]\nname = \"cli\"\nversion = \"0.1.0\"\n",
    );
    fixture.write(
        "cli/src/main.rs",
        "mod args;\nfn main() { args::parse(); }\n",
    );
    fixture.write("cli/src/args.rs", "pub fn parse() {}\n");
    fixture.write(
        "lonely/Cargo.toml",
        "[package]\nname = \"lonely\"\nversion = \"0.1.0\"\n",
    );
    fixture.write("lonely/src/lib.rs", "pub fn alone() -> i32 { 1 }\n");
    fixture.write(
        "tests/test_other.py",
        "def test_other():\n    assert True\n",
    );
    fixture.run(&["index"]);
    for changed in ["scripts/orphan.rs", "cli/src/args.rs", "lonely/src/lib.rs"] {
        let plan = select_in(&fixture, &[changed]);
        assert_eq!(plan["complete"], false, "{changed}: {plan}");
        assert!(
            plan["reasons"]
                .to_string()
                .contains("unresolved or dynamic dependencies"),
            "{changed}: {plan}"
        );
    }
}

#[test]
fn a_change_in_a_path_or_workspace_dependency_selects_the_dependents_importers() {
    let fixture = Fixture::new();
    fixture.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"core\", \"py\", \"shared\"]\n[workspace.dependencies]\nshared = { path = \"shared\" }\n",
    );
    fixture.write(
        "shared/Cargo.toml",
        "[package]\nname = \"shared\"\nversion = \"0.1.0\"\n",
    );
    fixture.write("shared/src/lib.rs", "pub fn base() -> i32 { 1 }\n");
    fixture.write(
        "core/Cargo.toml",
        "[package]\nname = \"core-lib\"\nversion = \"0.1.0\"\n[dependencies]\nshared = { workspace = true }\n",
    );
    fixture.write(
        "core/src/lib.rs",
        "pub fn mid() -> i32 { shared::base() }\n",
    );
    fixture.write(
        "py/Cargo.toml",
        "[package]\nname = \"py-ext\"\nversion = \"0.1.0\"\n[package.metadata.maturin]\nname = \"pyext\"\n[lib]\ncrate-type = [\"cdylib\"]\n[target.'cfg(unix)'.dependencies]\ncore-lib = { path = \"../core\" }\n",
    );
    fixture.write("py/src/lib.rs", "pub fn top() -> i32 { core_lib::mid() }\n");
    fixture.write(
        "tests/test_ext.py",
        "import pyext\ndef test_ext():\n    assert pyext\n",
    );
    fixture.write(
        "tests/test_other.py",
        "def test_other():\n    assert True\n",
    );
    fixture.run(&["index"]);
    for changed in ["shared/src/lib.rs", "core/src/lib.rs"] {
        let plan = select_in(&fixture, &[changed]);
        assert_eq!(plan["complete"], true, "{changed}: {plan}");
        assert_eq!(
            plan["paths"],
            serde_json::json!(["tests/test_ext.py"]),
            "{changed}"
        );
    }
}

#[test]
fn rust_use_imports_resolve_cross_file_calls_and_record_signatures() {
    let fixture = Fixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );
    fixture.write(
        "src/helper.rs",
        "pub fn compute(value: usize) -> usize { value + 1 }\n",
    );
    fixture.write(
        "src/caller.rs",
        "use crate::helper::compute as run_compute;\npub fn entry(n: usize) -> usize { run_compute(n) }\n",
    );
    fixture.write("src/lib.rs", "pub mod helper;\npub mod caller;\n");
    fixture.run(&["index"]);
    let ctx = fixture.run(&["context", "src/helper.rs", "--symbol", "compute"]);
    assert_eq!(ctx["graph_status"], "ok", "{ctx}");
    assert_eq!(names(&ctx["callers"]), vec!["src/caller.rs::entry"]);
    let conn = rusqlite::Connection::open(fixture.db()).unwrap();
    let signature: String = conn
        .query_row(
            "SELECT signature FROM nodes WHERE qualified_name = 'src/helper.rs::compute'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        signature.contains("pub fn compute(value: usize) -> usize"),
        "unexpected Rust signature: {signature:?}"
    );
}
