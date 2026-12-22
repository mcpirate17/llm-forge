use super::*;
use std::collections::BTreeMap;

fn protocol() -> Protocol {
    Protocol::new(
        &json!({"tools":[{"name":"echo","inputSchema":{"type":"object","additionalProperties":false,
        "properties":{"text":{"type":"string"}},"required":["text"]}}]}),
        Listing::Compact,
    )
    .unwrap()
}
fn modern(method: &str) -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":method,"params":{"_meta":{
        "io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}})
}
fn reply(protocol: &mut Protocol, input: Value) -> Value {
    match protocol.prepare(&serde_json::to_vec(&input).unwrap(), &BTreeMap::new()) {
        Action::Reply(value) => value,
        _ => panic!("expected immediate response"),
    }
}

#[test]
fn modern_discovery_requires_per_request_metadata_and_private_cache_scope() {
    let mut protocol = protocol();
    let discovery = reply(&mut protocol, modern("server/discover"));
    assert_eq!(discovery["result"]["resultType"], "complete");
    assert_eq!(discovery["result"]["cacheScope"], "private");
    let mut bad = modern("tools/list");
    bad["params"]["_meta"][META_VERSION] = json!("1900-01-01");
    let response = reply(&mut protocol, bad);
    assert_eq!(response["error"]["code"], -32022);
    assert_eq!(response["error"]["data"]["requested"], "1900-01-01");
    let mut missing = modern("tools/list");
    missing["params"]["_meta"]
        .as_object_mut()
        .unwrap()
        .remove(META_CAPABILITIES);
    assert_eq!(reply(&mut protocol, missing)["error"]["code"], -32602);
    assert_eq!(
        reply(
            &mut protocol,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})
        )["error"]["code"],
        -32602
    );
}

#[test]
fn legacy_handshakes_and_modern_requests_can_share_a_process() {
    for version in LEGACY {
        let mut protocol = protocol();
        let result = reply(
            &mut protocol,
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":version,"capabilities":{},"clientInfo":{"name":"test","version":"1"}}}),
        );
        assert_eq!(result["result"]["protocolVersion"], *version);
        assert_eq!(
            reply(
                &mut protocol,
                json!({"jsonrpc":"2.0","id":2,"method":"ping"})
            )["result"],
            json!({})
        );
        assert!(matches!(
            protocol.prepare(
                br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                &BTreeMap::new()
            ),
            Action::Ignore
        ));
        assert!(reply(
            &mut protocol,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/list"})
        )["result"]["tools"]
            .is_array());
        assert_eq!(
            reply(&mut protocol, modern("tools/list"))["result"]["resultType"],
            "complete"
        );
    }
}

#[test]
fn annotations_survive_discovery_without_expanding_call_authority() {
    let catalog = json!({"tools":[{"name":"echo",
        "annotations":{"readOnlyHint":true,"destructiveHint":false,
            "openWorldHint":false,"idempotentHint":true},
        "inputSchema":{"type":"object","additionalProperties":false,
            "properties":{"text":{"type":"string"}},"required":["text"]}}]});
    for version in LEGACY.iter().copied().map(Some).chain([None]) {
        let mut protocol = Protocol::new(&catalog, Listing::Compact).unwrap();
        if let Some(version) = version {
            let initialized = reply(
                &mut protocol,
                json!({"jsonrpc":"2.0","id":0,
                "method":"initialize","params":{"protocolVersion":version,
                    "capabilities":{},"clientInfo":{"name":"test","version":"1"}}}),
            );
            assert_eq!(initialized["result"]["protocolVersion"], version);
            assert!(matches!(
                protocol.prepare(
                    br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                    &BTreeMap::new()
                ),
                Action::Ignore
            ));
        }
        let request = |method| {
            if version.is_some() {
                json!({"jsonrpc":"2.0","id":1,"method":method})
            } else {
                modern(method)
            }
        };
        let listed = reply(&mut protocol, request("tools/list"));
        assert_eq!(listed["result"]["tools"], catalog["tools"]);
        let mut call = request("tools/call");
        call["params"]["name"] = json!("unregistered");
        call["params"]["arguments"] = json!({"text":"test"});
        assert_eq!(reply(&mut protocol, call.clone())["error"]["code"], -32602);
        call["params"]["name"] = json!("echo");
        call["params"]["arguments"]["unregistered"] = json!(true);
        assert_eq!(reply(&mut protocol, call)["result"]["isError"], true);
    }
}

#[test]
fn raw_duplicate_arguments_invalid_ids_and_concurrent_id_reuse_fail_closed() {
    let mut protocol = protocol();
    let raw=br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"echo","arguments":{"text":"first","text":"second"},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}"#;
    let Action::Reply(result) = protocol.prepare(raw, &BTreeMap::new()) else {
        panic!("duplicate arguments escaped")
    };
    assert_eq!(result["result"]["isError"], true);
    for id in [Value::Null, json!(1.5), json!({}), json!([])] {
        let mut request = modern("ping");
        request["id"] = id;
        assert_eq!(reply(&mut protocol, request)["error"]["code"], -32600);
    }
    let pending = BTreeMap::from([("1".into(), false)]);
    let Action::Reply(result) =
        protocol.prepare(&serde_json::to_vec(&modern("ping")).unwrap(), &pending)
    else {
        panic!("duplicate RPC id escaped")
    };
    assert_eq!(result["error"]["code"], -32600);
}

