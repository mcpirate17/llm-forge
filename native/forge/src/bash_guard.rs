//! Native port of `tooling/hooks/claude/_bash_guard.py`: command-position deny
//! rules for the PreToolUse/Bash hook.
//!
//! Matching happens at COMMAND POSITION -- the command is tokenized with the
//! same posix-shlex state machine as `write_targets` (quoted spans collapse
//! into single tokens and can no longer look like commands), split on shell
//! operators, and each resulting command is matched by its own argv. If
//! tokenization fails, this falls back to the original anywhere-in-string
//! regexes: for a deny hook, over-blocking is the safe failure.
use std::sync::LazyLock;

use regex::Regex;

use crate::write_targets::{posix_shlex, split_commands};

#[path = "inspection_guard.rs"]
mod inspection_guard;

const SHELL_RUNNERS: &[&str] = &["bash", "sh", "zsh", "dash", "ksh"];
const RECURSIVE_FLAGS: &[&str] = &["-r", "-R", "--recursive"];

const REASON_PUSH_FORCE: &str =
    "BLOCKED: git push --force. Use --force-with-lease if you must, or ask the user.";
const REASON_RESET_HARD: &str =
    "BLOCKED: git reset --hard destroys uncommitted work. Stash or commit first.";
const REASON_GIT_CLEAN: &str = "BLOCKED: git clean deletes untracked files permanently. \
     Be specific about what to remove.";
const REASON_RM_DANGER: &str = "BLOCKED: Dangerous recursive delete target.";
const REASON_PIP: &str = "BLOCKED: Use 'uv pip install' instead of raw pip.";

struct FallbackPattern {
    regex: &'static LazyLock<Regex>,
    label: &'static str,
    irreversible: bool,
}

static GIT_PUSH_PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"git\s+push\s+").unwrap());
static FORCE_FLAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:-f|--force)\b").unwrap());
static FALLBACK_RESET_HARD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"git\s+reset\s+--hard\b").unwrap());
static FALLBACK_GIT_CLEAN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"git\s+clean\s+-[fdxX]").unwrap());
static FALLBACK_RM_DANGER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"rm\s+-r[f ]*\s+(/|~/|\.\./|/home)\b").unwrap());
static FALLBACK_PIP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*pip\s+install\b").unwrap());
static FALLBACK_PYTHON_PIP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*python.*-m\s+pip\s+install\b").unwrap());
// Python's fallback pattern is `git\s+push\s+.*(?<!-with-lease)(-f|--force)\b`.
// `regex` has no lookbehind, so it's emulated: find "git push", then scan
// `(-f|--force)\b` occurrences right-to-left (mirroring the greedy `.*`,
// which prefers the rightmost split) and take the first whose preceding 11
// bytes aren't "-with-lease". Note the lookbehind checks text BEFORE the
// flag, not after -- for "--force-with-lease" the excluded text follows the
// match, so the lookbehind does not exclude it and this (like Python) still
// blocks it on the unparseable-command path. That is a latent quirk of the
// original fallback regex, preserved here rather than fixed, since only the
// tokenized path (`has_force`) is documented/tested as force-with-lease-safe.
fn push_force_fallback_matches(command: &str) -> bool {
    let Some(prefix) = GIT_PUSH_PREFIX.find(command) else {
        return false;
    };
    let mut candidates: Vec<_> = FORCE_FLAG
        .find_iter(command)
        .filter(|m| m.start() >= prefix.end())
        .collect();
    candidates.reverse();
    for m in candidates {
        let start = m.start();
        let behind = start.saturating_sub(11);
        if !command.is_char_boundary(behind) {
            return true;
        }
        if &command[behind..start] != "-with-lease" {
            return true;
        }
    }
    false
}

static FALLBACK_PATTERNS: LazyLock<Vec<FallbackPattern>> = LazyLock::new(|| {
    vec![
        FallbackPattern {
            regex: &FALLBACK_RESET_HARD,
            label: "git reset --hard",
            irreversible: true,
        },
        FallbackPattern {
            regex: &FALLBACK_GIT_CLEAN,
            label: "git clean -fd",
            irreversible: true,
        },
        FallbackPattern {
            regex: &FALLBACK_RM_DANGER,
            label: "recursive delete of a dangerous target",
            irreversible: true,
        },
        FallbackPattern {
            regex: &FALLBACK_PIP,
            label: "raw pip install",
            irreversible: false,
        },
        FallbackPattern {
            regex: &FALLBACK_PYTHON_PIP,
            label: "raw python -m pip install",
            irreversible: false,
        },
    ]
});

