//! `forge land <branch>`: land a branch on the integration line from a
//! persistent local clone, with the host's own checks, and no CI service.
//!
//! One lander at a time (flock beside the clone). The clone keeps its
//! ignored state -- a venv, cargo `target/` -- between landings, so setup is
//! incremental rather than a reinstall. The branch is rebased onto the
//! target, the host's declared checks run bounded, and the rebased head is
//! pushed as a fast-forward of the target: the remote refusing a non-ff push
//! is the race check against anyone who landed meanwhile. Then the branch is
//! deleted, leased to the sha that was checked.
//!
//! The host owns every policy: `.forge/land.toml` names the clone, the
//! setup, the checks, which paths select them, their bounds, which are
//! blocking, and which commit trailers are required. Forge supplies only
//! the mechanism.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use clap::Args;
use regex::Regex;
use serde::Deserialize;

use crate::land_exec::{git, git_ok, run_shell, tail, Outcome, ShellRun};

pub(crate) const CONFIG_PATH: &str = ".forge/land.toml";
const WORK_BRANCH: &str = "forge-land";

#[derive(Args)]
pub struct LandArgs {
    /// The remote branch to land.
    pub branch: String,
    /// Run everything except the push and the branch delete.
    #[arg(long)]
    pub dry_run: bool,
    /// Config to bootstrap from; defaults to `.forge/land.toml` in the
    /// current checkout. Checks are re-read from the target branch's copy
    /// when it has one, so a branch cannot loosen its own gate.
    #[arg(long)]
    pub config: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "default_remote")]
    pub remote: String,
    pub target: String,
    /// The persistent clone; created on first use. Defaults to
    /// `<cache>/llm-forge/land/<repo>` under `$XDG_CACHE_HOME` (or `~/.cache`).
    #[serde(default)]
    pub clone_dir: Option<PathBuf>,
    /// Trailer keys every landed commit must carry, e.g. `["Agent"]`.
    #[serde(default)]
    pub required_trailers: Vec<String>,
    /// Directories (relative to the clone) prepended to PATH for every step.
    #[serde(default)]
    pub path_prepend: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Always run, in order, before any check; any failure blocks.
    #[serde(default)]
    pub setup: Vec<Step>,
    #[serde(default, rename = "check")]
    pub checks: Vec<Step>,
    /// Shell command run in the invoking checkout after a successful push, only
    /// when that checkout is on `target`; preceded by `git fetch <remote> <target>`.
    /// Failure warns and never fails the land.
    #[serde(default)]
    pub post_land: Option<String>,
}

/// What the post-land hook did in the invoking checkout.
#[derive(Debug, PartialEq, Eq)]
pub enum PostLand {
    Skipped(String),
    Ran,
    Failed(String),
}

const POST_LAND_TIMEOUT: Duration = Duration::from_secs(600);

