//! Source-bound, inspectable receipts for `forge check` in the Git common dir.

use std::fs;
use std::path::{Path, PathBuf};

use crate::land_exec::Usage;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const SCHEMA: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Passed,
    Failed,
    TimedOut,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepRecord {
    pub stage: String,
    pub name: String,
    pub command: String,
    pub timeout_s: u64,
    pub blocking: bool,
    pub verdict: Verdict,
    pub log_file: Option<String>,
    pub log_sha256: Option<String>,
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub schema: u32,
    pub head: String,
    pub tree: String,
    pub base_ref: String,
    pub base_sha: String,
    pub merge_base: String,
    pub policy_path: String,
    pub policy_source: String,
    pub policy_sha256: String,
    pub changed_paths: Vec<String>,
    pub changed_file_sha256: String,
    pub changed_python_sha256: String,
    pub all: bool,
    pub passed: bool,
    pub steps: Vec<StepRecord>,
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Hash arbitrary logs/sources with a constant 64 KiB working buffer.
pub fn sha256_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut input = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes).with_context(|| format!("writing {}", temporary.display()))?;
    fs::rename(&temporary, path).with_context(|| format!("renaming {}", path.display()))
}

pub fn save(path: &Path, receipt: &Receipt) -> Result<String> {
    let mut bytes = serde_json::to_vec_pretty(receipt)?;
    bytes.push(b'\n');
    let digest = sha256(&bytes);
    write_atomic(path, &bytes)?;
    Ok(digest)
}

pub fn load(path: &Path) -> Result<(Receipt, String)> {
    let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let receipt = serde_json::from_slice(&bytes).context("parsing local check receipt")?;
    Ok((receipt, sha256(&bytes)))
}

pub fn validate_logs(path: &Path, receipt: &Receipt) -> Result<()> {
    let parent = path.parent().context("receipt has no parent")?;
    for step in &receipt.steps {
        match (&step.log_file, &step.log_sha256, &step.verdict) {
            (None, None, Verdict::Skipped) if step.usage.is_none() => continue,
            (Some(file), Some(expected), verdict) if *verdict != Verdict::Skipped => {
                if file.is_empty() || file.contains('/') || file.contains('\\') || file == ".." {
                    bail!("unsafe log filename for step {}", step.name);
                }
                let actual = sha256_file(&parent.join(file))?;
                if &actual != expected {
                    bail!("log hash changed for step {}", step.name);
                }
                let usage = step
                    .usage
                    .as_ref()
                    .context("executed step has no resource measurement")?;
                if !usage.wall_ms.is_finite()
                    || usage.wall_ms < 0.0
                    || !usage.cpu_ms.is_finite()
                    || usage.cpu_ms < 0.0
                    || usage.retained_bytes != fs::metadata(parent.join(file))?.len()
                {
                    bail!("invalid resource/log measurement for step {}", step.name);
                }
            }
            _ => bail!("inconsistent log fields for step {}", step.name),
        }
    }
    Ok(())
}

pub fn receipt_dir(common_dir: &Path) -> PathBuf {
    common_dir.join("forge-checks")
}

/// Start time from a `run-<nanoseconds>-<pid>` name; `None` for anything else.
fn run_started(name: &str) -> Option<u128> {
    let (nanos, pid) = name.strip_prefix("run-")?.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(nanos) && digits(pid))
        .then(|| nanos.parse().ok())
        .flatten()
}

/// Remove the oldest attempts beyond `keep`, never `current`. The caller holds
/// the exclusive check lock, so no other attempt is being written or verified.
/// Only real directories with a generated run name are touched.
pub fn prune_runs(dir: &Path, current: &Path, keep: usize) -> Result<()> {
    let mut runs = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let started = entry.file_name().to_str().and_then(run_started);
        if let Some(started) = started {
            if entry.file_type()?.is_dir() && entry.path() != current {
                runs.push((started, entry.path()));
            }
        }
    }
    runs.sort();
    let excess = (runs.len() + 1).saturating_sub(keep);
    for (_, stale) in runs.into_iter().take(excess) {
        fs::remove_dir_all(&stale).with_context(|| format!("removing {}", stale.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prune_keeps_the_newest_runs_the_current_one_and_foreign_entries() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        // Different widths: a name sort would call run-9-1 the newest.
        for run in ["run-9-1", "run-10-1", "run-11-1", "run-12-1"] {
            fs::create_dir(at(run)).unwrap();
            fs::write(at(run).join("receipt.json"), b"{}").unwrap();
        }
        for foreign in ["run-notes", "run-1-x", "run--1", "other"] {
            fs::create_dir(at(foreign)).unwrap();
        }
        fs::write(at("run-1-1"), b"a file, not a run").unwrap();
        std::os::unix::fs::symlink(at("other"), at("run-2-1")).unwrap();

        // The current run survives even when its clock reads oldest.
        prune_runs(dir.path(), &at("run-9-1"), 3).unwrap();

        let mut left: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let expected = [
            "other",
            "run--1",
            "run-1-1",
            "run-1-x",
            "run-11-1",
            "run-12-1",
            "run-2-1",
            "run-9-1",
            "run-notes",
        ];
        assert_eq!(left, expected);
    }

    #[test]
    fn changed_log_invalidates_receipt() {
        let dir = std::env::temp_dir().join(format!("forge-receipt-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("run.log"), b"original").unwrap();
        let receipt = Receipt {
            schema: SCHEMA,
            head: "a".into(),
            tree: "b".into(),
            base_ref: "main".into(),
            base_sha: "c".into(),
            merge_base: "c".into(),
            policy_path: ".forge/local-check.toml".into(),
            policy_source: "HEAD".into(),
            policy_sha256: "d".into(),
            changed_paths: vec![],
            changed_file_sha256: "e".into(),
            changed_python_sha256: "f".into(),
            all: true,
            passed: true,
            steps: vec![StepRecord {
                stage: "check".into(),
                name: "one".into(),
                command: "true".into(),
                timeout_s: 1,
                blocking: true,
                verdict: Verdict::Passed,
                log_file: Some("run.log".into()),
                log_sha256: Some(sha256(b"original")),
                usage: Some(Usage {
                    retained_bytes: 8,
                    ..Usage::default()
                }),
            }],
        };
        let path = dir.join("receipt.json");
        save(&path, &receipt).unwrap();
        validate_logs(&path, &receipt).unwrap();
        fs::write(dir.join("run.log"), b"changed").unwrap();
        assert!(validate_logs(&path, &receipt).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
