//! Native PostToolUse output bounding for Bash, Read, Grep and MCP.
//!
//! The handlers share one contract: a `tool_response` field over a byte
//! cap is rewritten to head + an elision marker + tail, and the elided middle
//! either names a spill file (Bash `stdout`/`stderr`/`output`, Grep strings,
//! MCP text blocks) or a `Read(offset=..., limit=...)` resume point (Read's
//! `file.content`, never spilled -- the file is already on disk). This module
//! is that one bounding core; `handlers::PostBashQuiet` and
//! `handlers::PostToolQuiet` each wire it to their own response shape and
//! byte cap.
//!
//! Historical compatibility (including the spill filename, which
//! embeds a caller-supplied timestamp) is pinned by
//! `native/forge/tests/tool_quiet_parity.rs` against the frozen fixtures
//! under `native/forge/tests/fixtures/`. Native hook ingress requires valid
//! UTF-8 JSON and rejects lone surrogate escapes before dispatch.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const HEAD_LINES: usize = 60;
pub const TAIL_LINES: usize = 30;
pub const BASH_QUIET_LIMIT_DEFAULT: usize = 8000;
pub const TOOL_OUTPUT_QUIET_DEFAULT: usize = 16000;
const TEXT_FIELDS: [&str; 3] = ["stdout", "stderr", "output"];
const DEFAULT_OUTPUT_FIELD: &str = "updatedToolOutput";

/// Everything the bounding core needs beyond the bytes and the cap: where a
/// spilled file is written, what a spill path is displayed relative to, the
/// timestamp embedded in a spill filename, and which envelope key a rewrite
/// lands under (Claude Code's `updatedToolOutput` vs. Codex's
/// `updatedMCPToolOutput`, `_bash_quiet.OUTPUT_FIELD`'s job).
pub struct QuietConfig<'a> {
    pub save_dir: &'a Path,
    pub repo_root: &'a Path,
    pub now_stamp: &'a str,
    pub output_field: &'a str,
}

impl<'a> QuietConfig<'a> {
    pub fn output_field_or_default(&self) -> &str {
        if self.output_field.is_empty() {
            DEFAULT_OUTPUT_FIELD
        } else {
            self.output_field
        }
    }
}

/// `bytes.splitlines(keepends=True)` for exactly the boundary bytes CPython
/// recognizes on a `bytes` object: `\n`, `\r`, `\r\n`, `\v`, `\f`, `\x1c`,
/// `\x1d`, `\x1e`. Unlike `str.splitlines`, `\x85` and the Unicode line
/// separators are NOT boundaries here -- those only apply to decoded text,
/// and `_bash_quiet.split_head_tail` always operates on encoded bytes.
fn splitlines_keepends(data: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let n = data.len();
    while i < n {
        match data[i] {
            0x0A | 0x0B | 0x0C | 0x1C | 0x1D | 0x1E => {
                lines.push(&data[start..=i]);
                i += 1;
                start = i;
            }
            0x0D => {
                if i + 1 < n && data[i + 1] == 0x0A {
                    lines.push(&data[start..=i + 1]);
                    i += 2;
                } else {
                    lines.push(&data[start..=i]);
                    i += 1;
                }
                start = i;
            }
            _ => i += 1,
        }
    }
    if start < n {
        lines.push(&data[start..n]);
    }
    lines
}

/// Bytes kept free for the elision marker when whole lines are kept.
const MARKER_ROOM: usize = 512;

fn is_char_start(byte: u8) -> bool {
    byte & 0xC0 != 0x80
}

/// The first `len` bytes at most, never ending inside a UTF-8 character.
fn head_bytes(data: &[u8], len: usize) -> &[u8] {
    if len >= data.len() {
        return data;
    }
    let end = (0..=len).rev().find(|&i| is_char_start(data[i]));
    &data[..end.unwrap_or(0)]
}