/// Fetch the target and run `post_land` in `here`, never erroring: the push has
/// already happened, so every failure is reported as a value.
pub fn post_land(here: &Path, config: &Config) -> PostLand {
    let Some(command) = &config.post_land else {
        return PostLand::Skipped("no post_land configured".to_string());
    };
    match git(here, &["symbolic-ref", "--short", "-q", "HEAD"]) {
        Ok(branch) if branch == config.target => {}
        Ok(branch) => {
            return PostLand::Skipped(format!("checkout is on {branch}, not {}", config.target))
        }
        Err(_) => return PostLand::Skipped("checkout has a detached HEAD".to_string()),
    }
    if let Err(error) = git(here, &["fetch", "--quiet", &config.remote, &config.target]) {
        return PostLand::Failed(format!("{error:#}"));
    }
    let log = std::env::temp_dir().join(format!("forge-post-land-{}.log", std::process::id()));
    let run = ShellRun {
        command,
        cwd: here,
        env: &[],
        log: &log,
        timeout: POST_LAND_TIMEOUT,
    };
    match run_shell(&run) {
        Ok(Outcome::Passed) => {
            // Only a failure's log is worth keeping; losing the race to remove it is harmless.
            let _ = std::fs::remove_file(&log);
            PostLand::Ran
        }
        Ok(outcome) => PostLand::Failed(format!(
            "`{command}` {outcome:?}; full log {}; log tail:\n{}",
            log.display(),
            tail(&log, 20)
        )),
        Err(error) => PostLand::Failed(format!("`{command}`: {error:#}")),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub name: String,
    pub run: String,
    /// Regexes over changed paths; the step runs when any path matches one.
    /// Empty means always.
    #[serde(default)]
    pub paths: Vec<String>,
    pub timeout_s: u64,
    #[serde(default = "default_true")]
    pub blocking: bool,
}

fn default_remote() -> String {
    "origin".to_string()
}

fn default_true() -> bool {
    true
}

impl Config {
    pub fn parse(text: &str) -> Result<Self> {
        let config: Config = toml::from_str(text).context("parsing land config")?;
        for step in config.setup.iter().chain(&config.checks) {
            step.validate()?;
        }
        Ok(config)
    }
}

impl Step {
    pub(crate) fn validate(&self) -> Result<()> {
        for pattern in &self.paths {
            Regex::new(pattern).with_context(|| format!("step {}: bad path regex", self.name))?;
        }
        if self.timeout_s == 0 {
            bail!("step {}: timeout_s must be positive", self.name);
        }
        Ok(())
    }
}

/// True when the step has no path filter or any changed path matches it.
pub fn selected(step: &Step, changed: &[String]) -> bool {
    if step.paths.is_empty() {
        return true;
    }
    let patterns: Vec<Regex> = step
        .paths
        .iter()
        .map(|p| Regex::new(p).expect("validated"))
        .collect();
    changed
        .iter()
        .any(|path| patterns.iter().any(|re| re.is_match(path)))
}

/// Commits (`sha subject`) missing any required trailer, given
/// `git log --format=%H%x1f%s%x1f%(trailers:only,unfold)%x1e` output.
pub fn missing_trailers(log: &str, required: &[String]) -> Vec<String> {
    let mut missing = Vec::new();
    for record in log.split('\u{1e}').map(str::trim).filter(|r| !r.is_empty()) {
        let mut fields = record.splitn(3, '\u{1f}');
        let sha = fields.next().unwrap_or_default();
        let subject = fields.next().unwrap_or_default();
        let trailers = fields.next().unwrap_or_default();
        for key in required {
            let prefix = format!("{key}:");
            let present = trailers.lines().any(|line| {
                line.strip_prefix(&prefix)
                    .is_some_and(|v| !v.trim().is_empty())
            });
            if !present {
                missing.push(format!(
                    "{} {subject} (no {key}:)",
                    &sha[..sha.len().min(10)]
                ));
            }
        }
    }
    missing
}

pub fn run(args: LandArgs) -> Result<u8> {
    let here = std::env::current_dir()?;
    let config_path = args
        .config
        .clone()
        .unwrap_or_else(|| here.join(CONFIG_PATH));
    let text = std::fs::read_to_string(&config_path)
        .with_context(|| format!("reading {}", config_path.display()))?;
    let boot = Config::parse(&text)?;
    let url = git(&here, &["remote", "get-url", &boot.remote])?;
    let clone_dir = resolve_clone_dir(boot.clone_dir.as_deref(), "land", &url)?;
    let _lock = acquire_lock(&clone_dir)?;
    let clone = prepare_clone(&clone_dir, &boot, &url, &here)?;
    let config = target_config(&clone, &boot)?.unwrap_or(boot);
    let landing = rebase(&clone, &config, &args.branch)?;
    let failed = run_steps(&clone, &config, &landing)?;
    if failed > 0 {
        eprintln!(
            "land: {failed} blocking step(s) failed; {} not landed",
            args.branch
        );
        return Ok(1);
    }
    if args.dry_run {
        println!(
            "land: dry run passed; {} would land as {}",
            args.branch, landing.head
        );
        return Ok(0);
    }
    publish(&clone, &config, &args.branch, &landing)?;
    report_post_land(&here, &config);
    Ok(0)
}

/// The returned File holds the lock until it is dropped.
pub(crate) fn acquire_lock(clone_dir: &Path) -> Result<File> {
    let lock_path = clone_dir.with_extension("lock");
    if let Some(parent) = lock_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&lock_path)
        .with_context(|| format!("opening {}", lock_path.display()))?;
    let fd = file.as_raw_fd();
    // SAFETY: flock(2) on an fd this process owns; the lock is released
    // when the guard's File closes.
    if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        eprintln!("forge: another run holds {}; waiting", lock_path.display());
        if unsafe { libc::flock(fd, libc::LOCK_EX) } != 0 {
            bail!(
                "flock {}: {}",
                lock_path.display(),
                std::io::Error::last_os_error()
            );
        }
    }
    Ok(file)
}

