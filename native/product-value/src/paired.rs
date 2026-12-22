//! Helpers shared by the paired runner (`main.rs`) and the native-only comparison.
use anyhow::{ensure, Result};
use conductor_native::performance_receipt::{summarize, Sample};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    os::unix::fs::MetadataExt,
    path::Path,
    process::Command,
};
pub fn command(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("PATH", "")
        .env("HOME", home)
        .env("TMPDIR", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("LANG", "C.UTF-8")
        .env("FORGE_LEDGER_DISABLE", "1")
        .current_dir(home);
    command
}
pub fn hash_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let before = file.metadata()?;
    ensure!(
        before.is_file() && before.len() <= 1024 * 1024 * 1024,
        "tool must be bounded regular file"
    );
    let mut hash = Sha256::new();
    let mut buffer = [0; 65536];
    let mut total = 0u64;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        ensure!(total <= 1024 * 1024 * 1024, "tool grew beyond limit");
        hash.update(&buffer[..count]);
    }
    let after = fs::metadata(path)?;
    ensure!(
        (
            before.dev(),
            before.ino(),
            before.len(),
            before.mtime(),
            before.ctime()
        ) == (
            after.dev(),
            after.ino(),
            after.len(),
            after.mtime(),
            after.ctime()
        ),
        "tool changed while hashing"
    );
    Ok(format!("{:x}", hash.finalize()))
}
pub fn host() -> Value {
    let read = |p: &str| fs::read_to_string(p).ok();
    let status = read("/proc/self/status").unwrap_or_default();
    let cgroup = read("/proc/self/cgroup").unwrap_or_default();
    let relative = cgroup
        .lines()
        .find_map(|l| l.strip_prefix("0::"))
        .unwrap_or("/");
    let path = Path::new("/sys/fs/cgroup").join(relative.trim_start_matches('/'));
    json!({"isolation":"shared unisolated host; no affinity/governor/service changes","loadavg":read("/proc/loadavg"),
        "cpu_pressure":read("/proc/pressure/cpu"),"memory_pressure":read("/proc/pressure/memory"),
        "affinity":status.lines().find(|l|l.starts_with("Cpus_allowed_list:")),"cgroup":cgroup,
        "cpu_max":fs::read_to_string(path.join("cpu.max")).ok(),"cpuset_effective":fs::read_to_string(path.join("cpuset.cpus.effective")).ok(),
        "kernel":read("/proc/sys/kernel/osrelease")})
}
fn p95(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[((values.len() as f64 * 0.95).ceil() as usize).saturating_sub(1)]
}
pub fn summary(samples: &[Sample]) -> Result<Value> {
    let mut result = serde_json::to_value(summarize(samples).map_err(anyhow::Error::msg)?)?;
    result["cpu_p95_ms"] = json!(p95(samples.iter().map(|s| s.cpu_ms).collect()));
    result["rss_p95_bytes"] = json!(p95(samples
        .iter()
        .map(|s| s.max_rss_bytes as f64)
        .collect()));
    Ok(result)
}
pub fn accounting(report: &Value) -> Value {
    let rows: Vec<_> = report["relocation"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c["raw"].as_array().unwrap())
        .collect();
    let counts = |replay: bool| {
        let mut result = json!({"planned":rows.len(),"started":0,"completed":0,"failed":0,"censored":0,"unstarted":0});
        for row in &rows {
            let status = if replay {
                &row["idempotence"]["status"]
            } else {
                &row["status"]
            };
            let label = status.as_str().unwrap();
            result[label] = json!(result[label].as_u64().unwrap() + 1);
            if label != "unstarted" {
                result["started"] = json!(result["started"].as_u64().unwrap() + 1);
            }
        }
        result
    };
    json!({"measurement_attempts_including_warmups":counts(false),"separate_untimed_idempotence_attempts":counts(true)})
}
