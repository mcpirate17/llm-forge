//! `FORGE_MODE=warn`: turn a policy denial into advice the agent reads once.
//!
//! Only shell commands that destroy work beyond recovery still block. The
//! softened answer carries no `permissionDecision`, so the client's own
//! permission prompts keep working exactly as if Forge had no opinion.

use serde_json::{json, Value};

const PREFIX: &str = "forge warn-only: not blocked, continuing -- ";

/// Reasons say "BLOCKED", which makes an agent stop even though nothing was.
fn advice(reason: &str) -> &str {
    ["BLOCKED: ", "PRE-READ DENIED: "]
        .iter()
        .find_map(|label| reason.strip_prefix(label))
        .unwrap_or(reason)
}

/// The fixed wording before the first path, owner or detail, so one session
/// hears about each kind of problem once rather than on every edit.
fn kind(reason: &str) -> &str {
    reason.split(['\'', '"', '(']).next().unwrap_or(reason)
}

/// `first_time(kind)` says whether this session has yet to see that advice.
pub fn soften(mut answer: Value, first_time: impl Fn(&str) -> bool) -> Value {
    let Some(specific) = answer["hookSpecificOutput"].as_object_mut() else {
        return answer;
    };
    if specific.get("permissionDecision") != Some(&json!("deny")) {
        return answer;
    }
    specific.remove("permissionDecision");
    let reason = specific.remove("permissionDecisionReason");
    let mut context: Vec<String> = specific
        .get("additionalContext")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .into_iter()
        .collect();
    for part in reason
        .as_ref()
        .and_then(Value::as_str)
        .unwrap_or("a guard denied this call without giving a reason")
        .split("\n\n")
        .filter(|part| first_time(kind(part)))
    {
        context.push(format!("{PREFIX}{}", advice(part)));
    }
    if !context.is_empty() {
        specific.insert("additionalContext".into(), json!(context.join("\n\n")));
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn denied(reason: &str) -> Value {
        json!({"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny",
            "permissionDecisionReason":reason,"additionalContext":"kept"}})
    }

    #[test]
    fn a_denial_becomes_advice_without_approving_the_call() {
        let out = soften(denied("BLOCKED: one 'a'\n\nBLOCKED: two"), |_| true);
        assert_eq!(
            out,
            json!({"hookSpecificOutput":{"hookEventName":"PreToolUse","additionalContext":
                format!("kept\n\n{PREFIX}one 'a'\n\n{PREFIX}two")}})
        );
    }

    #[test]
    fn repeated_advice_is_dropped_but_other_context_stays() {
        let out = soften(denied("BLOCKED: no claim for path='b'"), |kind| {
            assert_eq!(kind, "BLOCKED: no claim for path=");
            false
        });
        assert_eq!(out["hookSpecificOutput"]["additionalContext"], "kept");
        assert!(out["hookSpecificOutput"]
            .get("permissionDecision")
            .is_none());
    }

    #[test]
    fn answers_that_are_not_denials_are_untouched() {
        for decision in ["allow", "ask"] {
            let answer = json!({"hookSpecificOutput":{"permissionDecision":decision}});
            assert_eq!(soften(answer.clone(), |_| true), answer);
        }
    }
}
