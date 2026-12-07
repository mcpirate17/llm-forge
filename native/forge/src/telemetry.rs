//! Best-effort delegation telemetry: one JSON line per `forge hook` call,
//! written through `context_telemetry`'s serialized, `0o600`, rotating store.

use serde::Serialize;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::civil::civil_from_days;

#[derive(Serialize)]
struct DelegationEvent<'a> {
    timestamp: String,
    event: &'static str,
    hook_event: &'a str,
    tool: &'a str,
    elapsed_ms: f64,
    delegated: bool,
    ts: String,
}

/// Appends one JSON line recording that `event` was answered fully natively
/// -- forge never started Python for this call at all -- so telemetry can
/// distinguish "delegated" and "fully native" calls and feed `HookTiming`
/// latency aggregations without breaking `context_telemetry`'s file permissions.
pub fn record_native(event: &str, elapsed_ms: f64) {
    record(event, elapsed_ms, false);
}

fn record(event: &str, elapsed_ms: f64, delegated: bool) {
    let path = match crate::context_telemetry::telemetry_path() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("forge: telemetry storage unavailable: {error}");
            return;
        }
    };
    let stamp = iso8601_utc_millis(SystemTime::now());
    let record = DelegationEvent {
        timestamp: stamp.clone(),
        event: "HookTiming",
        hook_event: event,
        tool: event,
        elapsed_ms,
        delegated,
        ts: stamp,
    };
    if let Err(err) = append_line(&path, &record) {
        eprintln!("forge: context telemetry unavailable: {err}");
    }
}

fn append_line(path: &Path, record: &DelegationEvent) -> std::io::Result<()> {
    let mut line = serde_json::to_string(record).expect("DelegationEvent always serializes");
    line.push('\n');
    crate::context_telemetry::record_encoded_result(path, line.as_bytes())
}

/// UTC timestamp with millisecond precision, formatted like Python's
/// `datetime.now(UTC).isoformat(timespec="milliseconds")`
/// (e.g. `2026-09-12T14:23:01.123+00:00`). See `civil.rs` for the calendar
/// arithmetic (shared with `crg_gate.rs`'s claim-expiry math) instead of a
/// `chrono` dependency for one timestamp format.
fn iso8601_utc_millis(now: SystemTime) -> String {
    let dur = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let millis_total = dur.as_millis() as i64;
    let secs = millis_total.div_euclid(1000);
    let millis = millis_total.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let h = secs_of_day / 3600;
    let min = (secs_of_day % 3600) / 60;
    let s = secs_of_day % 60;
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}.{millis:03}+00:00")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_with_millisecond_precision_and_utc_offset() {
        let ts = UNIX_EPOCH + std::time::Duration::from_millis(1_789_222_981_123);
        let formatted = iso8601_utc_millis(ts);
        assert!(formatted.ends_with(".123+00:00"), "{formatted}");
        assert_eq!(formatted.len(), "2026-09-12T14:23:01.123+00:00".len());
    }

    #[cfg(unix)]
    #[test]
    fn append_line_creates_private_log_compatible_with_context_telemetry() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("forge-telemetry-priv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("events.jsonl");
        let stamp = iso8601_utc_millis(SystemTime::now());
        let event = DelegationEvent {
            timestamp: stamp.clone(),
            event: "HookTiming",
            hook_event: "PreToolUse",
            tool: "PreToolUse",
            elapsed_ms: 1.5,
            delegated: false,
            ts: stamp,
        };
        append_line(&path, &event).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // Subsequent writes via context_telemetry must succeed without lockout.
        crate::context_telemetry::record_encoded_result(&path, b"{\"event\":\"PostToolUse\"}\n")
            .unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        let first: serde_json::Value = serde_json::from_str(raw.lines().next().unwrap()).unwrap();
        assert_eq!(first["event"], "HookTiming");
        assert_eq!(first["hook_event"], "PreToolUse");
        assert_eq!(first["tool"], "PreToolUse");
        assert_eq!(first["delegated"], false);
        assert!(first["timestamp"].as_str().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