/// The configured clone directory, else `<cache>/llm-forge/<kind>/<repo>` where
/// `<cache>` is `$XDG_CACHE_HOME` or `~/.cache` and `<repo>` is the remote URL's
/// last path component, so a repo needs no config and no spare data disk.
pub(crate) fn resolve_clone_dir(
    configured: Option<&Path>,
    kind: &str,
    url: &str,
) -> Result<PathBuf> {
    if let Some(dir) = configured {
        return Ok(dir.to_path_buf());
    }
    let cache = match std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").context("HOME is unset")?).join(".cache"),
    };
    default_under_cache(&cache, kind, url)
}

fn default_under_cache(cache: &Path, kind: &str, url: &str) -> Result<PathBuf> {
    let repo = url
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .rsplit(['/', ':'])
        .next()
        .filter(|name| !name.is_empty())
        .with_context(|| format!("cannot derive a repo name from remote url {url}"))?;
    Ok(cache.join("llm-forge").join(kind).join(repo))
}

#[cfg(test)]
mod clone_dir_tests {
    use super::*;

    #[test]
    fn default_is_per_repo_and_per_kind_under_the_cache() {
        let cache = Path::new("/c");
        for (url, repo) in [
            ("git@github.com:tim/LLM.git", "LLM"),
            ("https://github.com/tim/llm-forge.git/", "llm-forge"),
            ("/home/dev/Projects/LLM", "LLM"),
        ] {
            assert_eq!(
                default_under_cache(cache, "land", url).unwrap(),
                Path::new("/c/llm-forge/land").join(repo)
            );
        }
        assert_ne!(
            default_under_cache(cache, "land", "x/r").unwrap(),
            default_under_cache(cache, "sweep", "x/r").unwrap()
        );
        assert!(default_under_cache(cache, "land", "").is_err());
    }

    #[test]
    fn configured_dir_wins() {
        let dir = resolve_clone_dir(Some(Path::new("/d/x")), "land", "").unwrap();
        assert_eq!(dir, Path::new("/d/x"));
    }
}

fn prepare_clone(clone: &Path, config: &Config, url: &str, here: &Path) -> Result<PathBuf> {
    let clone = clone.to_path_buf();
    sync_clone(&clone, &config.remote, url)?;
    // The rebase writes commits, so it needs the invoker's identity; a
    // machine without a global one would otherwise fail every real rebase.
    for key in ["user.name", "user.email"] {
        let value = git(here, &["config", key])
            .with_context(|| format!("{key} is unset where forge land was invoked"))?;
        git(&clone, &["config", key, &value])?;
    }
    Ok(clone)
}

/// Creates the persistent clone on first use, clears what a killed run left,
/// and fetches `remote`.
pub(crate) fn sync_clone(clone: &Path, remote: &str, url: &str) -> Result<()> {
    if !clone.join(".git").exists() {
        let parent = clone.parent().context("clone_dir has no parent")?;
        std::fs::create_dir_all(parent)?;
        let dest = clone.to_string_lossy().to_string();
        git(
            parent,
            &["clone", "--quiet", "--origin", remote, url, &dest],
        )?;
    }
    git(clone, &["remote", "set-url", remote, url])?;
    // A previous landing killed mid-rebase leaves state behind; clear it.
    // `clean -fd` without `-x` keeps ignored state (venv, target/).
    let _ = git_ok(clone, &["rebase", "--abort"]);
    git(clone, &["reset", "--quiet", "--hard"])?;
    git(clone, &["clean", "-fdq"])?;
    git(clone, &["fetch", "--quiet", "--prune", remote])?;
    Ok(())
}

