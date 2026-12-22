//! What `tools/list` tells a client about each tool's arguments.
//!
//! Every listed byte costs context in each session, so the default listing leaves
//! out bounds a model gains nothing from: "not empty", string limits of 4 KiB and
//! more, and the u64 ceiling. Validation always uses the operator's exact catalog,
//! and a call that breaks an unlisted bound is told what that bound is.
use crate::tool_schema::ValidationError;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const LARGE_STRING: u64 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listing {
    Compact,
    /// The operator's catalog, unchanged.
    Full,
}

pub struct Advertised {
    pub catalog: Value,
    /// Tool name to the bounds its listed schema leaves out.
    unlisted: BTreeMap<String, Vec<String>>,
}

impl Advertised {
    pub fn new(catalog: &Value, listing: Listing) -> Self {
        let mut catalog = catalog.clone();
        let mut unlisted = BTreeMap::new();
        if listing == Listing::Compact {
            for tool in catalog["tools"].as_array_mut().expect("compiled catalog") {
                let name = tool["name"].as_str().expect("compiled catalog").to_owned();
                // An outbound schema is pinned by the operator to match a remote tool.
                if name.starts_with("outbound_") {
                    continue;
                }
                let mut omitted = Vec::new();
                compact(&mut tool["inputSchema"], "", &mut omitted);
                if !omitted.is_empty() {
                    unlisted.insert(name, omitted);
                }
            }
        }
        Self { catalog, unlisted }
    }

    /// The bounds to add to a rejected call's error, when one of them may be why.
    pub fn explain(&self, tool: &str, error: &anyhow::Error) -> Option<String> {
        let code = error.downcast_ref::<ValidationError>()?.code;
        if !matches!(code, "string_length" | "number_range") {
            return None;
        }
        let bounds = self.unlisted.get(tool)?;
        Some(format!(
            "limits not shown in the listed schema: {}",
            bounds.join(", ")
        ))
    }
}

/// Follows only `properties` and `items`, so an argument that happens to be named
/// `maxLength` is kept.
fn compact(schema: &mut Value, path: &str, omitted: &mut Vec<String>) {
    let Some(node) = schema.as_object_mut() else {
        return;
    };
    drop_bound(node, "minLength", path, omitted, |bound| bound <= 1);
    drop_bound(node, "maxLength", path, omitted, |bound| {
        bound >= LARGE_STRING
    });
    drop_bound(node, "maximum", path, omitted, |bound| bound == u64::MAX);
    if let Some(properties) = node.get_mut("properties").and_then(Value::as_object_mut) {
        for (name, property) in properties {
            let path = if path.is_empty() {
                name.clone()
            } else {
                format!("{path}.{name}")
            };
            compact(property, &path, omitted);
        }
    }
    if let Some(items) = node.get_mut("items") {
        compact(items, &format!("{path}[]"), omitted);
    }
}

fn drop_bound(
    node: &mut Map<String, Value>,
    key: &str,
    path: &str,
    omitted: &mut Vec<String>,
    unneeded: impl Fn(u64) -> bool,
) {
    let Some(bound) = node.get(key).and_then(Value::as_u64) else {
        return;
    };
    if unneeded(bound) {
        node.remove(key);
        // A zero minimum length forbids nothing, so there is nothing to explain.
        if bound > 0 {
            omitted.push(format!("{path} {key} {bound}"));
        }
    }
}
