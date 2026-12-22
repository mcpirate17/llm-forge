//! Deterministic construction of audit-only structural candidates.
//!
//! Python retains repository scanning and every policy-bearing decision. This module
//! receives pre-measured records and performs the allocation-heavy formatting,
//! stable identity hashing, and bounded ranking used by the audit inventory.

use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[cfg(feature = "python")]
use pyo3::exceptions::{PyKeyError, PyValueError};
#[cfg(feature = "python")]
use pyo3::prelude::*;
#[cfg(feature = "python")]
use pyo3::types::{PyDict, PyList};

#[derive(Debug)]
pub struct Candidate {
    pub id: String,
    pub category: &'static str,
    pub severity: &'static str,
    pub confidence: f64,
    pub value: i64,
    pub files: Vec<String>,
    pub location: String,
    pub evidence: String,
    pub family_shape: Option<FamilyShape>,
}

#[derive(Debug)]
pub struct FamilyShape {
    pub before_loc: i64,
    pub after_loc: i64,
    pub target_shape: String,
}

#[derive(Debug)]
pub struct CloneSite {
    pub file: String,
    pub line_start: i64,
    pub line_end: i64,
    pub name: String,
}

#[derive(Debug)]
pub struct CloneCluster {
    pub kind: String,
    pub n_sites: i64,
    pub est_bytes: i64,
    pub confidence: f64,
    pub value_score: i64,
    pub disposition: String,
    pub rationale: String,
    pub sites: Vec<CloneSite>,
}

#[derive(Debug)]
pub struct FileFamily {
    pub files: Vec<String>,
    pub similarity_min_display: String,
    pub similarity_avg_display: String,
    pub containment_min_display: String,
    pub band: String,
    pub recommended_abstraction: String,
    pub suggested_home: Option<String>,
    pub estimated_net_deleted_loc: i64,
    pub confidence: f64,
    pub before_loc: i64,
    pub after_loc: i64,
    pub target_shape: String,
    pub shared_methods_repr: String,
    pub variable_methods_repr: String,
}