/// The target branch's own config, when it has one.
fn target_config(clone: &Path, boot: &Config) -> Result<Option<Config>> {
    let spec = format!("{}/{}:{CONFIG_PATH}", boot.remote, boot.target);
    if !git_ok(clone, &["cat-file", "-e", &spec]) {
        eprintln!(
            "land: {} has no {CONFIG_PATH}; using the bootstrap config",
            boot.target
        );
        return Ok(None);
    }
    Config::parse(&git(clone, &["show", &spec])?).map(Some)
}

struct Landing {
    branch_sha: String,
    base: String,
    head: String,
    changed: Vec<String>,
}

fn rebase(clone: &Path, config: &Config, branch: &str) -> Result<Landing> {
    let remote_branch = format!("{}/{branch}", config.remote);
    let target = format!("{}/{}", config.remote, config.target);
    let branch_sha = git(
        clone,
        &[
            "rev-parse",
            "--verify",
            &format!("{remote_branch}^{{commit}}"),
        ],
    )
    .with_context(|| format!("{remote_branch} does not exist; push it first"))?;
    let base = git(clone, &["rev-parse", &target])?;
    git(
        clone,
        &["checkout", "--quiet", "-B", WORK_BRANCH, &branch_sha],
    )?;
    if let Err(err) = git(clone, &["rebase", "--quiet", &base]) {
        let _ = git_ok(clone, &["rebase", "--abort"]);
        bail!("{branch} does not rebase onto {target}; rebase it yourself and push\n{err:#}");
    }
    let head = git(clone, &["rev-parse", "HEAD"])?;
    let range = format!("{base}..{head}");
    let count = git(clone, &["rev-list", "--count", &range])?;
    if count == "0" {
        bail!("{branch} has nothing that is not already on {target}");
    }
    let log = git(
        clone,
        &[
            "log",
            "--format=%H%x1f%s%x1f%(trailers:only,unfold)%x1e",
            &range,
        ],
    )?;
    let missing = missing_trailers(&log, &config.required_trailers);
    if !missing.is_empty() {
        bail!(
            "commits missing required trailers:\n  {}",
            missing.join("\n  ")
        );
    }
    let changed = git(clone, &["diff", "--name-only", &format!("{base}...{head}")])?
        .lines()
        .map(str::to_string)
        .collect();
    println!("land: {branch} rebased onto {target} ({count} commit(s), head {head})");
    Ok(Landing {
        branch_sha,
        base,
        head,
        changed,
    })
}

/// Runs setup then the selected checks; returns the blocking failure count.
fn run_steps(clone: &Path, config: &Config, landing: &Landing) -> Result<usize> {
    let log_dir = clone.with_extension("logs");
    std::fs::create_dir_all(&log_dir)?;
    let changed_file = log_dir.join("changed.txt");
    std::fs::write(&changed_file, landing.changed.join("\n") + "\n")?;
    let env = step_env(clone, config, &landing.base, &changed_file)?;
    for step in &config.setup {
        if !run_step(clone, step, &env, &log_dir)?.passed() {
            eprintln!("land: setup {} failed; no checks run", step.name);
            return Ok(1);
        }
    }
    let mut failed = 0;
    for step in &config.checks {
        if !selected(step, &landing.changed) {
            println!("  skip  {} (no matching path)", step.name);
            continue;
        }
        if !run_step(clone, step, &env, &log_dir)?.passed() && step.blocking {
            failed += 1;
        }
    }
    Ok(failed)
}

