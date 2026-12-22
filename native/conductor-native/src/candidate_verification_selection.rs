//! Pure nodeid admission, test-selection, and waiver activation decisions.

use super::finding;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};

pub(super) fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn has_class(change: &Value, class: &str) -> bool {
    change["classes"]
        .as_array()
        .is_some_and(|classes| classes.iter().any(|item| item == class))
}

pub(super) fn gated_nodeids(request: &Value) -> Result<Value, String> {
    let entries = request["entries"]
        .as_array()
        .ok_or("gated entries must be a list")?;
    let grandfathered = request["grandfathered"]
        .as_object()
        .ok_or("grandfathered nodeids must be an object")?;
    let mut gated = Map::new();
    for change in entries {
        if !has_class(change, "test") && !has_class(change, "native") {
            continue;
        }
        let path = change["path"].as_str().ok_or("gated test requires path")?;
        if path.ends_with(".patch") {
            continue;
        }
        if !path.ends_with(".py") && !has_class(change, "native") {
            let added = change["old_mode"] == "000000"
                || change["old_oid"] == "0000000000000000000000000000000000000000";
            if added && !grandfathered.contains_key(path) {
                gated.insert(path.into(), json!([path]));
            }
            continue;
        }
        let definitions = change["definitions"]
            .as_object()
            .ok_or_else(|| format!("candidate definitions missing for {path}"))?;
        let base = change["base"].as_object();
        if definitions.iter().any(|(label, body)| {
            label.starts_with("__unsupported_test_module__")
                && base.is_none_or(|old| old.get(label) != Some(body))
        }) {
            return Err(format!(
                "native test module wiring changed in {path}; test identity expansion is required"
            ));
        }
        if has_class(change, "native")
            && !path.ends_with(".rs")
            && (has_class(change, "test") && definitions.is_empty()
                || definitions
                    .iter()
                    .any(|(label, body)| base.is_none_or(|old| old.get(label) != Some(body))))
        {
            return Err(format!("native C/C++ test identity unsupported in {path}; an explicit verified CTest-to-source mapping is required"));
        }
        if has_class(change, "native") && has_class(change, "test") && definitions.is_empty() {
            return Err(format!("native test identity unsupported in {path}; zero parsed tests cannot rule out test-generating macros"));
        }
        let excluded: HashSet<_> = grandfathered
            .get(path)
            .map(strings)
            .unwrap_or_default()
            .into_iter()
            .collect();
        let mut labels: Vec<_> = definitions
            .keys()
            .filter(|label| !label.starts_with("__unsupported_test_module__"))
            .filter(|label| base.is_none_or(|base| base.get(*label) != definitions.get(*label)))
            .filter(|label| !excluded.contains(label.as_str()))
            .map(|label| format!("{path}::{label}"))
            .collect();
        labels.sort();
        if !labels.is_empty() {
            gated.insert(path.into(), json!(labels));
        }
    }
    Ok(Value::Object(gated))
}

pub(super) fn plan(request: &Value) -> Result<Value, String> {
    let changes = request["changes"]
        .as_array()
        .ok_or("candidate changes must be a list")?;
    let mut sources = Vec::new();
    let mut changed_tests = BTreeSet::new();
    let mut high_risk = false;
    let mut graph_paths = Vec::new();
    let mut graph_triggers = Vec::new();
    for change in changes {
        let path = change["path"]
            .as_str()
            .ok_or("candidate change requires path")?;
        let test = has_class(change, "test");
        // Every change is declared to the graph, so the candidate snapshot is
        // compared against exactly the paths the candidate touches. The graph
        // runs when any change is neither a test nor docs: deletions and
        // non-source files (config, fixtures) reach tests the import graph
        // alone would miss.
        graph_paths.push(path.to_owned());
        if !test && !has_class(change, "docs") {
            graph_triggers.push(path.to_owned());
        }
        if change["deleted"] == true {
            continue;
        }
        if !test && (has_class(change, "python") || has_class(change, "native")) {
            sources.push(path.to_owned());
        }
        if test && path.ends_with(".py") {
            changed_tests.insert(path.to_owned());
        }
        high_risk |= !test && change["risk"] == "high";
    }
    if graph_triggers.is_empty() {
        graph_paths.clear();
    }
    Ok(json!({"sources": sources, "graph_paths": graph_paths,
              "graph_triggers": graph_triggers,
              "changed_tests": changed_tests, "high_risk": high_risk}))
}