#[derive(Debug)]
pub struct RuffFinding {
    pub filename: String,
    pub row: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct StructuralCandidates {
    pub dead_code: Vec<Candidate>,
    pub god_files: Vec<Candidate>,
    pub god_functions: Vec<Candidate>,
    pub duplication: Vec<Candidate>,
    pub file_families: Vec<Candidate>,
    pub imports_deps: Vec<Candidate>,
}

#[allow(clippy::too_many_arguments)]
fn candidate(
    id: String,
    category: &'static str,
    severity: &'static str,
    confidence: f64,
    value: i64,
    files: Vec<String>,
    location: String,
    evidence: String,
) -> Candidate {
    Candidate {
        id,
        category,
        severity,
        confidence,
        value,
        files,
        location,
        evidence,
        family_shape: None,
    }
}

fn stable_id(parts: impl IntoIterator<Item = String>) -> String {
    let mut sorted: Vec<String> = parts.into_iter().collect();
    sorted.sort();
    let mut hash = Sha256::new();
    for (index, part) in sorted.iter().enumerate() {
        if index != 0 {
            hash.update([0]);
        }
        hash.update(part.as_bytes());
    }
    let digest = hash.finalize();
    let mut out = String::with_capacity(20);
    for byte in &digest[..10] {
        use std::fmt::Write as _;
        write!(&mut out, "{byte:02x}").expect("writing to a String cannot fail");
    }
    out
}

fn relative_path(path_text: &str, repo: &Path) -> Result<String, String> {
    let path = PathBuf::from(path_text);
    let relative = if path.is_absolute() {
        path.strip_prefix(repo).map_err(|_| {
            format!(
                "audit candidate path {path_text:?} is outside repository {:?}",
                repo.display()
            )
        })?
    } else {
        path.as_path()
    };
    let normalized: PathBuf = relative
        .components()
        .filter(|component| !matches!(component, std::path::Component::CurDir))
        .collect();
    Ok(normalized.to_string_lossy().replace('\\', "/"))
}

fn god_file(item: &str, repo: &Path, god_file_lines: i64) -> Result<Candidate, String> {
    let (path_text, lines_text) = item
        .rsplit_once(" (")
        .ok_or_else(|| format!("malformed god-file measurement: {item:?}"))?;
    let lines = lines_text
        .strip_suffix(')')
        .ok_or_else(|| format!("malformed god-file line count: {item:?}"))?
        .parse::<i64>()
        .map_err(|error| format!("invalid god-file line count in {item:?}: {error}"))?;
    let rel = relative_path(path_text, repo)?;
    Ok(candidate(
        format!("god-file:{rel}"),
        "god_files",
        "high",
        1.0,
        lines - god_file_lines,
        vec![rel.clone()],
        rel,
        format!("{lines} lines; threshold is {god_file_lines}"),
    ))
}

fn god_function(item: &str, repo: &Path, god_func_lines: i64) -> Result<Option<Candidate>, String> {
    let Some((body, span_text)) = item.rsplit_once(" (") else {
        return Ok(None);
    };
    let Some(span_text) = span_text.strip_suffix(')') else {
        return Ok(None);
    };
    let Some((separator, line, name)) = body.match_indices(':').find_map(|(separator, _)| {
        let suffix = &body[separator + 1..];
        let (line, name) = suffix.split_once(' ')?;
        line.parse::<i64>().ok().map(|_| (separator, line, name))
    }) else {
        return Ok(None);
    };
    let path_text = &body[..separator];
    let Ok(span) = span_text.parse::<i64>() else {
        return Ok(None);
    };
    let rel = relative_path(path_text, repo)?;
    Ok(Some(candidate(
        format!("god-function:{rel}:{line}:{name}"),
        "god_functions",
        "high",
        1.0,
        span - god_func_lines,
        vec![rel.clone()],
        format!("{rel}:{line}"),
        format!("{name} spans {span_text} lines; threshold is {god_func_lines}"),
    )))
}

fn clone_candidate(cluster: CloneCluster) -> Option<Candidate> {
    if cluster.disposition == "ignore" {
        return None;
    }
    let identity = cluster.sites.iter().map(|site| {
        format!(
            "{}:{}-{}:{}",
            site.file, site.line_start, site.line_end, site.name
        )
    });
    let id = stable_id(identity);
    let files = cluster
        .sites
        .iter()
        .map(|site| site.file.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let location = cluster
        .sites
        .iter()
        .take(8)
        .map(|site| format!("{}:{}", site.file, site.line_start))
        .collect::<Vec<_>>()
        .join(", ");
    Some(candidate(
        format!("reuse:{id}"),
        "duplication",
        "medium",
        cluster.confidence,
        cluster.value_score,
        files,
        location,
        format!(
            "{} clone; {} sites; {} redundant units; {}; disposition={}",
            cluster.kind,
            cluster.n_sites,
            cluster.est_bytes,
            cluster.rationale,
            cluster.disposition
        ),
    ))
}

fn family_candidate(family: FileFamily) -> Candidate {
    let id = stable_id(family.files.iter().cloned());
    let severity = if family.estimated_net_deleted_loc >= 200 {
        "high"
    } else {
        "medium"
    };
    let target_shape = if family.target_shape.is_empty() {
        "worker-required"
    } else {
        &family.target_shape
    };
    let suggested_home = family
        .suggested_home
        .as_deref()
        .unwrap_or("leader-selected");
    let mut out = candidate(
        format!("family:{id}"),
        "file_families",
        severity,
        family.confidence,
        family.estimated_net_deleted_loc,
        family.files.clone(),
        family.files.join(", "),
        format!(
            "{} family; min/avg similarity {}/{}; containment>={}; \
             recommend={}; before_loc={}; after_loc={}; target_shape={}; \
             net_deleted_loc={}; shared_methods={}; variable_methods={}; \
             suggested_home={}",
            family.band,
            family.similarity_min_display,
            family.similarity_avg_display,
            family.containment_min_display,
            family.recommended_abstraction,
            family.before_loc,
            family.after_loc,
            target_shape,
            family.estimated_net_deleted_loc,
            family.shared_methods_repr,
            family.variable_methods_repr,
            suggested_home
        ),
    );
    out.family_shape = Some(FamilyShape {
        before_loc: family.before_loc,
        after_loc: family.after_loc,
        target_shape: family.target_shape,
    });
    out
}

fn dead_code(line: &str, repo: &Path) -> Result<Option<Candidate>, String> {
    let Some((body, confidence_text)) = line.rsplit_once(" (") else {
        return Ok(None);
    };
    let Some(confidence_text) = confidence_text.strip_suffix("% confidence)") else {
        return Ok(None);
    };
    let Some((location, message)) = body.split_once(": ") else {
        return Ok(None);
    };
    let Some((path_text, line_number)) = location.rsplit_once(':') else {
        return Ok(None);
    };
    if line_number.parse::<i64>().is_err() {
        return Ok(None);
    }
    let Ok(confidence_percent) = confidence_text.parse::<i64>() else {
        return Ok(None);
    };
    let rel = relative_path(path_text, repo)?;
    let confidence = confidence_percent as f64 / 100.0;
    Ok(Some(candidate(
        format!("dead:{rel}:{line_number}"),
        "dead_code",
        "medium",
        confidence,
        (2 * confidence_percent + 2) / 5,
        vec![rel.clone()],
        format!("{rel}:{line_number}"),
        message.to_owned(),
    )))
}

fn ruff_candidate(finding: RuffFinding, repo: &Path) -> Result<Option<Candidate>, String> {
    if finding.filename.is_empty() {
        return Ok(None);
    }
    let rel = relative_path(&finding.filename, repo)?;
    Ok(Some(candidate(
        format!("ruff:{}:{rel}:{}", finding.code, finding.row),
        "imports_deps",
        "low",
        1.0,
        10,
        vec![rel.clone()],
        format!("{rel}:{}", finding.row),
        format!("{}: {}", finding.code, finding.message),
    )))
}

#[allow(clippy::too_many_arguments)]
pub fn build(
    repo: &Path,
    god_file_lines: i64,
    god_func_lines: i64,
    god_files: Vec<String>,
    god_functions: Vec<String>,
    clusters: Vec<CloneCluster>,
    families: Vec<FileFamily>,
    vulture: Vec<String>,
    ruff: Vec<RuffFinding>,
) -> Result<StructuralCandidates, String> {
    Ok(StructuralCandidates {
        god_files: god_files
            .iter()
            .map(|item| god_file(item, repo, god_file_lines))
            .collect::<Result<_, _>>()?,
        god_functions: god_functions
            .iter()
            .filter_map(|item| god_function(item, repo, god_func_lines).transpose())
            .collect::<Result<_, _>>()?,
        duplication: clusters.into_iter().filter_map(clone_candidate).collect(),
        file_families: families.into_iter().map(family_candidate).collect(),
        dead_code: vulture
            .iter()
            .filter_map(|line| dead_code(line, repo).transpose())
            .collect::<Result<_, _>>()?,
        imports_deps: ruff
            .into_iter()
            .filter_map(|finding| ruff_candidate(finding, repo).transpose())
            .collect::<Result<_, _>>()?,
    })
}

pub fn rank_key(left: (i64, f64), right: (i64, f64)) -> Ordering {
    right
        .0
        .cmp(&left.0)
        .then_with(|| right.1.partial_cmp(&left.1).unwrap_or(Ordering::Equal))
}

#[cfg(feature = "python")]
mod bindings {
    use super::*;
    fn string_attr(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<String> {
        Ok(obj.getattr(name)?.str()?.to_string_lossy().into_owned())
    }

    fn optional_truthy_string_attr(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<Option<String>> {
        let value = obj.getattr(name)?;
        if value.is_truthy()? {
            Ok(Some(value.str()?.to_string_lossy().into_owned()))
        } else {
            Ok(None)
        }
    }

    fn percentage_attr(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<String> {
        obj.getattr(name)?
            .call_method1("__format__", (".1%",))?
            .extract()
    }

    fn clone_clusters(raw: &Bound<'_, PyList>) -> PyResult<Vec<CloneCluster>> {
        raw.iter()
            .map(|obj| {
                let sites = obj.getattr("sites")?;
                let sites = sites.cast::<PyList>()?;
                let sites = sites
                    .iter()
                    .map(|site| {
                        Ok(CloneSite {
                            file: string_attr(&site, "file")?,
                            line_start: site.getattr("line_start")?.extract()?,
                            line_end: site.getattr("line_end")?.extract()?,
                            name: string_attr(&site, "name")?,
                        })
                    })
                    .collect::<PyResult<_>>()?;
                Ok(CloneCluster {
                    kind: string_attr(&obj, "kind")?,
                    n_sites: obj.getattr("n_sites")?.extract()?,
                    est_bytes: obj.getattr("est_bytes")?.extract()?,
                    confidence: obj.getattr("confidence")?.extract()?,
                    value_score: obj.getattr("value_score")?.extract()?,
                    disposition: string_attr(&obj, "disposition")?,
                    rationale: string_attr(&obj, "rationale")?,
                    sites,
                })
            })
            .collect()
    }

    fn file_families(raw: &Bound<'_, PyList>) -> PyResult<Vec<FileFamily>> {
        raw.iter()
            .map(|obj| {
                let shared_methods = obj.getattr("shared_methods")?;
                let variable_methods = obj.getattr("variable_methods")?;
                Ok(FileFamily {
                    files: obj.getattr("files")?.extract()?,
                    similarity_min_display: percentage_attr(&obj, "similarity_min")?,
                    similarity_avg_display: percentage_attr(&obj, "similarity_avg")?,
                    containment_min_display: percentage_attr(&obj, "containment_min")?,
                    band: string_attr(&obj, "band")?,
                    recommended_abstraction: string_attr(&obj, "recommended_abstraction")?,
                    suggested_home: optional_truthy_string_attr(&obj, "suggested_home")?,
                    estimated_net_deleted_loc: obj
                        .getattr("estimated_net_deleted_loc")?
                        .extract()?,
                    confidence: obj.getattr("confidence")?.extract()?,
                    before_loc: obj.getattr("before_loc")?.extract()?,
                    after_loc: obj.getattr("after_loc")?.extract()?,
                    target_shape: optional_truthy_string_attr(&obj, "target_shape")?
                        .unwrap_or_default(),
                    shared_methods_repr: shared_methods.repr()?.to_string_lossy().into_owned(),
                    variable_methods_repr: variable_methods.repr()?.to_string_lossy().into_owned(),
                })
            })
            .collect()
    }

    fn ruff_findings(py: Python<'_>, raw: &Bound<'_, PyList>) -> PyResult<Vec<RuffFinding>> {
        raw.iter()
            .map(|obj| {
                let get = |key: &str, fallback: &str| -> PyResult<String> {
                    Ok(obj
                        .call_method1("get", (key, fallback))?
                        .str()?
                        .to_string_lossy()
                        .into_owned())
                };
                let empty = PyDict::new(py);
                let location = obj.call_method1("get", ("location", empty))?;
                let row = location
                    .call_method1("get", ("row", 1))?
                    .str()?
                    .to_string_lossy()
                    .into_owned();
                Ok(RuffFinding {
                    filename: get("filename", "")?,
                    row,
                    code: get("code", "F")?,
                    message: get("message", "")?,
                })
            })
            .collect()
    }

    fn candidate_dict<'py>(py: Python<'py>, candidate: Candidate) -> PyResult<Bound<'py, PyDict>> {
        let out = PyDict::new(py);
        out.set_item("id", candidate.id)?;
        out.set_item("category", candidate.category)?;
        out.set_item("severity", candidate.severity)?;
        out.set_item("confidence", candidate.confidence)?;
        out.set_item("value", candidate.value)?;
        out.set_item("files", candidate.files)?;
        out.set_item("location", candidate.location)?;
        out.set_item("evidence", candidate.evidence)?;
        if let Some(shape) = candidate.family_shape {
            out.set_item("before_loc", shape.before_loc)?;
            out.set_item("after_loc", shape.after_loc)?;
            out.set_item("target_shape", shape.target_shape)?;
        }
        Ok(out)
    }

    fn candidate_objects(py: Python<'_>, candidates: Vec<Candidate>) -> PyResult<Vec<Py<PyAny>>> {
        candidates
            .into_iter()
            .map(|candidate| Ok(candidate_dict(py, candidate)?.unbind().into_any()))
            .collect()
    }

    fn list_objects(raw: &Bound<'_, PyList>) -> Vec<Py<PyAny>> {
        raw.iter().map(Bound::unbind).collect()
    }

    struct Ranked {
        value: i64,
        confidence: f64,
        object: Py<PyAny>,
    }

    fn rank(py: Python<'_>, objects: Vec<Py<PyAny>>) -> PyResult<Vec<Py<PyAny>>> {
        let mut ranked = objects
            .into_iter()
            .map(|object| {
                let candidate = object.bind(py).cast::<PyDict>()?;
                let value = candidate
                    .get_item("value")?
                    .ok_or_else(|| PyKeyError::new_err("value"))?
                    .extract()?;
                let confidence = candidate
                    .get_item("confidence")?
                    .ok_or_else(|| PyKeyError::new_err("confidence"))?
                    .extract()?;
                Ok(Ranked {
                    value,
                    confidence,
                    object,
                })
            })
            .collect::<PyResult<Vec<_>>>()?;
        ranked.sort_by(|left, right| {
            rank_key(
                (left.value, left.confidence),
                (right.value, right.confidence),
            )
        });
        Ok(ranked.into_iter().map(|item| item.object).collect())
    }

    fn slice_end(len: usize, limit: isize) -> usize {
        if limit >= 0 {
            len.min(limit as usize)
        } else {
            len.saturating_sub(limit.unsigned_abs())
        }
    }

    fn as_list<'py>(
        py: Python<'py>,
        objects: &[Py<PyAny>],
        limit: isize,
    ) -> PyResult<Bound<'py, PyList>> {
        let end = slice_end(objects.len(), limit);
        PyList::new(py, objects[..end].iter().map(|item| item.bind(py)))
    }

    fn replace_list(
        py: Python<'_>,
        target: &Bound<'_, PyList>,
        objects: &[Py<PyAny>],
    ) -> PyResult<()> {
        let replacement = PyList::new(py, objects.iter().map(|item| item.bind(py)))?;
        target.set_slice(0, target.len(), replacement.as_any())
    }

    #[pyfunction]
    #[pyo3(signature = (*, repo, god_file_lines, god_func_lines, god_files, god_functions, clusters, families, vulture, ruff, fallbacks, token_clones, native_reuse, dependencies, limit))]
    #[allow(clippy::too_many_arguments)]
    pub fn audit_inventory_candidates(
        py: Python<'_>,
        repo: String,
        god_file_lines: i64,
        god_func_lines: i64,
        god_files: Vec<String>,
        god_functions: Vec<String>,
        clusters: &Bound<'_, PyList>,
        families: &Bound<'_, PyList>,
        vulture: Vec<String>,
        ruff: &Bound<'_, PyList>,
        fallbacks: &Bound<'_, PyList>,
        token_clones: &Bound<'_, PyList>,
        native_reuse: &Bound<'_, PyList>,
        dependencies: &Bound<'_, PyList>,
        limit: isize,
    ) -> PyResult<Py<PyDict>> {
        let clusters = clone_clusters(clusters)?;
        let families = file_families(families)?;
        let ruff = ruff_findings(py, ruff)?;
        let repo_path = PathBuf::from(repo);
        let built = py
            .detach(move || {
                build(
                    &repo_path,
                    god_file_lines,
                    god_func_lines,
                    god_files,
                    god_functions,
                    clusters,
                    families,
                    vulture,
                    ruff,
                )
            })
            .map_err(PyValueError::new_err)?;

        let dead_code = rank(py, candidate_objects(py, built.dead_code)?)?;
        let god_files = rank(py, candidate_objects(py, built.god_files)?)?;
        let god_functions = rank(py, candidate_objects(py, built.god_functions)?)?;

        let mut duplication = candidate_objects(py, built.duplication)?;
        duplication.extend(list_objects(token_clones));
        let duplication = rank(py, duplication)?;

        let file_families = rank(py, candidate_objects(py, built.file_families)?)?;

        let fallback_objects = list_objects(fallbacks);
        let fallbacks_ranked = rank(py, fallback_objects)?;
        replace_list(py, fallbacks, &fallbacks_ranked)?;

        let native_objects = list_objects(native_reuse);
        let perf_objects = native_objects
            .iter()
            .filter_map(|object| {
                let candidate = object.bind(py).cast::<PyDict>().ok()?;
                let complete = candidate.get_item("evidence_complete").ok()??;
                complete
                    .is_truthy()
                    .ok()
                    .filter(|truthy| *truthy)
                    .map(|_| object.clone_ref(py))
            })
            .collect();
        let perf_hotspots = rank(py, perf_objects)?;
        let native_ranked = rank(py, native_objects)?;
        replace_list(py, native_reuse, &native_ranked)?;

        let mut imports_deps = candidate_objects(py, built.imports_deps)?;
        imports_deps.extend(list_objects(dependencies));
        let imports_deps = rank(py, imports_deps)?;

        let out = PyDict::new(py);
        out.set_item("dead_code", as_list(py, &dead_code, limit)?)?;
        out.set_item("god_files", as_list(py, &god_files, limit)?)?;
        out.set_item("god_functions", as_list(py, &god_functions, limit)?)?;
        out.set_item("duplication", as_list(py, &duplication, limit)?)?;
        out.set_item("file_families", as_list(py, &file_families, limit)?)?;
        out.set_item("silent_fallbacks", as_list(py, &fallbacks_ranked, limit)?)?;
        out.set_item("perf_hotspots", as_list(py, &perf_hotspots, limit)?)?;
        out.set_item("imports_deps", as_list(py, &imports_deps, limit)?)?;
        out.set_item("native_reuse", as_list(py, &native_ranked, limit)?)?;
        Ok(out.unbind())
    }
}
#[cfg(feature = "python")]
pub use bindings::audit_inventory_candidates;

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn repo() -> &'static Path {
        Path::new("/repo")
    }

    fn site(file: &str, line: i64) -> CloneSite {
        CloneSite {
            file: file.into(),
            line_start: line,
            line_end: line + 4,
            name: "load".into(),
        }
    }

    fn cluster(disposition: &str, sites: Vec<CloneSite>) -> CloneCluster {
        CloneCluster {
            kind: "exact".into(),
            n_sites: sites.len() as i64,
            est_bytes: 40,
            confidence: 0.99,
            value_score: 33,
            disposition: disposition.into(),
            rationale: "exact, same-dir".into(),
            sites,
        }
    }

    fn family(net: i64, target_shape: &str, home: Option<&str>) -> FileFamily {
        FileFamily {
            files: strings(&["b.py", "a.py"]),
            similarity_min_display: "81.0%".into(),
            similarity_avg_display: "85.5%".into(),
            containment_min_display: "90.0%".into(),
            band: "strong".into(),
            recommended_abstraction: "base class".into(),
            suggested_home: home.map(str::to_owned),
            estimated_net_deleted_loc: net,
            confidence: 0.8,
            before_loc: 500,
            after_loc: 250,
            target_shape: target_shape.into(),
            shared_methods_repr: "['run']".into(),
            variable_methods_repr: "[]".into(),
        }
    }

    #[test]
    fn stable_ids_ignore_order_and_keep_parts_apart() {
        let id = |parts: &[&str]| stable_id(strings(parts));
        // sha256(b"a\0b")[:10], computed with Python's hashlib.
        assert_eq!(id(&["a", "b"]), "59b271ae1bbcb1d31d41");
        assert_eq!(id(&["b", "a"]), id(&["a", "b"]));
        assert_ne!(id(&["ab"]), id(&["a", "b"]));
    }

    #[test]
    fn paths_become_relative_to_the_repository() {
        let relative = |path: &str| relative_path(path, repo());
        assert_eq!(relative("/repo/./pkg/a.py").unwrap(), "pkg/a.py");
        assert_eq!(relative("./pkg/a.py").unwrap(), "pkg/a.py");
        assert_eq!(relative("pkg\\a.py").unwrap(), "pkg/a.py");
        assert!(relative("/repo2/a.py")
            .unwrap_err()
            .contains("is outside repository"));
    }

    #[test]
    fn god_files_are_scored_by_lines_over_the_threshold() {
        let found = god_file("/repo/pkg/a (old).py (1200)", repo(), 800).unwrap();
        assert_eq!(found.id, "god-file:pkg/a (old).py");
        assert_eq!((found.value, found.severity), (400, "high"));
        assert_eq!(found.evidence, "1200 lines; threshold is 800");
        for bad in ["a.py", "a.py (12", "a.py (many)"] {
            assert!(
                god_file(bad, repo(), 800).unwrap_err().contains("god-file"),
                "{bad}"
            );
        }
    }

    #[test]
    fn god_functions_are_located_by_file_line_and_name() {
        let parse = |item: &str| god_function(item, repo(), 60).unwrap();
        let found = parse("/repo/a:b.py:12 Class.run (75)").unwrap();
        assert_eq!(found.id, "god-function:a:b.py:12:Class.run");
        assert_eq!(found.location, "a:b.py:12");
        assert_eq!(found.value, 15);
        assert_eq!(found.evidence, "Class.run spans 75 lines; threshold is 60");
        for bad in [
            "a.py:12 run",
            "a.py:12 run (75",
            "a.py:x run (75)",
            "a.py:12 run (x)",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn clone_clusters_list_each_file_once_and_drop_ignored_ones() {
        assert!(clone_candidate(cluster("ignore", vec![site("a.py", 1)])).is_none());
        let sites = (1..=9)
            .rev()
            .map(|n| site(if n > 5 { "b.py" } else { "a.py" }, n));
        let found = clone_candidate(cluster("auto", sites.collect())).unwrap();
        assert_eq!(found.files, strings(&["a.py", "b.py"]));
        assert_eq!(found.location.split(", ").count(), 8);
        assert!(found.location.starts_with("b.py:9, b.py:8"));
        assert_eq!((found.value, found.confidence), (33, 0.99));
        assert_eq!(
            found.evidence,
            "exact clone; 9 sites; 40 redundant units; exact, same-dir; disposition=auto"
        );
        let id = |line| {
            clone_candidate(cluster("auto", vec![site("a.py", line)]))
                .unwrap()
                .id
        };
        assert!(id(1).starts_with("reuse:"));
        assert_ne!(id(1), id(2));
    }

    #[test]
    fn file_families_carry_their_shape_and_fill_in_missing_choices() {
        let found = family_candidate(family(200, "", None));
        assert_eq!((found.severity, found.value), ("high", 200));
        assert_eq!(found.location, "b.py, a.py");
        assert!(found.evidence.contains("target_shape=worker-required;"));
        assert!(found.evidence.ends_with("suggested_home=leader-selected"));
        let shape = found.family_shape.unwrap();
        assert_eq!((shape.before_loc, shape.after_loc), (500, 250));
        // The gap is spelled out for the reader but left empty in the data.
        assert_eq!(shape.target_shape, "");

        let found = family_candidate(family(199, "one class", Some("pkg/_io.py")));
        assert_eq!(found.severity, "medium");
        assert_eq!(
            found.evidence,
            "strong family; min/avg similarity 81.0%/85.5%; containment>=90.0%; \
             recommend=base class; before_loc=500; after_loc=250; target_shape=one class; \
             net_deleted_loc=199; shared_methods=['run']; variable_methods=[]; \
             suggested_home=pkg/_io.py"
        );
    }

    #[test]
    fn dead_code_lines_are_scored_by_confidence() {
        let parse = |line: &str| dead_code(line, repo()).unwrap();
        let found = parse("/repo/a.py:7: unused import 'x: y' (90% confidence)").unwrap();
        assert_eq!(found.id, "dead:a.py:7");
        assert_eq!(found.evidence, "unused import 'x: y'");
        assert_eq!((found.confidence, found.value), (0.9, 36));
        // Two fifths of the percentage, rounded to nearest.
        for (percent, value) in [(60, 24), (61, 24), (62, 25), (63, 25), (64, 26), (100, 40)] {
            let line = format!("a.py:7: unused ({percent}% confidence)");
            assert_eq!(parse(&line).unwrap().value, value, "{percent}");
        }
        for bad in [
            "",
            "a.py:7: unused",
            "a.py:7: unused (90%)",
            "a.py:7 unused (90% confidence)",
            "a.py: unused (90% confidence)",
            "a.py:x: unused (90% confidence)",
            "a.py:7: unused (x% confidence)",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn build_puts_every_kind_of_evidence_in_its_own_category() {
        let ruff = |filename: &str| RuffFinding {
            filename: filename.into(),
            row: "3".into(),
            code: "F401".into(),
            message: "unused".into(),
        };
        let run = |vulture: &str| {
            build(
                repo(),
                800,
                60,
                strings(&["a.py (900)"]),
                strings(&["a.py:1 f (70)", "unreadable"]),
                vec![
                    cluster("validate", vec![site("a.py", 1)]),
                    cluster("ignore", vec![]),
                ],
                vec![family(1, "", None)],
                strings(&[vulture, "noise"]),
                vec![ruff("/repo/a.py"), ruff("")],
            )
        };
        let built = run("a.py:7: unused (90% confidence)").unwrap();
        for (found, category) in [
            (&built.god_files, "god_files"),
            (&built.god_functions, "god_functions"),
            (&built.duplication, "duplication"),
            (&built.file_families, "file_families"),
            (&built.dead_code, "dead_code"),
            (&built.imports_deps, "imports_deps"),
        ] {
            assert_eq!(found.len(), 1, "{category}");
            assert_eq!(found[0].category, category);
        }
        let import = &built.imports_deps[0];
        assert_eq!(import.id, "ruff:F401:a.py:3");
        assert_eq!((import.location.as_str(), import.value), ("a.py:3", 10));
        assert_eq!(import.evidence, "F401: unused");
        assert!(run("/other/a.py:7: unused (90% confidence)").is_err());
    }

    #[test]
    fn ranking_prefers_value_then_confidence() {
        let mut rows = [(1, 0.9), (5, 0.1), (5, 0.8), (2, 0.5)];
        rows.sort_by(|left, right| rank_key(*left, *right));
        assert_eq!(rows, [(5, 0.8), (5, 0.1), (2, 0.5), (1, 0.9)]);
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_families_keep_their_home_and_target_shape() {
        Python::initialize();
        Python::attach(|py| {
            let scope = PyDict::new(py);
            let run = pyo3::wrap_pyfunction!(audit_inventory_candidates, py).unwrap();
            scope.set_item("audit_inventory_candidates", run).unwrap();
            py.run(
                cr#"
from types import SimpleNamespace as NS
def shape(target):
    family = NS(files=["a.py", "b.py"], similarity_min=0.8, similarity_avg=0.9,
                containment_min=0.9, band="strong", recommended_abstraction="base class",
                suggested_home=target, estimated_net_deleted_loc=100, confidence=0.8,
                before_loc=500, after_loc=400, target_shape=target,
                shared_methods=[], variable_methods=[])
    out = audit_inventory_candidates(
        repo="/repo", god_file_lines=1, god_func_lines=1, god_files=[], god_functions=[],
        clusters=[], families=[family], vulture=[], ruff=[], fallbacks=[], token_clones=[],
        native_reuse=[], dependencies=[], limit=9)
    [found] = out["file_families"]
    return found
assert shape("lib/base.py")["target_shape"] == "lib/base.py"
assert "lib/base.py" in str(shape("lib/base.py")["evidence"])
assert shape(None)["target_shape"] == "" == shape("")["target_shape"]
"#,
                Some(&scope),
                None,
            )
            .unwrap();
        });
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_receives_ranked_limited_lists() {
        Python::initialize();
        Python::attach(|py| {
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "inventory",
                    pyo3::wrap_pyfunction!(audit_inventory_candidates, py).unwrap(),
                )
                .unwrap();
            py.run(
                cr#"
from types import SimpleNamespace as NS

def item(name, value, confidence=0.5, **extra):
    return dict(id=name, value=value, confidence=confidence, **extra)

def run(limit):
    fallbacks = [item("low", 1), item("high", 9)]
    native = [item("n1", 1, evidence_complete=True), item("n2", 5, evidence_complete=False),
              item("n3", 3, evidence_complete=True), item("n4", 0)]
    site = NS(file="a.py", line_start=1, line_end=5, name="f")
    cluster = NS(sites=[site, site], kind="exact", n_sites=2, est_bytes=9, confidence=0.9,
                 value_score=7, disposition="auto", rationale="why")
    family = NS(files=["a.py", "b.py"], similarity_min=0.8125, similarity_avg=0.9,
                containment_min=1.0, band="strong", recommended_abstraction="base",
                suggested_home=None, estimated_net_deleted_loc=20, confidence=0.7,
                before_loc=50, after_loc=30, target_shape=None, shared_methods=["run"],
                variable_methods=[])
    out = inventory(
        repo="/repo", god_file_lines=800, god_func_lines=60,
        god_files=["a.py (900)", "b.py (1000)", "c.py (850)"], god_functions=["a.py:1 f (70)"],
        clusters=[cluster], families=[family], vulture=["a.py:7: unused (90% confidence)"],
        ruff=[{"filename": "/repo/a.py", "location": {"row": 3}, "code": "F401", "message": "m"},
              {"filename": "/repo/b.py"}],
        fallbacks=fallbacks, token_clones=[item("token", 8)], native_reuse=native,
        dependencies=[item("dep", 99)], limit=limit)
    ids = {key: [row["id"] for row in rows] for key, rows in out.items()}
    return out, ids, [row["id"] for row in fallbacks], [row["id"] for row in native]

out, ids, fallbacks, native = run(10)
assert ids["god_files"] == ["god-file:b.py", "god-file:a.py", "god-file:c.py"], ids
assert ids["god_functions"] == ["god-function:a.py:1:f"], ids
assert ids["dead_code"] == ["dead:a.py:7"], ids
assert ids["duplication"][0] == "token" and len(ids["duplication"]) == 2, ids
assert out["duplication"][1]["evidence"] == "exact clone; 2 sites; 9 redundant units; why; disposition=auto"
family = out["file_families"][0]
assert "min/avg similarity 81.2%/90.0%; containment>=100.0%" in family["evidence"], family
assert "shared_methods=['run']; variable_methods=[]; suggested_home=leader-selected" in family["evidence"]
assert (family["before_loc"], family["after_loc"], family["target_shape"]) == (50, 30, "")
assert "before_loc" not in out["god_files"][0]
assert ids["imports_deps"] == ["dep", "ruff:F401:a.py:3", "ruff:F:b.py:1"], ids
assert ids["silent_fallbacks"] == ["high", "low"], ids
assert ids["perf_hotspots"] == ["n3", "n1"], ids
assert ids["native_reuse"] == ["n2", "n3", "n1", "n4"], ids
# The caller's own lists are put in ranked order too, and never cut short.
assert fallbacks == ["high", "low"] and native == ["n2", "n3", "n1", "n4"]

out, ids, fallbacks, native = run(2)
assert ids["god_files"] == ["god-file:b.py", "god-file:a.py"], ids
assert ids["native_reuse"] == ["n2", "n3"] and len(native) == 4
# A negative limit means what a Python slice means.
assert run(-1)[1]["god_files"] == ["god-file:b.py", "god-file:a.py"]
assert run(-9)[1]["god_files"] == [] and run(0)[1]["god_files"] == []
"#,
                Some(&globals),
                None,
            )
            .unwrap_or_else(|error| panic!("{}: {:?}", error, error.traceback(py).map(|t| t.format())));
        });
    }
}