#[test]
fn valid_arguments_survive_forwarding_and_tool_errors_are_visible() {
    let mut protocol = protocol();
    let mut request = modern("tools/call");
    request["params"]["name"] = json!("echo");
    request["params"]["arguments"] = json!({"text":"λ"});
    let Action::Forward { id, era, bytes, .. } =
        protocol.prepare(&serde_json::to_vec(&request).unwrap(), &BTreeMap::new())
    else {
        panic!("call not forwarded")
    };
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["call"]["arguments"]["text"],
        "λ"
    );
    let result = tool_result(id, era, Err("native failure".into()));
    assert_eq!(result["result"]["isError"], true);
    request["params"]["name"] = json!("unknown");
    assert_eq!(reply(&mut protocol, request)["error"]["code"], -32602);
}

#[test]
fn explicit_null_arguments_cannot_become_an_empty_tool_object() {
    let mut protocol=Protocol::new(&json!({"tools":[{"name":"noop","inputSchema":{"type":"object","additionalProperties":false}}]}),Listing::Compact).unwrap();
    let mut request = modern("tools/call");
    request["params"]["name"] = json!("noop");
    request["params"]["arguments"] = Value::Null;
    assert_eq!(reply(&mut protocol, request)["result"]["isError"], true);
}

fn bounded_catalog() -> Value {
    json!({"tools":[{"name":"save","inputSchema":{"type":"object","additionalProperties":false,
        "required":["path"],"properties":{
            "path":{"type":"string","minLength":1,"maxLength":4096},
            "maxLength":{"type":"string","minLength":64,"maxLength":64},
            "rows":{"type":"array","maxItems":2,"items":{"type":"string","minLength":0,"maxLength":8192}},
            "cursor":{"type":"integer","minimum":0,"maximum":u64::MAX},
            "limit":{"type":"integer","minimum":1,"maximum":100}}}},
        {"name":"outbound_save","inputSchema":{"type":"object","additionalProperties":false,
            "properties":{"path":{"type":"string","minLength":1,"maxLength":4096}}}}]})
}

fn call_reply(protocol: &mut Protocol, arguments: Value) -> Value {
    let mut request = modern("tools/call");
    request["params"]["name"] = json!("save");
    request["params"]["arguments"] = arguments;
    reply(protocol, request)
}

#[test]
fn the_default_listing_leaves_out_only_bounds_a_model_does_not_need() {
    let catalog = bounded_catalog();
    let mut full = Protocol::new(&catalog, Listing::Full).unwrap();
    assert_eq!(
        reply(&mut full, modern("tools/list"))["result"]["tools"],
        catalog["tools"]
    );
    let mut compact = Protocol::new(&catalog, Listing::Compact).unwrap();
    let listed = reply(&mut compact, modern("tools/list"));
    let schema = &listed["result"]["tools"][0]["inputSchema"];
    assert_eq!(
        *schema,
        json!({"type":"object","additionalProperties":false,"required":["path"],"properties":{
            "path":{"type":"string"},
            "maxLength":{"type":"string","minLength":64,"maxLength":64},
            "rows":{"type":"array","maxItems":2,"items":{"type":"string"}},
            "cursor":{"type":"integer","minimum":0},
            "limit":{"type":"integer","minimum":1,"maximum":100}}})
    );
    assert_eq!(listed["result"]["tools"][1], catalog["tools"][1]);
}

#[test]
fn an_unlisted_bound_is_still_enforced_and_the_error_names_it() {
    let too_long = json!({"path":"x".repeat(4097)});
    let mut full = Protocol::new(&bounded_catalog(), Listing::Full).unwrap();
    let mut compact = Protocol::new(&bounded_catalog(), Listing::Compact).unwrap();
    for arguments in [too_long.clone(), json!({"path":""})] {
        let plain = call_reply(&mut full, arguments.clone());
        assert_eq!(plain["result"]["isError"], true);
        let explained = call_reply(&mut compact, arguments);
        assert_eq!(explained["result"]["isError"], true);
        let text = explained["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with(plain["result"]["content"][0]["text"].as_str().unwrap()));
        for bound in [
            "path minLength 1",
            "path maxLength 4096",
            "rows[] maxLength 8192",
            "cursor maximum 18446744073709551615",
        ] {
            assert!(text.contains(bound), "{bound} missing from {text}");
        }
    }
    // Listed bounds and other mistakes keep their short errors.
    let missing = call_reply(&mut compact, json!({}));
    assert_eq!(missing["result"]["isError"], true);
    assert!(!missing.to_string().contains("limits not shown"));
}

#[test]
fn both_listings_forward_the_same_bytes() {
    let mut request = modern("tools/call");
    request["params"]["name"] = json!("save");
    request["params"]["arguments"] = json!({"path":"a.rs","cursor":u64::MAX,"limit":100});
    let input = serde_json::to_vec(&request).unwrap();
    let forwarded = [Listing::Full, Listing::Compact].map(|listing| {
        let mut protocol = Protocol::new(&bounded_catalog(), listing).unwrap();
        match protocol.prepare(&input, &BTreeMap::new()) {
            Action::Forward { bytes, .. } => bytes,
            _ => panic!("valid call was not forwarded"),
        }
    });
    assert_eq!(forwarded[0], forwarded[1]);
}
