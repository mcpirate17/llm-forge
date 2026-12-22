//! Which runner results a receipt may carry, decided by one explicit number.
//!
//! Raise `RUNNER_RESULTS_VERSION` only when a change alters how mutants are applied,
//! how outcomes are decided, or what a receipt field means. Refactors, comments and
//! new diagnostics do not. Raise `MIN_ACCEPTED_RUNNER_RESULTS_VERSION` only when
//! results from older versions can no longer be trusted: that voids those receipts.
use serde_json::{Map, Value};

pub const VERSION_KEY: &str = "runner_results_version";
pub const RUNNER_RESULTS_VERSION: u64 = 1;
pub const MIN_ACCEPTED_RUNNER_RESULTS_VERSION: u64 = 1;
/// Receipts written before the field existed mean what version 1 means, so they stay
/// valid until the minimum rises past 1.
const UNVERSIONED_MEANS: u64 = 1;
const ORCHESTRATOR: &str = "conductor/mutation_testing.py";

/// Why the runner that wrote this receipt is not acceptable, or `None`.
pub fn rejection(payload: &Map<String, Value>) -> Option<String> {
    rejection_between(
        payload,
        MIN_ACCEPTED_RUNNER_RESULTS_VERSION,
        RUNNER_RESULTS_VERSION,
    )
}

fn rejection_between(payload: &Map<String, Value>, minimum: u64, current: u64) -> Option<String> {
    let version = match payload.get(VERSION_KEY) {
        None => UNVERSIONED_MEANS,
        Some(value) => match value.as_u64() {
            Some(version) => version,
            None => {
                return Some(format!(
                    "{VERSION_KEY} must be a non-negative integer; re-run this campaign"
                ))
            }
        },
    };
    if version < minimum {
        return Some(format!(
            "runner results version {version} is below the minimum accepted version \
             {minimum}; re-run this campaign"
        ));
    }
    if version > current {
        return Some(format!(
            "runner results version {version} is newer than this Forge understands \
             ({current}); upgrade Forge or re-run this campaign"
        ));
    }
    None
}

/// Plain notice for an accepted receipt that predates the version field.
pub fn advisory(payload: &Map<String, Value>) -> Option<String> {
    (!payload.contains_key(VERSION_KEY)).then(|| {
        format!(
            "receipt came from an older runner that recorded no {VERSION_KEY}; accepted, \
             and the next run of this campaign will record one"
        )
    })
}

/// Every pinned file must match. Older receipts also recorded files the runner never
/// executed, so extra recorded entries are ignored.
pub(crate) fn pinned_components_match(pinned: &Map<String, Value>, recorded: &Value) -> bool {
    !pinned.is_empty()
        && pinned
            .iter()
            .all(|(path, hash)| recorded.get(path) == Some(hash))
}

/// A Python runner's component map must be present and well formed. It is
/// provenance: it is not compared with the files on disk.
pub fn component_map_error(payload: &Map<String, Value>) -> Option<String> {
    let Some(components) = payload
        .get("runner_components_sha256")
        .and_then(Value::as_object)
        .filter(|map| !map.is_empty())
    else {
        return Some("no runner component map".into());
    };
    if components
        .values()
        .any(|hash| hash.as_str().is_none_or(|hash| !is_sha256(hash)))
    {
        return Some("runner component map is malformed".into());
    }
    None
}

/// Mandatory evidence also needs `runner_sha256` to agree with the component map.
/// The corpus audit never asked for that field, so it uses only the map check.
pub fn recorded_hashes_error(payload: &Map<String, Value>) -> Option<String> {
    if let Some(error) = component_map_error(payload) {
        return Some(error);
    }
    let orchestrator = payload["runner_components_sha256"].get(ORCHESTRATOR);
    (orchestrator.is_none() || payload.get("runner_sha256") != orchestrator)
        .then(|| "runner hash mismatch".into())
}

pub(crate) fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(feature = "python")]
mod python {
    use super::{Map, Value};
    use pyo3::{exceptions::PyValueError, prelude::*};

    fn parse(receipt_json: &str) -> PyResult<Map<String, Value>> {
        serde_json::from_str(receipt_json).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    /// The corpus audit's runner check, either runner kind; source pins are judged elsewhere.
    #[pyfunction]
    fn mutation_runner_rejection_native(receipt_json: &str) -> PyResult<Option<String>> {
        let payload = parse(receipt_json)?;
        if crate::mutation_native_runner::declared(&payload) {
            return Ok(crate::mutation_native_runner::errors(
                &payload,
                crate::mutation_native_runner::RunnerPolicy::ResultsVersion,
            )
            .into_iter()
            .next());
        }
        Ok(super::rejection(&payload).or_else(|| super::component_map_error(&payload)))
    }

    #[pyfunction]
    fn mutation_runner_advisory_native(receipt_json: &str) -> PyResult<Option<String>> {
        Ok(super::advisory(&parse(receipt_json)?))
    }

    pub fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
        module.add("RUNNER_RESULTS_VERSION", super::RUNNER_RESULTS_VERSION)?;
        module.add(
            "MIN_ACCEPTED_RUNNER_RESULTS_VERSION",
            super::MIN_ACCEPTED_RUNNER_RESULTS_VERSION,
        )?;
        module.add_function(wrap_pyfunction!(mutation_runner_rejection_native, module)?)?;
        module.add_function(wrap_pyfunction!(mutation_runner_advisory_native, module)?)
    }
}
#[cfg(feature = "python")]
pub use python::register;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn payload(version: Option<Value>) -> Map<String, Value> {
        let mut map = Map::new();
        if let Some(version) = version {
            map.insert(VERSION_KEY.into(), version);
        }
        map
    }

    #[test]
    fn version_window_is_inclusive_and_names_the_remedy() {
        let judge = |version: u64| rejection_between(&payload(Some(json!(version))), 3, 5);
        assert!(judge(2).unwrap().contains("re-run this campaign"));
        assert_eq!([judge(3), judge(4), judge(5)], [None, None, None]);
        assert!(judge(6).unwrap().contains("newer than this Forge"));
    }

    #[test]
    fn unversioned_receipts_age_out_only_when_the_minimum_rises() {
        assert_eq!(rejection_between(&payload(None), 1, 4), None);
        assert!(rejection_between(&payload(None), 2, 4)
            .unwrap()
            .contains("below the minimum"));
    }

    #[test]
    fn malformed_versions_are_not_treated_as_missing() {
        for bad in [json!(null), json!("1"), json!(1.5), json!(-1), json!(true)] {
            assert!(rejection(&payload(Some(bad.clone()))).is_some(), "{bad}");
            assert!(advisory(&payload(Some(bad))).is_none());
        }
        assert!(rejection(&payload(Some(json!(0)))).is_some());
        assert!(advisory(&payload(None)).unwrap().contains("older runner"));
    }

    #[test]
    fn recorded_hashes_must_exist_and_agree() {
        let hash = "a".repeat(64);
        let good = json!({"runner_sha256":hash,"runner_components_sha256":{ORCHESTRATOR:hash}});
        let good = good.as_object().unwrap();
        assert_eq!(recorded_hashes_error(good), None);
        for (key, value) in [
            ("runner_sha256", json!("b".repeat(64))),
            ("runner_sha256", Value::Null),
            ("runner_components_sha256", json!({})),
            ("runner_components_sha256", json!({ORCHESTRATOR:"short"})),
        ] {
            let mut bad = good.clone();
            bad.insert(key.into(), value);
            assert!(recorded_hashes_error(&bad).is_some(), "{bad:?}");
        }
    }
}
