//! Numerical evidence, identity drift and dirty preview contracts.
#[path = "support/forge_binary.rs"]
mod forge_binary;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
static NEXT: AtomicUsize = AtomicUsize::new(0);

fn fixture() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "forge-performance-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("src.rs"), "source\n").unwrap();
    fs::write(path.join("input.txt"), "workload\n").unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.name", "fixture"],
        vec!["config", "user.email", "fixture@example.invalid"],
        vec!["add", "src.rs", "input.txt"],
        vec!["commit", "-qm", "base"],
    ] {
        assert!(Command::new("git")
            .args(args)
            .current_dir(&path)
            .status()
            .unwrap()
            .success());
    }
    path
}
fn forge(root: &Path, args: &[&str]) -> Output {
    Command::new(forge_binary::path())
        .args(args)
        .current_dir(root)
        .output()
        .unwrap()
}
fn benchmark(root: &Path, command: &str, output: &str) -> Output {
    forge(
        root,
        &[
            "performance",
            "benchmark",
            "--command",
            command,
            "--source",
            "src.rs",
            "--input",
            "input.txt",
            "--samples",
            "5",
            "--warmups",
            "1",
            "--timeout-seconds",
            "2",
            "--output",
            output,
        ],
    )
}

#[test]
fn receipts_bind_samples_and_pair_export_enforces_policy_budget() {
    let root = fixture();
    let run = benchmark(&root, "printf measured", "baseline.json");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let receipt: Value =
        serde_json::from_slice(&fs::read(root.join("baseline.json")).unwrap()).unwrap();
    assert_eq!(receipt["samples"].as_array().unwrap().len(), 5);
    assert!(receipt["summary"]["max_rss_bytes"].as_u64().unwrap() > 0);
    let compare = forge(
        &root,
        &[
            "performance",
            "compare",
            "--baseline",
            "baseline.json",
            "--current",
            "baseline.json",
        ],
    );
    assert!(
        compare.status.success(),
        "{}",
        String::from_utf8_lossy(&compare.stderr)
    );
    let evidence = forge(
        &root,
        &[
            "performance",
            "compare",
            "--baseline",
            "baseline.json",
            "--current",
            "baseline.json",
            "--output",
            "paired-evidence.json",
        ],
    );
    assert!(
        evidence.status.success(),
        "{}",
        String::from_utf8_lossy(&evidence.stderr)
    );
    let pair: Value =
        serde_json::from_slice(&fs::read(root.join("paired-evidence.json")).unwrap()).unwrap();
    assert_eq!(pair["schema"], "forge.performance-evidence.v1");
    assert!(pair["baseline"]["receipt_sha256"].is_string());
    assert!(!forge(
        &root,
        &[
            "performance",
            "compare",
            "--baseline",
            "baseline.json",
            "--current",
            "baseline.json",
            "--max-regression-percent",
            "20",
            "--output",
            "loose-evidence.json"
        ]
    )
    .status
    .success());
    assert!(!root.join("loose-evidence.json").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn comparison_rejects_tampered_metrics_and_unmatched_inputs() {
    let root = fixture();
    assert!(benchmark(&root, "printf measured", "baseline.json")
        .status
        .success());
    let mut changed: Value =
        serde_json::from_slice(&fs::read(root.join("baseline.json")).unwrap()).unwrap();
    changed["summary"]["p50_ms"] = serde_json::json!(0.001);
    fs::write(
        root.join("tampered.json"),
        serde_json::to_vec(&changed).unwrap(),
    )
    .unwrap();
    assert!(!forge(
        &root,
        &[
            "performance",
            "compare",
            "--baseline",
            "baseline.json",
            "--current",
            "tampered.json"
        ]
    )
    .status
    .success());
    fs::write(root.join("input.txt"), "different workload\n").unwrap();
    assert!(benchmark(&root, "printf measured", "current.json")
        .status
        .success());
    assert!(!forge(
        &root,
        &[
            "performance",
            "compare",
            "--baseline",
            "baseline.json",
            "--current",
            "current.json"
        ]
    )
    .status
    .success());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn failed_workload_source_drift_and_overwrites_issue_no_new_receipt() {
    let root = fixture();
    assert!(!benchmark(&root, "exit 2", "failed.json").status.success());
    assert!(!root.join("failed.json").exists());
    assert!(!benchmark(&root, "printf changed > src.rs", "drift.json")
        .status
        .success());
    assert!(!root.join("drift.json").exists());
    assert!(benchmark(&root, "true", "once.json").status.success());
    let bytes = fs::read(root.join("once.json")).unwrap();
    assert!(!benchmark(&root, "true", "once.json").status.success());
    assert_eq!(bytes, fs::read(root.join("once.json")).unwrap());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn dirty_preview_only_plans_affected_targets_and_does_not_create_gate_state() {
    let root = fixture();
    fs::create_dir_all(root.join("native/forge/src")).unwrap();
    fs::write(root.join("native/forge/src/new.rs"), "fn changed() {}\n").unwrap();
    let run = forge(&root, &["preview", "--path", "native/forge/src/new.rs"]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let plan: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(plan["advisory"], true);
    assert_eq!(plan["targets"][0]["crate_name"], "forge");
    assert!(!root.join(".git/forge-checks").exists());
    assert!(!root.join(".git/forge-previews").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn preview_reports_excluded_interpreter_contracts_and_keeps_native_dependents() {
    let root = fixture();
    let path = "native/conductor-native/tests/python_contracts_gate_rollout.rs";
    let run = forge(&root, &["preview", "--path", path]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let plan: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(
        plan["excluded_compatibility_tests"],
        serde_json::json!([path])
    );
    let targets = plan["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 2);
    assert!(targets.iter().any(|row| row["crate_name"] == "forge"));
    for row in targets {
        assert!(!row["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "python-compat-tests"));
        assert!(!row["selector"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "python_contracts_gate_rollout"));
    }
    let native = forge(
        &root,
        &[
            "preview",
            "--path",
            "native/conductor-native/tests/python_contracts_discovery.rs",
        ],
    );
    assert!(native.status.success());
    let plan: Value = serde_json::from_slice(&native.stdout).unwrap();
    assert_eq!(plan["excluded_compatibility_tests"], serde_json::json!([]));
    assert!(plan["targets"].as_array().unwrap().iter().any(|row| {
        row["selector"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "python_contracts_discovery")
    }));
    assert!(!root.join(".git/forge-previews").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unavailable_requested_profiler_fails_before_workload() {
    let root = fixture();
    let run = Command::new(forge_binary::path())
        .args([
            "performance",
            "profile",
            "--tool",
            "py-spy",
            "--output",
            "out.svg",
            "--",
            "python",
            "program.py",
        ])
        .current_dir(&root)
        .env("PATH", &root)
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(
        String::from_utf8_lossy(&run.stderr).contains("optional profiler py-spy is unavailable")
    );
    assert!(!root.join("out.svg").exists());
    fs::remove_dir_all(root).unwrap();
}

fn preview_host_target() -> String {
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let mut command = Command::new(compiler);
    command.arg("-vV");
    let output =
        forge::process_probe::run(&mut command, std::time::Duration::from_secs(5), 4096).unwrap();
    assert!(output.status.success());
    let text = std::str::from_utf8(&output.stdout).unwrap();
    let host = text
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap();
    assert!(
        !host.is_empty()
            && host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    );
    host.into()
}

fn preview_fixture_source(version: u8) -> String {
    assert!(matches!(version, 1 | 2));
    format!(
        r#"fn main() {{ println!("{version}"); }}
#[test]
fn preview_smoke() {{
    let binary = std::env::var_os("FORGE_TEST_BIN").expect("explicit installed fixture binary");
    let output = std::process::Command::new(binary).output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout.as_slice(), b"{version}\n");
}}
"#
    )
}

fn preview_workspace(root: &Path, target: &str) -> PathBuf {
    // A stale interpreter in the checkout must not be discovered or executed.
    fs::create_dir_all(root.join(".venv/bin")).unwrap();
    fs::write(root.join(".venv/bin/python"), "not an executable\n").unwrap();
    fs::write(root.join(".gitignore"), ".venv/\n").unwrap();
    fs::create_dir_all(root.join("native/forge/src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers=['native/forge','native/forge-cli']\ndefault-members=['native/forge','native/forge-cli']\nresolver='2'\n",
    )
    .unwrap();
    fs::write(
        root.join("native/forge/Cargo.toml"),
        "[package]\nname='forge'\nversion='0.1.0'\nedition='2021'\nautobins=false\nbuild=false\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("native/forge-cli")).unwrap();
    fs::write(
        root.join("native/forge-cli/Cargo.toml"),
        "[package]\nname='forge-cli'\nversion='0.1.0'\nedition='2021'\nautobins=false\n[[bin]]\nname='forge'\npath='../forge/src/main.rs'\n[dependencies]\nforge={path='../forge'}\n",
    )
    .unwrap();
    fs::create_dir(root.join(".cargo")).unwrap();
    fs::write(
        root.join(".cargo/config.toml"),
        format!("[build]\ntarget=\"{target}\"\n"),
    )
    .unwrap();
    fs::write(
        root.join("native/forge/src/lib.rs"),
        "pub fn native_library() -> u8 { 7 }\n",
    )
    .unwrap();
    let source = root.join("native/forge/src/main.rs");
    fs::write(&source, preview_fixture_source(1)).unwrap();
    assert!(Command::new("cargo")
        .args([
            "generate-lockfile",
            "--offline",
            "--manifest-path",
            "Cargo.toml"
        ])
        .current_dir(root)
        .status()
        .unwrap()
        .success());
    source
}

fn execute_preview_fixture(root: &Path) -> Value {
    let result = Command::new(forge_binary::path())
        .args([
            "preview",
            "--path",
            "native/forge/src/main.rs",
            "--execute",
            "--filter",
            "preview_smoke",
        ])
        .current_dir(root)
        .env_remove("CARGO_BUILD_TARGET")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["native_only"], true);
    assert_eq!(report["excluded_compatibility_test_count"], 0);
    serde_json::from_slice::<Value>(&fs::read(report["receipt"].as_str().unwrap()).unwrap())
        .unwrap()
}

fn preview_binary_stdout(binary: &Path) -> Vec<u8> {
    let mut command = Command::new(binary);
    command.env("PATH", "");
    let output =
        forge::process_probe::run(&mut command, std::time::Duration::from_secs(5), 4096).unwrap();
    assert!(output.status.success());
    output.stdout
}

#[test]
fn executing_dirty_preview_reuses_exact_configuration_and_invalidates_changed_bytes() {
    let root = fixture();
    let target = preview_host_target();
    let source = preview_workspace(&root, &target);
    let first = execute_preview_fixture(&root);
    assert_eq!(first["records"][0]["build_reused"], false);
    let cache = Path::new(first["records"][0]["cache"].as_str().unwrap());
    let artifacts = cache.join("artifacts");
    let installed = cache.join("test-install/bin/forge");
    assert_eq!(preview_binary_stdout(&installed).as_slice(), b"1\n");
    assert!(artifacts.join(&target).join("debug/forge").is_file());
    let obsolete = artifacts.join("debug/forge");
    assert!(
        !obsolete.exists(),
        "custom target must not produce the unqualified path"
    );
    fs::create_dir_all(obsolete.parent().unwrap()).unwrap();
    fs::copy(&installed, &obsolete).unwrap();
    assert_eq!(
        execute_preview_fixture(&root)["records"][0]["build_reused"],
        true
    );
    let old_source = preview_fixture_source(1);
    let new_source = preview_fixture_source(2);
    assert_eq!(old_source.len(), new_source.len());
    fs::write(&source, new_source).unwrap();
    let changed = execute_preview_fixture(&root);
    assert_eq!(changed["records"][0]["build_reused"], false);
    assert_ne!(
        first["records"][0]["source_sha256"],
        changed["records"][0]["source_sha256"]
    );
    assert_eq!(first["records"][0]["cache"], changed["records"][0]["cache"]);
    assert_eq!(preview_binary_stdout(&installed).as_slice(), b"2\n");
    // Cargo may remove the orphan during package cleanup. Either absence or
    // stale1 would make a guessed-path handoff fail the unit test expecting2.
    if obsolete.exists() {
        assert_eq!(preview_binary_stdout(&obsolete).as_slice(), b"1\n");
    }
    assert!(!root.join(".git/forge-checks").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn cargo_flamegraph_receives_its_required_literal_subcommand() {
    use std::os::unix::fs::PermissionsExt;
    let root = fixture();
    let tools = root.join("tools");
    fs::create_dir_all(&tools).unwrap();
    let profiler = tools.join("cargo-flamegraph");
    fs::write(&profiler, "#!/bin/sh\nset -eu\ntest \"$1\" = flamegraph\ntest \"$2\" = --output\ntest \"$4\" = --bin\ntest \"$5\" = forge\nprintf '<svg/>' > \"$3\"\n").unwrap();
    fs::set_permissions(&profiler, fs::Permissions::from_mode(0o755)).unwrap();
    let perf = tools.join("perf");
    fs::write(&perf, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&perf, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", tools.display(), std::env::var("PATH").unwrap());
    let run = Command::new(forge_binary::path())
        .args([
            "performance",
            "profile",
            "--tool",
            "cargo-flamegraph",
            "--output",
            "profile.svg",
            "--",
            "--bin",
            "forge",
        ])
        .current_dir(&root)
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        fs::read_to_string(root.join("profile.svg")).unwrap(),
        "<svg/>"
    );
    fs::remove_dir_all(root).unwrap();
}