fn basename(exe: &str) -> &str {
    exe.rsplit('/').next().unwrap_or(exe)
}

/// True for `-f`/`--force`, but NOT `--force-with-lease`.
fn has_force(args: &[String]) -> bool {
    args.iter()
        .any(|a| a == "-f" || (a.starts_with("--force") && a != "--force-with-lease"))
}

fn is_env_assignment(token: &str) -> bool {
    let Some((key, _)) = token.split_once('=') else {
        return false;
    };
    !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !key.as_bytes()[0].is_ascii_digit()
}

/// Strip transparent command wrappers (`env`, `sudo`, `command`, `nohup`,
/// `nice`, `time`, `exec`, `builtin`, and leading `VAR=val` assignments) so
/// destructive commands cannot bypass command-position matching.
fn unwrap_command(mut argv: &[String]) -> &[String] {
    for _ in 0..8 {
        while let Some(first) = argv.first() {
            if is_env_assignment(first) {
                argv = &argv[1..];
            } else {
                break;
            }
        }
        let Some(first) = argv.first() else {
            return argv;
        };
        let exe = basename(first);
        let next = match exe {
            "env" => skip_wrapper_args(&argv[1..], &["-u", "-C", "-S"], true),
            "sudo" => skip_wrapper_args(
                &argv[1..],
                &["-u", "-g", "-C", "-p", "-h", "-r", "-t", "-T", "-U"],
                true,
            ),
            "command" | "builtin" => skip_wrapper_args(&argv[1..], &[], false),
            "nohup" | "time" => skip_wrapper_args(&argv[1..], &[], false),
            "nice" => skip_wrapper_args(&argv[1..], &["-n"], false),
            "exec" => skip_wrapper_args(&argv[1..], &["-a"], false),
            _ => return argv,
        };
        if next.len() == argv.len() {
            return argv;
        }
        argv = next;
    }
    argv
}

fn skip_wrapper_args<'a>(
    args: &'a [String],
    value_flags: &[&str],
    allow_env_assignments: bool,
) -> &'a [String] {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            return &args[i + 1..];
        }
        if value_flags.contains(&arg) {
            i += 2;
            continue;
        }
        if arg.starts_with('-') && arg != "-" {
            i += 1;
            continue;
        }
        if allow_env_assignments && is_env_assignment(arg) {
            i += 1;
            continue;
        }
        return &args[i..];
    }
    &[]
}

/// Skip global git options (`-C <dir>`, `-c k=v`, `--no-pager`, `--git-dir`,
/// etc.) to find `(subcommand, subcommand_args)`.
fn git_subcommand(args: &[String]) -> Option<(&str, &[String])> {
    const VALUE_FLAGS: &[&str] = &[
        "-C",
        "-c",
        "--git-dir",
        "--work-tree",
        "--namespace",
        "--config-env",
        "--super-prefix",
        "--attr-source",
    ];
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            return None;
        }
        if VALUE_FLAGS.contains(&arg) {
            i += 2;
            continue;
        }
        if arg.starts_with('-') {
            i += 1;
            continue;
        }
        return Some((arg, &args[i + 1..]));
    }
    None
}

fn shell_c_payload(args: &[String]) -> Option<&str> {
    for (index, arg) in args.iter().enumerate() {
        if arg == "--" {
            break;
        }
        let has_c_flag = arg == "-c"
            || (arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains('c'));
        if has_c_flag {
            return args.get(index + 1).map(String::as_str);
        }
    }
    None
}