/// The last `len` bytes at most, never starting inside a UTF-8 character.
fn tail_bytes(data: &[u8], len: usize) -> &[u8] {
    let from = data.len().saturating_sub(len);
    let start = (from..data.len()).find(|&i| is_char_start(data[i]));
    &data[start.unwrap_or(data.len())..]
}

/// Keeps the first `HEAD_LINES` and last `TAIL_LINES` whole lines when they
/// fit in `limit_bytes` with room for the marker. Otherwise keeps half the
/// limit from the start and a quarter from the end, cut between characters.
/// Returns `(head, tail, elided_bytes, elided_lines)`; `elided_lines` is 0 for
/// a byte cut.
pub fn split_head_tail(data: &[u8], limit_bytes: usize) -> (Vec<u8>, Vec<u8>, usize, usize) {
    let lines = splitlines_keepends(data);
    if lines.len() > HEAD_LINES + TAIL_LINES {
        let head = lines[..HEAD_LINES].concat();
        let tail = lines[lines.len() - TAIL_LINES..].concat();
        let kept = head.len() + tail.len();
        if kept + MARKER_ROOM <= limit_bytes {
            let elided_lines = lines.len() - HEAD_LINES - TAIL_LINES;
            return (head, tail, data.len() - kept, elided_lines);
        }
    }
    let head = head_bytes(data, limit_bytes / 2);
    let tail = tail_bytes(&data[head.len()..], limit_bytes / 4);
    let elided = data.len() - head.len() - tail.len();
    (head.to_vec(), tail.to_vec(), elided, 0)
}

/// `f"{n:,}"`: thousands-grouped decimal, the only numeric format
/// `_bash_quiet`'s markers use.
fn comma(n: usize) -> String {
    let digits = n.to_string();
    let bytes = digits.as_bytes();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*b as char);
    }
    out
}

/// `_bash_quiet._save`: writes `data` under `save_dir` as
/// `{now_stamp}-{sha256(data)[:10]}.txt`, creating `save_dir` with `0o700`,
/// rejecting symlinks or foreign ownership on Unix, and writing files `0o600`
/// with `O_NOFOLLOW`.
fn save(data: &[u8], save_dir: &Path, now_stamp: &str) -> std::io::Result<PathBuf> {
    ensure_private_dir(save_dir)?;
    let digest = Sha256::digest(data);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let path = save_dir.join(format!("{now_stamp}-{}.txt", &hex[..10]));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options.open(&path)?;
    file.write_all(data)?;
    Ok(path)
}

fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700).recursive(true);
        builder.create(dir)?;
        let meta = std::fs::symlink_metadata(dir)?;
        if !meta.file_type().is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "spill directory is not a real directory",
            ));
        }
        let euid = unsafe { libc::geteuid() };
        if meta.uid() != euid {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "spill directory is not owned by current user",
            ));
        }
        if meta.mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

/// `saved.relative_to(REPO_ROOT) if saved.is_relative_to(REPO_ROOT) else saved`,
/// rendered as `_bash_quiet` renders a `Path` -- POSIX `/` separators.
fn where_display(saved: &Path, repo_root: &Path) -> String {
    let shown = saved.strip_prefix(repo_root).unwrap_or(saved);
    shown.to_string_lossy().replace('\\', "/")
}

/// `_bash_quiet.bound`: unchanged when `data` fits in `limit_bytes`; else
/// head + marker + tail, having spilled the full `data` to `cfg.save_dir`.
/// Never panics if the spill write fails (reports the error in the marker).
pub fn bound(data: &[u8], limit_bytes: usize, cfg: &QuietConfig) -> Vec<u8> {
    if data.len() <= limit_bytes {
        return data.to_vec();
    }
    let spill_note = match save(data, cfg.save_dir, cfg.now_stamp) {
        Ok(saved) => format!("full output: {}", where_display(&saved, cfg.repo_root)),
        Err(err) => {
            eprintln!(
                "tool_quiet: failed to write spill file in {}: {err}",
                cfg.save_dir.display()
            );
            format!("spill unavailable: {err}")
        }
    };
    let (head, tail, elided_bytes, elided_lines) = split_head_tail(data, limit_bytes);
    let marker = if elided_lines == 0 {
        format!(
            "\n... [elided {} bytes; {spill_note}] ...\n",
            comma(elided_bytes)
        )
    } else {
        format!(
            "... [elided {} lines / {} KB; {spill_note}] ...\n",
            comma(elided_lines),
            data.len() / 1024
        )
    };
    let mut out = head;
    out.extend_from_slice(marker.as_bytes());
    out.extend_from_slice(&tail);
    out
}

