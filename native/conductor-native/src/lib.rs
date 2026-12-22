//! `conductor_native`: the Rust core of the agent tooling under `conductor/`.
//!
//! Forge consumes the native interfaces directly. Transitional adapters also use
//! this library while the remaining interpreted entry points are migrated.
//!
//! Default builds expose native source analysis, vector retrieval and shared
//! planning without compiling bindings or linking an interpreter. Transitional
//! Python adapters require the explicit `python` feature until their callers are
//! migrated; the standalone Forge binary selects bundled SQLite separately.

mod a2a_compaction;
pub mod a2a_retention;
pub mod a2a_store;
pub mod bounded_io;
pub mod branch_policy;
#[cfg(target_os = "linux")]
pub mod branch_policy_runtime;
pub mod candidate_benchmark;
pub mod candidate_cargo_audit;
pub mod candidate_cargo_engine;
pub mod candidate_cargo_evidence;
pub mod candidate_cargo_lint;
pub mod candidate_cargo_run;
pub mod candidate_checks;
pub mod candidate_clang_args;
pub mod candidate_clang_db;
#[cfg(feature = "source-analysis")]
pub mod candidate_crate_version;
#[cfg(feature = "source-analysis")]
pub mod candidate_duplicate_policy;
#[cfg(feature = "source-analysis")]
pub mod candidate_import_declaration;
pub mod candidate_policy;
#[cfg(feature = "source-analysis")]
pub mod candidate_python;
#[cfg(feature = "source-analysis")]
pub mod candidate_python_symbol_hash;
#[cfg(feature = "source-analysis")]
pub mod candidate_rust_artifact;
#[cfg(feature = "source-analysis")]
pub mod candidate_structure;
pub mod candidate_unicode;
#[cfg(feature = "source-analysis")]
pub mod candidate_verification;
mod command_lex;
pub mod context_projection;
pub mod context_telemetry_aggregate;
pub mod context_telemetry_usage;
pub mod contract_registry;
#[cfg(feature = "source-analysis")]
pub mod dead_code;
#[cfg(feature = "source-analysis")]
#[cfg_attr(not(feature = "python"), allow(dead_code))]
pub mod dead_tests;
#[cfg(feature = "python")]
mod duplicate_bodies;
#[cfg(feature = "source-analysis")]
pub mod duplicate_fingerprints;
#[cfg(feature = "source-analysis")]
pub mod equivalence_targets;
pub mod fleet_status;
pub mod forge_binary;
#[cfg(feature = "python")]
mod git_source;
pub mod graph_context;
#[cfg(feature = "source-analysis")]
pub mod graph_index;
#[cfg(feature = "python")]
mod guardrail_ast;
#[cfg(feature = "python")]
mod guardrail_duplicates;
pub mod hook_installer;
#[cfg(feature = "python")]
mod hook_merge;
pub mod hook_response;
pub mod kb_retrieve;
pub mod memory_chunking;
#[cfg(feature = "vector-search")]
pub mod memory_index;
#[cfg(feature = "vector-search")]
pub mod memory_index_sidecar;
#[cfg(feature = "source-analysis")]
pub mod mutation_cargo_inventory;
#[cfg(feature = "source-analysis")]
pub mod mutation_cargo_observations;
#[cfg(feature = "source-analysis")]
pub mod mutation_cargo_supporting;
pub mod mutation_cargo_supporting_binding;
pub mod mutation_corpus_delta;
pub mod mutation_corpus_receipts;
pub mod mutation_corpus_territory;
pub mod mutation_coverage;
#[cfg(feature = "source-analysis")]
pub mod mutation_evidence;
pub mod mutation_fest_receipt;
pub mod mutation_generated_identity;
#[cfg(feature = "source-analysis")]
mod mutation_manifest;
pub mod mutation_mull_outcome;
pub mod mutation_mull_receipt;
#[cfg(feature = "source-analysis")]
pub mod mutation_mull_refresh;
pub mod mutation_mull_report;
pub mod mutation_native_runner;
pub mod mutation_patch_anchor;
pub mod mutation_plan;
#[cfg(feature = "source-analysis")]
mod mutation_receipt;
pub mod mutation_runner_version;
#[cfg(feature = "source-analysis")]
pub mod mutation_rust_value_contract;
pub mod mutation_snapshot_inputs;
pub mod mutation_source_coverage;
#[cfg_attr(not(feature = "python"), allow(dead_code))]
pub mod mutation_value;
pub mod mutation_value_admission;
pub mod mutation_value_inputs;
#[cfg(feature = "python")]
mod mutation_value_py;
pub mod mutation_workspace_receipt;
pub mod mutation_workspace_selector;
#[cfg(target_os = "linux")]
pub mod native_id;
#[cfg(feature = "python")]
mod native_reuse;
pub mod performance_receipt;
pub mod project_config;
pub mod project_context;
pub mod project_paths;
#[cfg(feature = "source-analysis")]
pub mod receipt_auth;
pub mod receipt_slim;
pub mod regular_file;
pub mod reuse_consolidation;
pub mod sha256_hex;
pub mod source_fingerprint;
pub mod state_paths;
#[cfg(feature = "source-analysis")]
pub mod syntax;
#[cfg(feature = "contract-registry")]
pub mod test_contracts;
#[cfg(feature = "python")]
mod test_record;
#[cfg(feature = "vector-search")]
mod top_k;
#[cfg(feature = "vector-search")]
pub mod vector_index;
// Test selection reads the record, so these two build without Python too; the rest of
// each serves the Python recorder.
#[cfg_attr(not(feature = "python"), allow(dead_code))]
pub mod test_record_config;
#[cfg(feature = "source-analysis")]
#[cfg_attr(not(feature = "python"), allow(dead_code))]
mod test_record_digest;
#[cfg(feature = "python")]
mod test_record_finish;
#[cfg(feature = "python")]
mod test_record_installed;
#[cfg(feature = "python")]
mod test_record_paths;
#[cfg(feature = "python")]
mod test_record_recorder;
#[cfg(feature = "python")]
mod test_record_reuse;
#[cfg(feature = "python")]
mod test_record_state;
#[cfg_attr(not(feature = "python"), allow(dead_code))]
mod test_record_store;
#[cfg(feature = "source-analysis")]
#[cfg_attr(not(feature = "python"), allow(dead_code))]
pub mod test_record_untested;
mod text_normalization;
#[cfg(feature = "python")]
mod tooling_boundary;
pub mod workspace_runtime_matrix;