pub(super) fn decide(request: &Value) -> Result<Value, String> {
    let sources = strings(&request["sources"]);
    let mut tests: BTreeSet<_> = strings(&request["graph_tests"]).into_iter().collect();
    tests.extend(strings(&request["changed_tests"]));
    let contract_sources: BTreeSet<_> = strings(&request["contract_sources"]).into_iter().collect();
    let contract_targets = strings(&request["contract_targets"]);
    let contract_test_paths: BTreeSet<_> = strings(&request["contract_test_paths"])
        .into_iter()
        .collect();
    let native = request["native_tests"]
        .as_object()
        .ok_or("native tests must be an object")?;
    let mut graph = request["graph"]
        .as_object()
        .cloned()
        .ok_or("selection graph must be an object")?;
    let native_files: BTreeSet<_> = native.values().flat_map(strings).collect();
    let native_count: usize = native
        .values()
        .map(|files| files.as_array().map_or(0, Vec::len))
        .sum();
    graph.insert("native_test_files".into(), json!(native_count));
    graph.insert("contract_targets".into(), json!(contract_targets));
    graph.insert(
        "contract_test_files".into(),
        json!(contract_test_paths.len()),
    );
    let mut findings = Vec::new();
    if let Some(error) = request["graph_error"].as_str() {
        findings.push(finding(
            "test-evidence",
            "graph-evidence-incomplete",
            "critical",
            format!("dependency/call-graph test selection failed closed: {error}"),
            None,
            None,
            None,
        ));
    }
    let uncovered: Vec<_> = sources
        .into_iter()
        .filter(|source| !native.contains_key(source) && !contract_sources.contains(source))
        .collect();
    if !uncovered.is_empty() && tests.is_empty() {
        findings.push(finding(
            "test-evidence",
            "no-targeted-tests",
            "high",
            "changed production code has no graph-selected or convention-matched tests".into(),
            None,
            None,
            Some(json!({"source_paths": uncovered})),
        ));
    }
    // A complete selection runs only what the graph reached; config and data
    // it cannot map ran nothing. An incomplete one runs the whole inventory.
    let triggers: BTreeSet<_> = strings(&request["graph_triggers"]).into_iter().collect();
    let unmapped: Vec<_> = if graph.get("complete") == Some(&Value::Bool(true)) {
        strings(graph.get("unmapped").unwrap_or(&Value::Null))
            .into_iter()
            .filter(|path| triggers.contains(path) && !contract_sources.contains(path))
            .collect()
    } else {
        Vec::new()
    };
    if !unmapped.is_empty() {
        findings.push(finding(
            "test-evidence",
            "unmapped-changes",
            "medium",
            "changed config or data files map to no test, so no test ran because of them".into(),
            None,
            None,
            Some(json!({"paths": unmapped})),
        ));
    }
    let mut evidence_tests: BTreeSet<_> = tests.union(&native_files).cloned().collect();
    evidence_tests.extend(contract_test_paths);
    if request["high_risk"] == true
        && !evidence_tests.is_empty()
        && request["property_evidence"] != true
    {
        findings.push(finding(
            "test-evidence",
            "missing-property-or-mutation-evidence",
            "high",
            "high-risk logic lacks property/parameterized/mutation-style test evidence".into(),
            None,
            None,
            None,
        ));
    }
    Ok(json!({"tests": tests, "graph": graph, "findings": findings,
              "evidence_tests": evidence_tests}))
}

pub(super) fn waiver_states(request: &Value) -> Result<Value, String> {
    let waivers = request["waivers"]
        .as_array()
        .ok_or("mutation waivers must be a list")?;
    let base = request["base"].as_str();
    let mut states = Vec::with_capacity(waivers.len());
    for waiver in waivers {
        let id = waiver["id"].as_str().ok_or("mutation waiver requires id")?;
        let path = waiver["path"]
            .as_str()
            .ok_or("mutation waiver requires path")?;
        let mut active = base == waiver["integration_base"].as_str();
        let mut reason = String::new();
        if !active {
            reason = "candidate base commit is not the pinned integration base".into();
        } else if waiver["file_ok"] != true {
            active = false;
            reason = "test file missing or drifted from pinned sha256".into();
        } else if let Some(source) = waiver["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|source| source["ok"] != true)
        {
            active = false;
            let source_path = source["path"].as_str().unwrap_or("");
            reason = format!("pinned source {source_path} missing or drifted from pinned sha256");
        }
        states.push(json!({"id": id, "path": path, "active": active, "reason": reason}));
    }
    Ok(json!(states))
}
