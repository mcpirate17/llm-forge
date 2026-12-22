//! What `forge hook SessionEnd` does to a temporary ledger besides the rollup
//! itself, which `hook_delegation.rs` covers.
#[allow(dead_code)]
mod support;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;

/// Returns the hook's stderr; the hook itself must always succeed.
fn end(host: &support::Host, payload: &str, ledger_disabled: bool) -> String {
    let mut command = host.command();
    command
        .args(["hook", "SessionEnd"])
        .env("HOME", host.0.join("home"))
        .env("XDG_STATE_HOME", host.0.join("state"))
        .env("CONTEXT_TELEMETRY_PATH", host.0.join("telemetry.jsonl"))
        .env("FORGE_JOURNAL_DIR", host.0.join("journal"))
        .env("OBSIDIAN_VAULT_ROOT", host.0.join("vault"))
        .env(
            "FORGE_LEDGER_DISABLE",
            if ledger_disabled { "1" } else { "0" },
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{stderr}");
    stderr
}

fn old_day(host: &support::Host, table: &str) -> PathBuf {
    let path = host.0.join("ledger").join(table).join("2020-01-01.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "{}\n").unwrap();
    path
}

fn transcript_payload(host: &support::Host) -> Value {
    let transcript = host.0.join("transcript.jsonl");
    fs::write(&transcript, concat!(r#"{"uuid":"u1","session_id":"ending","timestamp":"2026-09-13T00:00:00Z","type":"assistant","message":{"role":"assistant","model":"m","usage":{"input_tokens":1,"output_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":0},"content":[{"type":"text","text":"x"}]}}"#, "\n")).unwrap();
    json!({"session_id":"ending","transcript_path":transcript})
}

#[test]
fn ending_a_session_prunes_expired_raw_detail_and_keeps_the_totals() {
    let host = support::Host::new();
    let detail = old_day(&host, "hook_rollup");
    let totals = old_day(&host, "session_rollup");
    end(&host, &transcript_payload(&host).to_string(), false);
    assert!(!detail.exists());
    assert!(totals.exists());
}

#[test]
fn a_prune_that_cannot_run_is_reported_without_failing_the_session() {
    let host = support::Host::new();
    let detail = old_day(&host, "hook_rollup");
    fs::create_dir(host.0.join("ledger/.auto-prune")).unwrap();
    let stderr = end(&host, "{}", false);
    assert!(stderr.contains("automatic ledger prune failed"), "{stderr}");
    assert!(detail.exists());
}

#[test]
fn a_payload_without_a_transcript_is_noted_and_writes_no_rollup() {
    let host = support::Host::new();
    let stderr = end(&host, r#"{"cwd":"/nowhere"}"#, false);
    assert!(stderr.contains("carries no transcript_path"), "{stderr}");
    assert!(!host.0.join("ledger/session_rollup").exists());
}

#[test]
fn a_disabled_ledger_is_neither_written_nor_pruned() {
    let host = support::Host::new();
    let detail = old_day(&host, "hook_rollup");
    end(&host, &transcript_payload(&host).to_string(), true);
    assert!(detail.exists());
    assert!(!host.0.join("ledger/session_rollup").exists());
}
