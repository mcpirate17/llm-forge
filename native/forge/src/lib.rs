//! Reusable native tool-call validation. No interpreter or runtime is required.
// Also used by the `forge` executable and its integration tests; not a public API.
pub mod active_state;
pub mod analysis;
#[doc(hidden)]
pub mod bash_guard;
#[doc(hidden)]
pub mod bash_impact;
#[cfg(target_os = "linux")]
pub mod batch_execution;
#[cfg(target_os = "linux")]
pub mod bounded_file;
pub mod candidate_analysis;
pub mod candidate_analysis_cli;
#[cfg(target_os = "linux")]
pub mod candidate_assess_cli;
#[cfg(target_os = "linux")]
pub mod candidate_assessment;
mod candidate_attestation;
#[cfg(target_os = "linux")]
pub mod candidate_batch;
#[cfg(target_os = "linux")]
pub mod candidate_benchmark_cli;
#[cfg(target_os = "linux")]
mod candidate_builtin;
#[cfg(target_os = "linux")]
pub mod candidate_cargo_lint_cli;
#[cfg(target_os = "linux")]
pub mod candidate_cargo_test_cli;
#[cfg(target_os = "linux")]
pub mod candidate_clang_format_cli;
#[cfg(target_os = "linux")]
pub mod candidate_clang_tidy_cli;
#[cfg(target_os = "linux")]
pub mod candidate_cli;
#[cfg(target_os = "linux")]
pub mod candidate_command;
pub mod candidate_commit;
pub(crate) mod candidate_commit_snapshot;
pub mod candidate_config;
#[cfg(target_os = "linux")]
pub mod candidate_contract_cli;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_contract_run;
#[cfg(target_os = "linux")]
pub mod candidate_crate_cli;
#[cfg(target_os = "linux")]
pub mod candidate_engine_identity;
#[cfg(target_os = "linux")]
mod candidate_equivalence_inputs;
#[cfg(target_os = "linux")]
mod candidate_equivalence_stage;
#[cfg(target_os = "linux")]
pub mod candidate_execute;
#[cfg(target_os = "linux")]
mod candidate_execution_plan;
#[cfg(target_os = "linux")]
pub mod candidate_execution_result;
#[cfg(target_os = "linux")]
mod candidate_execution_workspace;
pub mod candidate_fix;
#[cfg(target_os = "linux")]
mod candidate_inputs;
#[cfg(target_os = "linux")]
mod candidate_installed;
pub mod candidate_isolated_task;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_mutation_external;
#[cfg(target_os = "linux")]
pub mod candidate_mutation_external_cli;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_mutation_runner;
#[cfg(target_os = "linux")]
pub mod candidate_native_runner_pin;
#[cfg(target_os = "linux")]
pub mod candidate_plan;
#[cfg(target_os = "linux")]
pub mod candidate_policy;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_python_coverage;
#[cfg(target_os = "linux")]
pub mod candidate_python_test_cli;
#[cfg(target_os = "linux")]
pub mod candidate_receipt;
#[cfg(target_os = "linux")]
pub mod candidate_report;
#[cfg(target_os = "linux")]
pub mod candidate_report_cli;
#[cfg(target_os = "linux")]
pub mod candidate_report_store;
pub mod candidate_review;
pub(crate) mod candidate_review_evidence;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_review_lock;
pub(crate) mod candidate_review_mutation;
pub(crate) mod candidate_review_ownership;
#[cfg(target_os = "linux")]
pub mod candidate_runner_bundle;
#[cfg(target_os = "linux")]
pub mod candidate_runner_bundle_cli;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_rust_coverage;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_rust_coverage_run;
#[cfg(target_os = "linux")]
pub mod candidate_scan_cli;
#[cfg(target_os = "linux")]
pub mod candidate_snapshot;
#[cfg(target_os = "linux")]
pub mod candidate_source;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_stage_artifact;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_targeted_cargo;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_targeted_contract;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_targeted_execution;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_targeted_python;
#[cfg(target_os = "linux")]
pub(crate) mod candidate_targeted_rust_coverage;
#[cfg(target_os = "linux")]
pub mod candidate_test_selection;
#[doc(hidden)]
pub mod cap_enforce;
#[cfg(target_os = "linux")]
pub mod cards;
#[cfg(target_os = "linux")]
pub mod cards_cli;
#[cfg(target_os = "linux")]
pub mod cgroup;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_admission;
#[cfg(target_os = "linux")]
pub mod checkout_sync_cli;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_eol;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_forward;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_guards;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_index;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_index_build;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_inventory;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_journal;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_plan;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_preflight;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_preview;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_reconcile;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_recovery;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_refs;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_tree;
#[cfg(target_os = "linux")]
pub(crate) mod checkout_sync_worktree;
pub mod civil;
#[cfg(target_os = "linux")]
pub mod code_context;
#[cfg(target_os = "linux")]
pub mod code_index;
pub mod code_tools;
#[cfg(target_os = "linux")]
pub mod complexity_cli;
#[doc(hidden)]
pub mod context_telemetry;
#[doc(hidden)]
pub mod crg_gate;
#[doc(hidden)]
pub mod crg_refresh;
#[doc(hidden)]
pub mod current_work_guard;
pub mod embedding;
#[cfg(target_os = "linux")]
pub mod embedding_broker;
pub mod equivalence_worker;
#[cfg(target_os = "linux")]
pub mod file_lock;
#[cfg(target_os = "linux")]
pub mod graph_context_cache_storage;
#[cfg(target_os = "linux")]
pub mod harness;
pub mod identity;
pub mod instant;
#[doc(hidden)]
pub mod interpreter;
pub mod json_canon;
#[doc(hidden)]
pub mod ledger;
pub mod local_ai_policy;
pub mod local_clerk;
pub mod mailbox_preview;
#[cfg(target_os = "linux")]
pub mod managed_service;
#[cfg(target_os = "linux")]
pub mod memory_catalog;
#[cfg(target_os = "linux")]
pub mod memory_ingest;
#[cfg(target_os = "linux")]
pub mod memory_ingest_cli;
#[cfg(target_os = "linux")]
pub mod memory_store;
#[doc(hidden)]
pub mod merge;
pub mod notes_index;
#[doc(hidden)]
pub mod obsidian_sync;
pub mod ownership;
pub mod ownership_lifecycle;
#[doc(hidden)]
pub mod post_edit_audit;
#[doc(hidden)]
pub mod pre_read;
#[cfg(target_os = "linux")]
pub mod process_listener;
#[doc(hidden)]
pub mod read_budget;
pub mod repository;
#[doc(hidden)]
pub mod route;
pub mod session_brief;
pub mod session_close;
pub mod session_policy;
pub mod session_status;
#[cfg(target_os = "linux")]
pub mod source_fingerprint;
pub mod state_publish;
#[doc(hidden)]
pub mod subagent_transcript;
#[cfg(target_os = "linux")]
pub(crate) mod test_report;
#[cfg(target_os = "linux")]
mod test_report_git;
#[cfg(target_os = "linux")]
mod test_report_references;
#[cfg(target_os = "linux")]
pub(crate) mod test_report_worker;
#[doc(hidden)]
pub mod tool_quiet;
#[doc(hidden)]
pub mod workspace_hygiene;
#[cfg(target_os = "linux")]
pub(crate) use conductor_native::native_id;
#[cfg(target_os = "linux")]
pub use native_id::new as resource_id;
#[cfg(target_os = "linux")]
pub mod confined_execution;
#[cfg(target_os = "linux")]
pub mod context_diagnostics;
#[cfg(target_os = "linux")]
pub mod context_store;
#[cfg(target_os = "linux")]
pub mod context_window;
pub mod outbound_mcp_protocol;
pub mod patch;
#[cfg(target_os = "linux")]
pub mod process_capture;
pub mod process_capture_tail;
#[cfg(target_os = "linux")]
pub mod process_group;
#[cfg(target_os = "linux")]
pub mod process_io;
#[cfg(target_os = "linux")]
pub mod process_probe;
#[cfg(target_os = "linux")]
pub mod process_signals;
pub mod prompt_contract;
#[cfg(target_os = "linux")]
pub mod pty;
#[cfg(target_os = "linux")]
pub mod recall;
#[cfg(target_os = "linux")]
pub mod sandbox;
pub(crate) mod source_checks;
pub mod source_file;
#[cfg(target_os = "linux")]
pub mod systemd;
pub mod task_resources;
pub mod task_store;
pub mod terminal_buffer;
#[cfg(target_os = "linux")]
pub mod terminal_session;
#[cfg(target_os = "linux")]
pub mod tokenizer;
pub mod tool_schema;
pub mod write_targets;