pub use a2a_compaction::{
    compact_message_value as compact_a2a_message, compact_threads_value as compact_a2a_threads,
    validate_coordination_v2_value,
};
pub use text_normalization::normalized_text as normalize_a2a_text;

#[cfg(feature = "python")]
use pyo3::prelude::*;

#[cfg(all(feature = "python", target_os = "linux"))]
mod invariant_probe;

#[cfg(feature = "python")]
#[pymodule]
fn conductor_native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    #[cfg(target_os = "linux")]
    invariant_probe::register(module)?;
    #[cfg(target_os = "linux")]
    branch_policy_runtime::register(module)?;
    candidate_checks::register(module)?;
    candidate_verification::register(module)?;
    dead_tests::register(module)?;
    duplicate_bodies::register(module)?;
    forge_binary::register(module)?;
    graph_context::register(module)?;
    guardrail_ast::register(module)?;
    guardrail_duplicates::register(module)?;
    hook_installer::register(module)?;
    hook_merge::register(module)?;
    git_source::register(module)?;
    mutation_coverage::register(module)?;
    mutation_evidence::register(module)?;
    mutation_runner_version::register(module)?;
    mutation_plan::register(module)?;
    mutation_value_py::register(module)?;
    native_reuse::register(module)?;
    project_paths::register_py(module)?;
    candidate_policy::register(module)?;
    receipt_auth::register(module)?;
    receipt_slim::register(module)?;
    reuse_consolidation::register(module)?;
    test_contracts::register(module)?;
    test_record::register(module)?;
    tooling_boundary::register(module)?;
    workspace_runtime_matrix::register(module)?;
    Ok(())
}

#[cfg(feature = "source-analysis")]
pub mod radon_complexity;