pub(crate) fn step_env(
    clone: &Path,
    config: &Config,
    base: &str,
    changed: &Path,
) -> Result<Vec<(String, String)>> {
    let mut path: Vec<String> = config
        .path_prepend
        .iter()
        .map(|dir| clone.join(dir).to_string_lossy().to_string())
        .collect();
    path.push(std::env::var("PATH").unwrap_or_default());
    let mut env: Vec<(String, String)> = config.env.clone().into_iter().collect();
    env.push(("PATH".into(), path.join(":")));
    env.push(("FORGE_LAND_BASE".into(), base.to_string()));
    env.push((
        "FORGE_LAND_CHANGED".into(),
        changed.to_string_lossy().to_string(),
    ));
    Ok(env)
}

/// One step's verdict, wall time and log.
pub(crate) struct StepRun {
    pub outcome: Outcome,
    pub secs: f64,
    pub log: PathBuf,
}

impl StepRun {
    pub fn passed(&self) -> bool {
        self.outcome == Outcome::Passed
    }
}

/// Runs one step and prints its verdict line, with the log tail on failure.
pub(crate) fn run_step(
    clone: &Path,
    step: &Step,
    env: &[(String, String)],
    log_dir: &Path,
) -> Result<StepRun> {
    let log = log_dir.join(format!("{}.log", step.name.replace(['/', ' '], "_")));
    let started = Instant::now();
    let outcome = run_shell(&ShellRun {
        command: &step.run,
        cwd: clone,
        env,
        log: &log,
        timeout: Duration::from_secs(step.timeout_s),
    })?;
    let secs = started.elapsed().as_secs_f64();
    let kind = if step.blocking { "" } else { " (advisory)" };
    match outcome {
        Outcome::Passed => println!("  pass  {}{kind} {secs:.1}s", step.name),
        Outcome::Failed(code) => println!("  FAIL  {}{kind} exit {code} {secs:.1}s", step.name),
        Outcome::TimedOut => println!(
            "  FAIL  {}{kind} timed out after {}s",
            step.name, step.timeout_s
        ),
    }
    if outcome != Outcome::Passed {
        println!("        log {}\n{}", log.display(), indent(&tail(&log, 30)));
    }
    Ok(StepRun { outcome, secs, log })
}

