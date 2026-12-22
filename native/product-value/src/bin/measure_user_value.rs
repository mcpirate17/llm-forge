//! What a user gets: how much smaller Forge's code views are than whole files, and
//! how long each hook delays a tool call. The report names no host path.
use anyhow::{ensure, Context, Result};
use clap::Parser;
use serde_json::{json, Value};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

const BUCKETS: [(u64, u64); 4] = [
    (1, 2_000),
    (2_000, 8_000),
    (8_000, 20_000),
    (20_000, u64::MAX),
];
const VIEWS: [(&str, &[&str]); 2] = [
    ("context", &["code", "context", "--no-graph"]),
    ("fold", &["code", "fold", "--max-bytes", "1000000"]),
];

#[derive(Parser)]
struct Args {
    /// A disposable clone: hooks may write session state into it.
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    forge: PathBuf,
    #[arg(long)]
    output: PathBuf,
    /// Timed calls per hook case.
    #[arg(long, default_value_t = 50)]
    samples: usize,
    #[arg(long, default_value_t = 4)]
    jobs: usize,
}

struct Size {
    file: u64,
    views: [Option<u64>; 2],
}

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()?;
    ensure!(output.status.success(), "git {args:?} failed");
    Ok(String::from_utf8(output.stdout)?)
}

fn view_bytes(args: &Args, state: &Path, view: &[&str], file: &str) -> Result<Option<u64>> {
    let output = Command::new(&args.forge)
        .args(view)
        .arg(file)
        .env("XDG_STATE_HOME", state)
        .current_dir(&args.repo)
        .output()?;
    Ok(output
        .status
        .success()
        .then_some(output.stdout.len() as u64))
}

fn sizes(args: &Args, state: &Path) -> Result<Vec<Size>> {
    let listed = git(&args.repo, &["ls-files", "*.py", "*.rs"])?;
    let files: Vec<&str> = listed
        .lines()
        .filter(|f| !f.contains("/fixtures/"))
        .collect();
    let next = Mutex::new(files.iter());
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..args.jobs.max(1))
            .map(|_| {
                scope.spawn(|| -> Result<()> {
                    loop {
                        let Some(file) = next.lock().unwrap().next() else {
                            return Ok(());
                        };
                        let bytes = args.repo.join(file).metadata()?.len();
                        if bytes == 0 {
                            continue;
                        }
                        let mut views = [None; 2];
                        for (slot, (_, view)) in views.iter_mut().zip(VIEWS) {
                            *slot = view_bytes(args, state, view, file)?;
                        }
                        found.lock().unwrap().push(Size { file: bytes, views });
                    }
                })
            })
            .collect();
        workers.into_iter().try_for_each(|w| w.join().unwrap())
    })?;
    Ok(found.into_inner().unwrap())
}

fn size_report(sizes: &[Size]) -> Value {
    let rows = BUCKETS.iter().map(|&(low, high)| {
        let group: Vec<_> = sizes.iter().filter(|s| s.file >= low && s.file < high).collect();
        let mut row = json!({"min_bytes": low, "files": group.len()});
        if high != u64::MAX {
            row["below_bytes"] = json!(high);
        }
        for (index, (name, _)) in VIEWS.iter().enumerate() {
            let shown: Vec<_> = group
                .iter()
                .filter_map(|s| s.views[index].map(|v| (s.file, v)))
                .collect();
            let whole: u64 = shown.iter().map(|x| x.0).sum();
            let viewed: u64 = shown.iter().map(|x| x.1).sum();
            row[*name] = json!({
                "percent_of_file": (whole > 0).then(|| (100.0 * viewed as f64 / whole as f64).round()),
                "not_smaller_than_file": shown.iter().filter(|x| x.1 >= x.0).count(),
                "failed": group.len() - shown.len(),
            });
        }
        row
    });
    Value::Array(rows.collect())
}