fn utf8_lossy(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `_bash_quiet.bound_response`: bounds a Bash tool response, a plain string
/// or a dict with `stdout`/`stderr`/`output` text fields. `None` means
/// nothing exceeded `limit_bytes` -- no rewrite. A limit of 0 turns bounding off.
pub fn bound_bash_response(
    response: &Value,
    limit_bytes: usize,
    cfg: &QuietConfig,
) -> Option<Value> {
    if limit_bytes == 0 {
        return None;
    }
    match response {
        Value::String(s) => {
            let data = s.as_bytes();
            if data.len() <= limit_bytes {
                return None;
            }
            Some(Value::String(utf8_lossy(bound(data, limit_bytes, cfg))))
        }
        Value::Object(map) => {
            let mut updated = map.clone();
            let mut changed = false;
            for key in TEXT_FIELDS {
                if let Some(Value::String(s)) = map.get(key) {
                    if s.len() > limit_bytes {
                        updated.insert(
                            key.to_string(),
                            Value::String(utf8_lossy(bound(s.as_bytes(), limit_bytes, cfg))),
                        );
                        changed = true;
                    }
                }
            }
            if changed {
                Some(Value::Object(updated))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// `post_tool_quiet._bounded_with_spill`: the Bash treatment applied to a
/// Grep string or one MCP text block -- head + marker naming the spill path
/// + tail.
fn bounded_with_spill(text: &str, cap: usize, cfg: &QuietConfig) -> String {
    utf8_lossy(bound(text.as_bytes(), cap, cfg))
}

/// Bounds `file.content` of a Read that began at `start_line`: whole lines from
/// the start, then where to resume. Nothing after the cut is kept, because Claude
/// Code numbers the lines it is given in order. A first line longer than the limit
/// is cut between characters.
fn bounded_read(content: &str, cap: usize, start_line: usize) -> String {
    let data = content.as_bytes();
    let fits = head_bytes(data, cap.saturating_sub(MARKER_ROOM));
    let whole_lines = fits.iter().rposition(|&b| b == b'\n').map(|i| &fits[..=i]);
    let kept = whole_lines.unwrap_or(fits);
    let next = start_line + kept.iter().filter(|&&b| b == b'\n').count();
    let elided = comma(data.len() - kept.len());
    let marker = match whole_lines {
        Some(_) => format!(
            "... [{elided} bytes from line {next} on not shown; continue with Read(offset={next})] ...\n"
        ),
        None => format!(
            "\n... [{elided} bytes not shown: line {next} is longer than the limit; the next line is Read(offset={})] ...\n",
            next + 1
        ),
    };
    utf8_lossy([kept, marker.as_bytes()].concat())
}

/// Outcome of bounding a Read/Grep/MCP `tool_response`, mirroring
/// `post_tool_quiet.bound_response`'s three-way return: no rewrite needed,
/// a rewritten value, or a shape the hook does not recognize (which still
/// passes through unbounded, but warns).
pub enum ToolOutcome {
    NoChange,
    Updated(Value),
    Unrecognized(&'static str),
}

fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                "int"
            } else {
                "float"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// `post_tool_quiet.bound_response`. `cap <= 0` (the `TOOL_OUTPUT_QUIET_BYTES=0`
/// escape hatch) always returns `NoChange` before inspecting the shape at all.
pub fn bound_tool_response(
    response: &Value,
    cap: usize,
    cap_disabled: bool,
    cfg: &QuietConfig,
) -> ToolOutcome {
    if cap_disabled {
        return ToolOutcome::NoChange;
    }
    match response {
        Value::String(s) => {
            if s.len() <= cap {
                ToolOutcome::NoChange
            } else {
                ToolOutcome::Updated(Value::String(bounded_with_spill(s, cap, cfg)))
            }
        }
        Value::Object(map) => bound_tool_object(map, cap, cfg),
        Value::Array(items) => bound_tool_blocks(items, cap, cfg),
        other => ToolOutcome::Unrecognized(json_type_name(other)),
    }
}

fn bound_tool_object(map: &Map<String, Value>, cap: usize, cfg: &QuietConfig) -> ToolOutcome {
    if let Some(Value::Object(file_field)) = map.get("file") {
        if let Some(Value::String(content)) = file_field.get("content") {
            let type_ok = matches!(map.get("type"), None | Some(Value::Null))
                || map.get("type") == Some(&Value::String("text".to_string()));
            if !type_ok {
                return ToolOutcome::Unrecognized(json_type_name(
                    map.get("type").unwrap_or(&Value::Null),
                ));
            }
            if content.len() <= cap {
                return ToolOutcome::NoChange;
            }
            let start_line = file_field.get("startLine").and_then(Value::as_u64);
            let start_line = start_line.map_or(1, |n| n as usize);
            let mut new_file = file_field.clone();
            new_file.insert(
                "content".to_string(),
                Value::String(bounded_read(content, cap, start_line)),
            );
            let mut new_map = map.clone();
            new_map.insert("file".to_string(), Value::Object(new_file));
            return ToolOutcome::Updated(Value::Object(new_map));
        }
    }
    // Grep answers with `content`, or with only `filenames` when it lists files.
    for key in ["text", "content"] {
        if let Some(Value::String(text)) = map.get(key) {
            if text.len() <= cap {
                return ToolOutcome::NoChange;
            }
            let mut new_map = map.clone();
            let bounded = bounded_with_spill(text, cap, cfg);
            new_map.insert(key.to_string(), Value::String(bounded));
            return ToolOutcome::Updated(Value::Object(new_map));
        }
    }
    if map.contains_key("filenames") {
        return ToolOutcome::NoChange;
    }
    ToolOutcome::Unrecognized("dict")
}

fn bound_tool_blocks(items: &[Value], cap: usize, cfg: &QuietConfig) -> ToolOutcome {
    for item in items {
        let ok =
            matches!(item, Value::Object(o) if matches!(o.get("text"), Some(Value::String(_))));
        if !ok {
            return ToolOutcome::Unrecognized("list");
        }
    }
    let mut changed = false;
    let mut updated = Vec::with_capacity(items.len());
    for item in items {
        let Value::Object(block) = item else {
            unreachable!("validated above")
        };
        let Some(Value::String(text)) = block.get("text") else {
            unreachable!("validated above")
        };
        if text.len() > cap {
            let mut new_block = block.clone();
            new_block.insert(
                "text".to_string(),
                Value::String(bounded_with_spill(text, cap, cfg)),
            );
            updated.push(Value::Object(new_block));
            changed = true;
        } else {
            updated.push(item.clone());
        }
    }
    if changed {
        ToolOutcome::Updated(Value::Array(updated))
    } else {
        ToolOutcome::NoChange
    }
}

/// `_bash_quiet.rewrite_envelope`: the shared `PostToolUse` envelope both
/// quiet hooks return. `payload` must be a JSON object with a
/// `tool_response` field; anything else yields the bare envelope, no rewrite.
pub fn rewrite_envelope_bash(payload: &Value, limit_bytes: usize, cfg: &QuietConfig) -> Value {
    let mut out = base_envelope();
    let Value::Object(payload_map) = payload else {
        return out;
    };
    let Some(response) = payload_map.get("tool_response") else {
        return out;
    };
    if let Some(updated) = bound_bash_response(response, limit_bytes, cfg) {
        insert_output(&mut out, cfg, updated);
    }
    out
}

/// The `post_tool_quiet` twin of `rewrite_envelope_bash`. Returns the
/// envelope and, when the response shape was not recognized, the Python type
/// name a caller should warn about (matching
/// `post_tool_quiet._warn_unrecognized`'s stderr message).
pub fn rewrite_envelope_tool(
    payload: &Value,
    cap: usize,
    cap_disabled: bool,
    cfg: &QuietConfig,
) -> (Value, Option<&'static str>) {
    let mut out = base_envelope();
    let Value::Object(payload_map) = payload else {
        return (out, None);
    };
    let Some(response) = payload_map.get("tool_response") else {
        return (out, None);
    };
    match bound_tool_response(response, cap, cap_disabled, cfg) {
        ToolOutcome::NoChange => (out, None),
        ToolOutcome::Updated(value) => {
            insert_output(&mut out, cfg, value);
            (out, None)
        }
        ToolOutcome::Unrecognized(kind) => (out, Some(kind)),
    }
}

fn base_envelope() -> Value {
    serde_json::json!({"hookSpecificOutput": {"hookEventName": "PostToolUse"}})
}

fn insert_output(envelope: &mut Value, cfg: &QuietConfig, value: Value) {
    if let Value::Object(inner) = envelope
        .get_mut("hookSpecificOutput")
        .expect("base envelope")
    {
        inner.insert(cfg.output_field_or_default().to_string(), value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A private scratch dir, removed on drop -- avoids pulling in a
    /// `tempfile` dev-dependency for a handful of unit tests.
    struct ScratchDir(PathBuf);

    impl ScratchDir {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("forge-tool-quiet-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            ScratchDir(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tempdir() -> ScratchDir {
        ScratchDir::new()
    }

    fn cfg<'a>(dir: &'a Path, root: &'a Path) -> QuietConfig<'a> {
        QuietConfig {
            save_dir: dir,
            repo_root: root,
            now_stamp: "20260101T000000",
            output_field: "updatedToolOutput",
        }
    }

    #[test]
    fn small_bash_output_passes_through_unbounded() {
        let dir = tempdir();
        let c = cfg(dir.path(), dir.path());
        let payload =
            serde_json::json!({"tool_response": {"stdout": "hi", "stderr": "", "output": null}});
        let out = rewrite_envelope_bash(&payload, 8000, &c);
        assert_eq!(
            out,
            serde_json::json!({"hookSpecificOutput": {"hookEventName": "PostToolUse"}})
        );
    }

    #[test]
    fn oversized_bash_stdout_spills_and_points_at_it() {
        let dir = tempdir();
        let c = cfg(dir.path(), dir.path());
        let big = "x".repeat(20_000);
        let payload = serde_json::json!({"tool_response": {"stdout": big.clone()}});
        let out = rewrite_envelope_bash(&payload, 8000, &c);
        let rewritten = out["hookSpecificOutput"]["updatedToolOutput"]["stdout"]
            .as_str()
            .unwrap();
        assert!(rewritten.contains("full output: "));
        let spilled: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(spilled.len(), 1);
        let spilled_path = spilled[0].as_ref().unwrap().path();
        assert_eq!(std::fs::read_to_string(spilled_path).unwrap(), big);
    }

    #[test]
    fn cap_zero_disables_bounding() {
        let dir = tempdir();
        let c = cfg(dir.path(), dir.path());
        let payload = serde_json::json!({"tool_response": "x".repeat(20_000)});
        let (out, warned) = rewrite_envelope_tool(&payload, 0, true, &c);
        assert!(warned.is_none());
        assert_eq!(
            out,
            serde_json::json!({"hookSpecificOutput": {"hookEventName": "PostToolUse"}})
        );
    }

    #[test]
    fn malformed_shape_is_reported_and_passed_through() {
        let dir = tempdir();
        let c = cfg(dir.path(), dir.path());
        let payload = serde_json::json!({"tool_response": 5});
        let (out, warned) = rewrite_envelope_tool(&payload, 16000, false, &c);
        assert_eq!(warned, Some("int"));
        assert_eq!(
            out,
            serde_json::json!({"hookSpecificOutput": {"hookEventName": "PostToolUse"}})
        );
    }

    #[test]
    fn read_content_bounded_names_a_resume_offset() {
        let dir = tempdir();
        let c = cfg(dir.path(), dir.path());
        let lines: String = (0..300).map(|i| format!("line {i}\n")).collect();
        let payload =
            serde_json::json!({"tool_response": {"type": "text", "file": {"content": lines}}});
        let (out, warned) = rewrite_envelope_tool(&payload, 100, false, &c);
        assert!(warned.is_none());
        let content = out["hookSpecificOutput"]["updatedToolOutput"]["file"]["content"]
            .as_str()
            .unwrap();
        assert!(content.contains("Read(offset="));
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
    }

    #[test]
    fn many_long_lines_stay_within_the_limit() {
        let dir = tempdir();
        let c = cfg(dir.path(), dir.path());
        let data = format!("{}\n", "x".repeat(2_000)).repeat(100);
        let out = bound(data.as_bytes(), 8000, &c);
        assert!(out.len() <= 8000, "{} bytes", out.len());
        let (head, tail, elided, _) = split_head_tail(data.as_bytes(), 8000);
        assert_eq!((head.len(), tail.len()), (4000, 2000));
        assert_eq!(elided, data.len() - 6000);
    }

    #[test]
    fn many_short_lines_keep_whole_lines() {
        let data: String = (0..5_000).map(|i| format!("line {i}\n")).collect();
        let (head, tail, _, elided_lines) = split_head_tail(data.as_bytes(), 8000);
        assert_eq!(elided_lines, 4_910);
        assert!(head.ends_with(b"line 59\n"));
        assert!(tail.starts_with(b"line 4970\n"));
    }

    #[test]
    fn byte_cuts_fall_between_characters() {
        for pad in 0..4 {
            let data = format!("{}{}", "a".repeat(pad), "\u{1F600}".repeat(1_000));
            for limit in 0..40 {
                let (head, tail, elided, _) = split_head_tail(data.as_bytes(), limit);
                assert!(
                    std::str::from_utf8(&head).is_ok(),
                    "pad {pad} limit {limit}"
                );
                assert!(
                    std::str::from_utf8(&tail).is_ok(),
                    "pad {pad} limit {limit}"
                );
                assert!(head.len() <= limit / 2 && tail.len() <= limit / 4);
                assert_eq!(head.len() + tail.len() + elided, data.len());
            }
        }
    }

    #[test]
    fn comma_formats_thousands() {
        assert_eq!(comma(0), "0");
        assert_eq!(comma(999), "999");
        assert_eq!(comma(1000), "1,000");
        assert_eq!(comma(1_234_567), "1,234,567");
    }

    #[test]
    fn unwritable_spill_dir_degrades_without_panicking() {
        let dir = tempdir();
        let blocked = dir.path().join("not-a-dir");
        std::fs::write(&blocked, b"file").unwrap();
        let c = cfg(&blocked, dir.path());
        let out = bound(&vec![b'x'; 20_000], 8000, &c);
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("spill unavailable:"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn spilled_file_is_owner_only_and_rejects_symlink_dir() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir();
        let save_dir = dir.path().join("private-spills");
        let c = cfg(&save_dir, dir.path());
        let _ = bound(&vec![b'a'; 10_000], 4000, &c);
        assert_eq!(
            std::fs::symlink_metadata(&save_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        let spilled = std::fs::read_dir(&save_dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(
            std::fs::symlink_metadata(&spilled)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        let link = dir.path().join("link-dir");
        std::os::unix::fs::symlink(&save_dir, &link).unwrap();
        let err = save(b"secret", &link, "20260101T000000").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }
}