/// Return a block reason for one command's argv, or `None` to allow. With
/// `only_irreversible`, only lasting damage counts (see [`irreversible`]).
pub(crate) fn check_command(argv: &[String], only_irreversible: bool) -> Option<String> {
    let argv = unwrap_command(argv);
    if argv.is_empty() {
        return None;
    }
    let exe = basename(&argv[0]).to_string();
    let args = &argv[1..];

    // bash -c / bash -lc "<payload>" -- re-check the payload as its own command line.
    if SHELL_RUNNERS.contains(&exe.as_str()) {
        if let Some(payload) = shell_c_payload(args) {
            return if only_irreversible {
                irreversible(payload)
            } else {
                check(payload)
            };
        }
    }

    if exe == "git" {
        if let Some((sub, rest)) = git_subcommand(args) {
            if sub == "push" && has_force(rest) {
                return Some(REASON_PUSH_FORCE.to_string());
            }
            if sub == "reset" && rest.iter().any(|a| a == "--hard") {
                return Some(REASON_RESET_HARD.to_string());
            }
            // Only SHORT flags are char-tested: "--dry-run" contains a "d" and
            // must not be mistaken for the destructive -d.
            let clean_hit = rest.iter().any(|a| {
                (a.starts_with("--") && a == "--force")
                    || (a.starts_with('-')
                        && !a.starts_with("--")
                        && a[1..].chars().any(|c| "fdxX".contains(c)))
            });
            if sub == "clean" && clean_hit {
                return Some(REASON_GIT_CLEAN.to_string());
            }
        }
    }

    if exe == "rm"
        && args.iter().any(|a| {
            RECURSIVE_FLAGS.contains(&a.as_str())
                || (a.starts_with('-') && !a.starts_with("--") && a.to_lowercase().contains('r'))
        })
    {
        for arg in args {
            if arg.starts_with('-') {
                continue;
            }
            if arg == "/" || arg.starts_with('/') || arg.starts_with("~/") || arg.starts_with("../")
            {
                return Some(REASON_RM_DANGER.to_string());
            }
        }
    }

    if only_irreversible {
        return None;
    }

    if exe == "pip" && args.first().map(|a| a == "install").unwrap_or(false) {
        return Some(REASON_PIP.to_string());
    }

    if exe.starts_with("python") {
        if let Some(index) = args.iter().position(|a| a == "-m") {
            if args.get(index + 1).map(|s| s.as_str()) == Some("pip")
                && args.get(index + 2).map(|s| s.as_str()) == Some("install")
            {
                return Some(REASON_PIP.to_string());
            }
        }
    }

    None
}

/// Return a block reason for a full command line, or `None` to allow.
pub fn check(command: &str) -> Option<String> {
    inspection_guard::check(command).or_else(|| check_line(command, false))
}

/// The commands that destroy work beyond recovery: force push, hard reset,
/// `git clean` and recursive deletes outside the project. These block even in
/// `FORGE_MODE=warn`, wherever they sit in the command line.
pub fn irreversible(command: &str) -> Option<String> {
    check_line(command, true)
}