#[cfg(target_os = "linux")]
pub mod equivalence_backlog;
#[cfg(target_os = "linux")]
mod equivalence_backlog_inputs;
#[cfg(target_os = "linux")]
pub mod equivalence_gate;
#[cfg(target_os = "linux")]
pub mod mutation_attribution;
#[cfg(target_os = "linux")]
pub mod mutation_bytecode;
#[cfg(target_os = "linux")]
pub mod mutation_campaign;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_cargo_capture;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_cargo_plan;
#[cfg(target_os = "linux")]
pub mod mutation_cargo_seed;
#[cfg(target_os = "linux")]
pub mod mutation_cargo_seed_cli;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_cargo_supporting;
#[cfg(target_os = "linux")]
pub mod mutation_engine_cargo;
#[cfg(target_os = "linux")]
pub mod mutation_engine_fest;
#[cfg(target_os = "linux")]
pub mod mutation_engine_mull;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_execution;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_execution_grants;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_execution_legacy;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_fest_coverage;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_fest_guest;
#[cfg(target_os = "linux")]
pub mod mutation_fest_guest_cli;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_fest_inputs;
#[cfg(target_os = "linux")]
pub mod mutation_mull_inventory_cli;
#[cfg(target_os = "linux")]
pub mod mutation_mull_refresh_cli;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_mull_runtime;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_mull_toolchain;
#[cfg(target_os = "linux")]
pub mod mutation_plan;
#[cfg(target_os = "linux")]
pub mod mutation_process;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_profile_inputs;
#[cfg(target_os = "linux")]
pub mod mutation_receipt_verify;
#[cfg(target_os = "linux")]
pub mod mutation_run;
#[cfg(target_os = "linux")]
pub mod mutation_run_scope;
#[cfg(target_os = "linux")]
pub mod mutation_scope;
#[cfg(target_os = "linux")]
pub mod mutation_score;
#[cfg(target_os = "linux")]
pub mod mutation_snapshot;
pub mod mutation_source_coverage;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_workspace_inputs;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_workspace_metadata;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_workspace_policy;
#[cfg(target_os = "linux")]
pub mod mutation_write;
#[cfg(target_os = "linux")]
mod snapshot_inputs;

