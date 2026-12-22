//! Decode a successful command's stdout, failing with its stderr otherwise.
use serde_json::Value;
use std::process::Output;

pub fn parsed(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
