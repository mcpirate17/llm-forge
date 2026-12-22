//! `forge hook SubagentStop` against a temporary ledger.
#[allow(dead_code)]
mod support;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Output, Stdio};

fn stop(host: &support::Host, payload: &Value, ledger_disabled: bool) -> Output {
    let mut command = host.command();
    command
        .args(["hook", "SubagentStop"])
        .env("HOME", host.0.join("home"))
        .env("CONTEXT_TELEMETRY_PATH", host.0.join("telemetry.jsonl"))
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
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn live_state(host: &support::Host, name: &str) -> PathBuf {
    let path = host.0.join("ledger/live").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, r#"{"offset":0,"billed_total":0,"warned":false}"#).unwrap();
    path
}

fn payload(host: &support::Host, agent_id: &str) -> Value {
    json!({"session_id": "s1", "agent_id": agent_id, "agent_type": "general-purpose",
        "transcript_path": host.0.join("s1.jsonl")})
}

#[test]
fn a_stopped_agent_is_rolled_into_the_ledger_and_its_live_state_removed() {
    let host = support::Host::new();
    let transcript = host.0.join("s1/subagents/agent-a1.jsonl");
    fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    fs::write(&transcript, concat!(r#"{"uuid":"u1","session_id":"s1","agentId":"a1","timestamp":"2026-09-13T00:00:00Z","type":"assistant","message":{"role":"assistant","model":"m","usage":{"input_tokens":7,"output_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":0},"content":[{"type":"text","text":"x"}]}}"#, "\n")).unwrap();
    let live = live_state(&host, "a1.json");
    stop(&host, &payload(&host, "a1"), false);
    let rows = fs::read_to_string(host.0.join("ledger/task_dispatch/2026-09-13.jsonl")).unwrap();
    let row: Value = serde_json::from_str(rows.trim()).unwrap();
    assert_eq!(row["agent_id"], "a1");
    assert_eq!(row["subagent_type"], "general-purpose");
    assert_eq!(row["billed_tokens"], 8);
    assert!(!live.exists());
}

#[test]
fn live_state_is_removed_even_when_no_row_can_be_written() {
    let host = support::Host::new();
    let no_transcript = live_state(&host, "a1.json");
    stop(&host, &payload(&host, "a1"), false);
    assert!(!no_transcript.exists());
    let underivable = live_state(&host, "a2.json");
    stop(&host, &json!({"agent_id": "a2"}), false);
    assert!(!underivable.exists());
    let disabled = live_state(&host, "a3.json");
    stop(&host, &payload(&host, "a3"), true);
    assert!(!disabled.exists());
    assert!(!host.0.join("ledger/task_dispatch").exists());
}

#[test]
fn an_agent_id_that_would_escape_the_live_folder_is_refused_aloud() {
    let host = support::Host::new();
    live_state(&host, "a1.json");
    let outside = host.0.join("ledger/victim.json");
    fs::write(&outside, "keep").unwrap();
    let output = stop(&host, &payload(&host, "../victim"), false);
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("ignoring hook payload agent_id"),
        "{stderr}"
    );
}
