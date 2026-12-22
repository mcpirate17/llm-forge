//! Native PreToolUse coverage with an empty executable search path and invalid
//! interpreter overrides. Obsolete selectors must never disable native guards.

#[path = "support/forge_binary.rs"]
mod forge_binary;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "native-pre-edit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(path.join(".git")).unwrap();
        fs::write(path.join(".git/HEAD"), "ref: refs/heads/claude-lane\n").unwrap();
        Project(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn run(&self, payload: &Value, native_hooks: Option<&str>, standalone: bool) -> Output {
        self.run_in("enforce", payload, native_hooks, standalone)
    }

    fn warned(&self, payload: &Value) -> Value {
        let output = self.run_in("warn", payload, None, false);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let mut answer: Value = serde_json::from_slice(&output.stdout).unwrap();
        answer["hookSpecificOutput"].take()
    }

    fn run_in(
        &self,
        mode: &str,
        payload: &Value,
        native_hooks: Option<&str>,
        standalone: bool,
    ) -> Output {
        let mut command = Command::new(forge_binary::path());
        command
            .args(["hook", "PreToolUse"])
            .current_dir(self.path())
            .env("CLAUDE_PROJECT_DIR", self.path())
            .env("PROJECT_DIR", self.path())
            .env("CRG_GATE_REPO_ROOT", self.path())
            .env("CRG_GATE_STATE_DIR", self.path().join("state"))
            .env("CRG_DATA_DIR", self.path().join("graph"))
            .env("GOVERNANCE_OWNER", "claude-lane")
            .env("FORGE_MODE", mode)
            .env("PATH", "")
            .env("CONDUCTOR_SNAPSHOT_PYTHON", "/nonexistent/forbidden-python")
            .env("CONDUCTOR_PYTHON", "/nonexistent/forbidden-python")
            .env(
                "CONTEXT_TELEMETRY_PATH",
                self.path().join("telemetry.jsonl"),
            )
            .env_remove("FORGE_NATIVE_HOOKS")
            .env_remove("FORGE_NATIVE_ANSWERS")
            .env_remove("FORGE_HOOK_STANDALONE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(hooks) = native_hooks {
            command.env("FORGE_NATIVE_HOOKS", hooks);
        }
        if standalone {
            command.env("FORGE_HOOK_STANDALONE", "1");
        }
        let mut child = command.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn native(&self, payload: &Value, standalone: bool) -> Value {
        let output = self.run(payload, None, standalone);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn graph(session: &str) -> Value {
    json!({"session_id": session, "tool_name": "mcp__code_review_graph__query_graph"})
}

fn edit(session: &str, tool: &str, path: &str) -> Value {
    json!({"session_id": session, "tool_name": tool, "tool_input": {"file_path": path}})
}

#[test]
fn graph_mark_then_edit_uses_the_native_gate_without_delegation() {
    let project = Project::new();
    let marked = project.native(&graph("s1"), false);
    assert_eq!(marked["hookSpecificOutput"]["hookEventName"], "PreToolUse");

    let outside = project.path().with_extension("scratch.txt");
    let allowed = project.native(&edit("s1", "Edit", &outside.to_string_lossy()), false);
    assert_ne!(allowed["hookSpecificOutput"]["permissionDecision"], "deny");

    let denied = project.native(&edit("s1", "Edit", "unclaimed.rs"), false);
    let reason = denied["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap();
    assert!(reason.contains("no live exact claim"), "{reason}");
}

#[test]
fn every_edit_tool_denies_before_graph_use_without_starting_python() {
    for tool in [
        "Edit",
        "Write",
        "NotebookEdit",
        "mcp__forge__code_replace",
        "mcp__forge__code_diff",
        "mcp__forge__code_restore",
    ] {
        let project = Project::new();
        let output = project.native(&edit("new", tool, "target.rs"), false);
        assert!(output["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .contains("query the code graph"));
    }
}

#[test]
fn native_inspection_marks_usage_but_execution_and_edit_tools_cannot_bypass_the_gate() {
    let project = Project::new();
    for tool in ["code_inspect", "code_fold", "code_search"] {
        let session = format!("inspect-{tool}");
        project.native(
            &json!({"session_id":session,"tool_name":format!("mcp__forge__{tool}")}),
            false,
        );
        for edit in ["code_replace", "code_diff", "code_restore"] {
            let output = project.native(&json!({"session_id":session,
                "tool_name":format!("mcp__forge__{edit}"), "tool_input":{"path":"unclaimed.rs","apply":true}}), false);
            assert!(output["hookSpecificOutput"]["permissionDecisionReason"]
                .as_str()
                .unwrap()
                .contains("no live exact claim"));
        }
    }
    for tool in [
        "code_replace",
        "code_diff",
        "code_restore",
        "terminal_start",
        "context_count",
        "code_inspect_extra",
    ] {
        let session = format!("not-inspect-{tool}");
        project.native(&json!({"session_id":session,"tool_name":format!("mcp__forge__{tool}"),"tool_input":{"path":"unclaimed.rs"}}), false);
        let output = project.native(&edit(&session, "Edit", "unclaimed.rs"), false);
        assert!(output["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .contains("query the code graph"));
    }
}

#[test]
fn warn_mode_advises_once_per_session_and_never_answers_for_the_client() {
    let project = Project::new();
    let advice = |answer: &Value| {
        assert!(answer.get("permissionDecision").is_none(), "{answer}");
        answer["additionalContext"]
            .as_str()
            .unwrap_or("")
            .to_owned()
    };
    let first = advice(&project.warned(&edit("w", "Edit", "a.rs")));
    assert!(first.contains("not blocked"), "{first}");
    assert!(first.contains("query the code graph"), "{first}");
    assert!(!first.contains("BLOCKED"), "{first}");
    assert_eq!(advice(&project.warned(&edit("w", "Edit", "b.rs"))), "");

    project.native(&graph("w"), false);
    let claim = advice(&project.warned(&edit("w", "Edit", "a.rs")));
    assert!(claim.contains("no live exact claim"), "{claim}");
    assert_eq!(advice(&project.warned(&edit("w", "Write", "b.rs"))), "");
}

#[test]
fn warn_mode_still_blocks_commands_that_destroy_work() {
    let project = Project::new();
    let shell = |command: &str| {
        project.warned(&json!({"session_id": "d", "tool_name": "Bash",
            "tool_input": {"command": command}}))
    };
    for command in [
        "git push --force origin main",
        "pip install x && git reset --hard",
        "bash -c 'git clean -fdx'",
        "rm -rf ~/important",
    ] {
        assert_eq!(shell(command)["permissionDecision"], "deny", "{command}");
    }
    let pip = shell("pip install numpy");
    assert!(pip.get("permissionDecision").is_none(), "{pip}");
    let text = pip["additionalContext"].as_str().unwrap();
    assert!(text.contains("uv pip install"), "{text}");
}

#[test]
fn standalone_edit_and_graph_tools_keep_the_same_gate() {
    let project = Project::new();
    project.native(&graph("standalone"), true);
    let denied = project.native(&edit("standalone", "Write", "unclaimed.rs"), true);
    assert!(denied["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .contains("no live exact claim"));
}

#[test]
fn obsolete_selectors_cannot_disable_the_gate_or_enable_interpreter_delegation() {
    let project = Project::new();
    for hooks in ["", "none", "crg_refresh_report_pre,current_work_guard_edit"] {
        let output = project.run(&edit("partial", "Edit", "unclaimed.rs"), Some(hooks), false);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["hookSpecificOutput"]["permissionDecision"], "deny");
        assert!(response["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .contains("query the code graph"));
        assert!(String::from_utf8_lossy(&output.stderr).contains("FORGE_NATIVE_HOOKS is obsolete"));
    }
}

#[test]
#[ignore = "bounded local latency probe; run explicitly after the correctness suite"]
fn native_edit_hook_latency_probe() {
    let project = Project::new();
    let payload = edit("probe", "Edit", "target.rs");
    let mut samples = Vec::with_capacity(32);
    for _ in 0..32 {
        let started = Instant::now();
        project.native(&payload, false);
        samples.push(started.elapsed().as_micros());
    }
    samples.sort_unstable();
    eprintln!(
        "native Edit PreToolUse: n=32 median={}us p95={}us",
        samples[16], samples[30]
    );
}