#[cfg(target_os = "linux")]
pub mod graph_test_select;

#[cfg(target_os = "linux")]
pub(crate) mod child_exit_status;

#[cfg(target_os = "linux")]
pub(crate) mod mutation_corpus_audit;
#[cfg(target_os = "linux")]
pub mod mutation_corpus_cli;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_corpus_git_attrs;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_corpus_git_profile;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_corpus_patch;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_corpus_record;
#[cfg(all(test, target_os = "linux"))]
pub(crate) mod mutation_corpus_test_support;
#[cfg(target_os = "linux")]
mod mutation_evidence_git_inventory;
#[cfg(target_os = "linux")]
pub mod mutation_evidence_inventory;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_live_baseline;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_live_catalog;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_live_cli;
#[cfg(target_os = "linux")]
pub(crate) mod mutation_live_inputs;
#[cfg(all(test, target_os = "linux"))]
pub(crate) mod mutation_run_test_support;

#[cfg(target_os = "linux")]
pub mod candidate_gate;

#[cfg(target_os = "linux")]
pub mod branch_policy_cli;

#[cfg(target_os = "linux")]
pub mod checkout_drift;
#[cfg(target_os = "linux")]
pub(crate) mod workspace_hygiene_inputs;
#[cfg(target_os = "linux")]
pub mod workspace_hygiene_report;
#[cfg(target_os = "linux")]
pub mod workspace_integration;

#[cfg(target_os = "linux")]
pub mod worktree_runtime;
#[cfg(target_os = "linux")]
pub mod worktree_runtime_cli;