fn indent(text: &str) -> String {
    text.lines()
        .map(|line| format!("        | {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn publish(clone: &Path, config: &Config, branch: &str, landing: &Landing) -> Result<()> {
    let target_ref = format!("{}:refs/heads/{}", landing.head, config.target);
    git(clone, &["push", "--quiet", &config.remote, &target_ref])
        .context("fast-forward push refused (the target moved?); run land again")?;
    println!("land: {} -> {} at {}", branch, config.target, landing.head);
    let lease = format!(
        "--force-with-lease=refs/heads/{branch}:{}",
        landing.branch_sha
    );
    let delete = format!(":refs/heads/{branch}");
    if let Err(error) = git(clone, &["push", "--quiet", &lease, &config.remote, &delete]) {
        // Landed already; a branch that moved after the check is kept.
        eprintln!("land: kept {branch}: {error:#}");
    }
    Ok(())
}

fn report_post_land(here: &Path, config: &Config) {
    match post_land(here, config) {
        PostLand::Ran => println!("land: post_land ran in {}", here.display()),
        PostLand::Skipped(why) => println!("land: post_land skipped ({why})"),
        PostLand::Failed(why) => eprintln!(
            "land: WARNING: landed, but post_land failed in {}: {why}",
            here.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
target = "master"
clone_dir = "/tmp/land/x"
required_trailers = ["Agent"]

[[setup]]
name = "sync"
run = "true"
timeout_s = 60

[[check]]
name = "ruff"
run = "ruff check ."
paths = ['\.py$']
timeout_s = 300

[[check]]
name = "debt"
run = "true"
timeout_s = 60
blocking = false
"#;

    fn changed(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    #[test]
    fn config_parses_defaults_and_rejects_unknown_keys() {
        let config = Config::parse(SAMPLE).unwrap();
        assert_eq!(config.remote, "origin");
        assert!(config.checks[0].blocking);
        assert!(!config.checks[1].blocking);
        assert!(Config::parse(&format!("{SAMPLE}\nbogus = 1\n")).is_err());
    }

    #[test]
    fn config_rejects_a_bad_regex_and_a_zero_timeout() {
        assert!(Config::parse(&SAMPLE.replace(r"\.py$", "(")).is_err());
        assert!(Config::parse(&SAMPLE.replace("timeout_s = 300", "timeout_s = 0")).is_err());
    }

    #[test]
    fn selection_follows_path_regexes() {
        let config = Config::parse(SAMPLE).unwrap();
        assert!(selected(&config.checks[0], &changed(&["a/b.py"])));
        assert!(!selected(
            &config.checks[0],
            &changed(&["a/b.rs", "c.pyi.txt"])
        ));
        assert!(selected(&config.checks[1], &changed(&[])));
    }

    fn run_git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    /// A clone of a bare origin, checked out on `master`.
    fn checkout(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("forge-land-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let origin = root.join("origin.git");
        let work = root.join("work");
        run_git(
            &root,
            &["init", "-q", "--bare", "-b", "master", "origin.git"],
        );
        run_git(&root, &["clone", "-q", origin.to_str().unwrap(), "work"]);
        run_git(&work, &["checkout", "-q", "-b", "master"]);
        run_git(
            &work,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@x",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "m",
            ],
        );
        run_git(&work, &["push", "-q", "origin", "master"]);
        work
    }

    fn with_post_land(command: &str) -> Config {
        // post_land is a top-level key, so it goes before the first table.
        let key = format!("required_trailers = [\"Agent\"]\npost_land = '{command}'");
        let text = SAMPLE.replacen("required_trailers = [\"Agent\"]", &key, 1);
        Config::parse(&text).unwrap()
    }

    #[test]
    fn post_land_failure_is_a_value_not_an_error_and_never_fails_the_land() {
        let work = checkout("fail");
        let failed = post_land(&work, &with_post_land("exit 3"));
        assert!(matches!(failed, PostLand::Failed(ref why) if why.contains("exit 3")));
        let log = std::env::temp_dir().join(format!("forge-post-land-{}.log", std::process::id()));
        assert!(log.exists(), "a failure keeps its log");
        report_post_land(&work, &with_post_land("exit 3"));
        let ran = post_land(&work, &with_post_land("touch ran.txt"));
        assert_eq!(ran, PostLand::Ran);
        assert!(!log.exists(), "a pass removes its log");
        assert!(work.join("ran.txt").exists());
        run_git(
            &work,
            &["remote", "set-url", "origin", "/nonexistent/origin.git"],
        );
        let fetch = post_land(&work, &with_post_land("touch never.txt"));
        assert!(matches!(fetch, PostLand::Failed(_)));
        assert!(!work.join("never.txt").exists());
        std::fs::remove_dir_all(work.parent().unwrap()).unwrap();
    }

    #[test]
    fn post_land_skips_when_checkout_is_not_on_target_or_unconfigured() {
        let work = checkout("skip");
        run_git(&work, &["checkout", "-q", "-b", "feature"]);
        let skipped = post_land(&work, &with_post_land("touch ran.txt"));
        assert!(matches!(skipped, PostLand::Skipped(ref why) if why.contains("feature")));
        assert!(!work.join("ran.txt").exists());
        run_git(&work, &["checkout", "-q", "master"]);
        let plain = Config::parse(SAMPLE).unwrap();
        assert!(matches!(post_land(&work, &plain), PostLand::Skipped(_)));
        std::fs::remove_dir_all(work.parent().unwrap()).unwrap();
    }

    #[test]
    fn trailers_must_be_present_and_nonempty() {
        let log = "aaaaaaaaaaaa\u{1f}feat: one\u{1f}Agent: llm-1\n\u{1e}\
                   bbbbbbbbbbbb\u{1f}fix: two\u{1f}Co-Authored-By: x\n\u{1e}\
                   cccccccccccc\u{1f}chore: three\u{1f}Agent:  \n\u{1e}";
        let missing = missing_trailers(log, &["Agent".to_string()]);
        assert_eq!(
            missing,
            vec![
                "bbbbbbbbbb fix: two (no Agent:)",
                "cccccccccc chore: three (no Agent:)"
            ]
        );
        assert!(missing_trailers(log, &[]).is_empty());
    }
}