fn hook_once(args: &Args, state: &Path, event: &str, payload: &Value) -> Result<Duration> {
    let started = Instant::now();
    let mut child = Command::new(&args.forge)
        .args(["hook", event])
        .env("FORGE_MODE", "warn")
        .env("FORGE_HOOK_STANDALONE", "1")
        .env("CLAUDE_PROJECT_DIR", &args.repo)
        .env("XDG_STATE_HOME", state)
        .current_dir(&args.repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    child
        .stdin
        .take()
        .context("hook stdin")?
        .write_all(payload.to_string().as_bytes())?;
    ensure!(child.wait()?.success(), "{event} hook failed");
    Ok(started.elapsed())
}

/// Nearest-rank percentile of sorted times, in milliseconds to one decimal.
fn percentile(sorted: &[Duration], percent: usize) -> f64 {
    let rank = (sorted.len() * percent).div_ceil(100).max(1);
    (sorted[rank - 1].as_secs_f64() * 10_000.0).round() / 10.0
}

fn hook_report(args: &Args, state: &Path) -> Result<Value> {
    let file = args.repo.join("README.md");
    let cases = [
        (
            "read",
            "PreToolUse",
            json!({"tool_name":"Read","tool_input":{"file_path":file,"limit":40}}),
        ),
        (
            "shell",
            "PreToolUse",
            json!({"tool_name":"Bash","tool_input":{"command":"git status --short"}}),
        ),
        (
            "edit",
            "PreToolUse",
            json!({"tool_name":"Edit","tool_input":{"file_path":file,"old_string":"a","new_string":"b"}}),
        ),
        (
            "shell",
            "PostToolUse",
            json!({"tool_name":"Bash","tool_input":{"command":"git status --short"},"tool_response":{"stdout":""}}),
        ),
    ];
    let mut rows = Vec::new();
    for (call, event, mut payload) in cases {
        payload["session_id"] = json!("measure");
        payload["cwd"] = json!(args.repo);
        for _ in 0..3 {
            hook_once(args, state, event, &payload)?;
        }
        let mut times = (0..args.samples)
            .map(|_| hook_once(args, state, event, &payload))
            .collect::<Result<Vec<_>>>()?;
        times.sort();
        rows.push(json!({"event": event, "call": call, "samples": times.len(),
            "median_ms": percentile(&times, 50), "p95_ms": percentile(&times, 95)}));
    }
    Ok(Value::Array(rows))
}

fn main() -> Result<()> {
    let mut args = Args::parse();
    ensure!(args.samples > 0, "--samples must be at least 1");
    args.repo = args.repo.canonicalize()?;
    args.forge = args.forge.canonicalize()?;
    let state = tempfile::tempdir()?;
    let version = Command::new(&args.forge).arg("--version").output()?;
    // Hooks first: the size pass keeps every worker busy and would slow them.
    let hooks = hook_report(&args, state.path())?;
    let report = json!({
        "schema": "forge-user-value-v1",
        "source_commit": git(&args.repo, &["rev-parse", "HEAD"])?.trim(),
        "forge": String::from_utf8_lossy(&version.stdout).trim(),
        "load_average": std::fs::read_to_string("/proc/loadavg")?.split(' ').next(),
        "hook_delay": hooks,
        "code_views": size_report(&sizes(&args, state.path())?),
    });
    std::fs::write(&args.output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_weighted_by_bytes_and_count_views_that_save_nothing() {
        let size = |file, context, fold| Size {
            file,
            views: [context, fold],
        };
        let rows = size_report(&[
            size(100, Some(100), Some(50)),
            size(300, Some(100), None),
            size(2_000, Some(500), Some(500)),
        ]);
        assert_eq!(rows[0]["files"], 2);
        assert_eq!(
            rows[0]["context"],
            json!({"percent_of_file": 50.0, "not_smaller_than_file": 1, "failed": 0})
        );
        assert_eq!(
            rows[0]["fold"],
            json!({"percent_of_file": 50.0, "not_smaller_than_file": 0, "failed": 1})
        );
        assert_eq!(rows[1]["files"], 1);
        assert_eq!(rows[2]["context"]["percent_of_file"], Value::Null);
    }

    #[test]
    fn percentile_uses_the_nearest_rank() {
        let times: Vec<_> = (1..=20).map(Duration::from_millis).collect();
        assert_eq!(percentile(&times, 50), 10.0);
        assert_eq!(percentile(&times, 95), 19.0);
        assert_eq!(percentile(&times[..1], 95), 1.0);
    }
}