fn check_line(command: &str, only_irreversible: bool) -> Option<String> {
    let tokens = match posix_shlex::tokenize(command, posix_shlex::PUNCTUATION_CHARS_FULL) {
        Ok(tokens) => tokens,
        Err(_) => {
            // Unparseable: fall back to the permissive-parse / aggressive-match path.
            if push_force_fallback_matches(command) {
                return Some(
                    "BLOCKED (git push --force): command could not be parsed, matched conservatively."
                        .to_string(),
                );
            }
            for pattern in FALLBACK_PATTERNS.iter() {
                if only_irreversible && !pattern.irreversible {
                    continue;
                }
                if pattern.regex.is_match(command) {
                    return Some(format!(
                        "BLOCKED ({}): command could not be parsed, matched conservatively.",
                        pattern.label
                    ));
                }
            }
            return None;
        }
    };

    for argv in split_commands(&tokens) {
        if let Some(reason) = check_command(&argv, only_irreversible) {
            return Some(reason);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocked(command: &str) -> bool {
        check(command).is_some()
    }

    #[test]
    fn blocks_force_push_but_not_force_with_lease() {
        assert!(blocked("git push --force origin master"));
        assert!(blocked("git push -f origin master"));
        assert!(!blocked("git push --force-with-lease origin master"));
        assert!(!blocked("git push origin master"));
    }

    #[test]
    fn blocks_reset_hard_but_not_soft() {
        assert!(blocked("git reset --hard HEAD~1"));
        assert!(blocked("cd /tmp && git reset --hard"));
        assert!(!blocked("git reset --soft HEAD~1"));
    }

    #[test]
    fn blocks_git_clean_short_flags_but_not_dry_run() {
        assert!(blocked("git clean -fd"));
        assert!(blocked("git clean -fdx"));
        assert!(blocked("git clean --force"));
        assert!(!blocked("git clean --dry-run"));
    }

    #[test]
    fn blocks_recursive_rm_of_dangerous_targets_only() {
        assert!(blocked("rm -rf /"));
        assert!(blocked("rm -rf /home/dev/stuff"));
        assert!(blocked("rm -rf ~/important"));
        assert!(blocked("rm -r ../sibling"));
        assert!(!blocked("rm -rf ./build"));
        assert!(!blocked("rm -rf research/tmp/scratch"));
        assert!(!blocked("rm -f /tmp/single_file.txt"));
    }

    #[test]
    fn blocks_raw_pip_but_not_uv_or_other_modules() {
        assert!(blocked("pip install numpy"));
        assert!(blocked("python -m pip install numpy"));
        assert!(blocked("python3 -m pip install numpy"));
        assert!(!blocked("uv pip install numpy"));
        assert!(!blocked(
            "python3 -m research.tools.rotate_current_work --apply"
        ));
    }

    #[test]
    fn irreversible_finds_only_lasting_damage_wherever_it_sits() {
        for command in [
            "git push --force origin master",
            "pip install numpy && git reset --hard",
            "bash -c 'pip install x; git clean -fd'",
            "rg foo; rm -rf ~/important",
            "git reset --hard 'unterminated",
            "git push --force 'unterminated",
        ] {
            assert!(irreversible(command).is_some(), "{command}");
        }
        for command in [
            "pip install numpy",
            "python3 -m pip install numpy",
            "pip install 'unterminated",
            "rg -n foo .",
            "rm -rf ./build",
            "git push --force-with-lease",
        ] {
            assert!(irreversible(command).is_none(), "{command}");
        }
    }

    #[test]
    fn recurses_into_shell_runner_payloads() {
        assert!(blocked(r#"bash -c "git push --force""#));
        assert!(blocked("sh -c 'git reset --hard'"));
        assert!(!blocked(r#"bash -c "ls -la""#));
    }

    #[test]
    fn splits_on_shell_operators() {
        assert!(blocked("ls; git reset --hard"));
        assert!(blocked("true && rm -rf /etc"));
        assert!(blocked("echo a || git push --force origin x"));
        assert!(!blocked("ls -la && echo done"));
    }

    #[test]
    fn quoted_mentions_are_not_commands() {
        assert!(!blocked(
            r#"echo '{"tool_input":{"command":"git push --force origin master"}}' | ./hook.sh"#
        ));
        assert!(!blocked(r#"echo "git reset --hard is blocked""#));
        assert!(!blocked(r#"grep -rn "git clean -fd" docs/guide.md"#));
    }

    #[test]
    fn unparseable_command_falls_back_to_conservative_patterns() {
        assert!(blocked(r#"git push --force origin master "oops"#));
        assert!(blocked(r#"git reset --hard "oops"#));
        assert!(!blocked(r#"echo "hello"#));
    }

    #[test]
    fn blocks_git_global_flags_combined_shell_flags_and_wrappers() {
        assert!(blocked("git -C /repo push --force origin main"));
        assert!(blocked("git --no-pager reset --hard HEAD~1"));
        assert!(blocked("git -c core.sshCommand=x clean -fd"));
        assert!(!blocked("git -C /repo push --force-with-lease origin main"));
        assert!(blocked(r#"bash -lc "git push --force""#));
        assert!(blocked("sh -ec 'rm -rf /'"));
        assert!(!blocked(r#"bash -lc "ls -la""#));
        assert!(blocked("env rm -rf /"));
        assert!(blocked("env FOO=1 git push -f origin main"));
        assert!(blocked("command rm -rf /etc"));
        assert!(blocked("sudo -u root rm -rf /"));
        assert!(blocked("FOO=bar git reset --hard"));
        assert!(!blocked("env FOO=1 ls -la"));
    }
}
