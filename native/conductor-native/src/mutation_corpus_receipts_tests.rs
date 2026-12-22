use super::*;

#[path = "mutation_corpus_mull_tests.rs"]
mod mull;

#[test]
fn corpus_passing_statuses_reject_partial_diagnostics_for_all_runner_kinds() {
    let symbols = BTreeSet::new();
    let c = campaign(&symbols);
    for status in ["PASS", "RATCHET_HELD"] {
        for key in ["engine_partial_progress", "engine_partial_progress_error"] {
            for value in [Value::Null, json!("malformed"), json!({"complete":false})] {
                for native in [false, true] {
                    let mut receipt = json!({"status":status});
                    receipt[key] = value.clone();
                    if native {
                        receipt["runner_kind"] = json!("forge-native");
                    }
                    let reason = rejection(&c, &receipt, &json!({}), |_| Ok(None))
                        .unwrap()
                        .unwrap();
                    assert!(reason.contains("partial engine diagnostics"), "{reason}");
                }
            }
        }
    }
}

#[test]
fn corpus_stopped_statuses_keep_their_original_rejection() {
    let symbols = BTreeSet::new();
    let c = campaign(&symbols);
    for status in ["ERROR", "CANCELLED"] {
        let receipt = json!({"status":status,"engine_partial_progress":null,
            "engine_partial_progress_error":"partial report unavailable"});
        assert_eq!(
            rejection(&c, &receipt, &json!({}), |_| Ok(None)).unwrap(),
            Some(format!("status={status}"))
        );
    }
}
fn campaign<'a>(symbols: &'a BTreeSet<String>) -> Campaign<'a> {
    Campaign {
        campaign_id: "c",
        generated: false,
        ordinary_cargo: false,
        execution_profile: None,
        ordinary_contract: None,
        declares_value_analysis: false,
        source_symbols: symbols,
    }
}
#[test]
fn status_runner_and_tree_pins_are_checked_without_equating_ratchet_with_pass() {
    let symbols = BTreeSet::from(["src/symbol.py".to_owned()]);
    let c = campaign(&symbols);
    let (old, new) = ("a".repeat(64), "b".repeat(64));
    let orchestrator = "conductor/mutation_testing.py";
    let runner = json!({orchestrator:new});
    let receipt = json!({"status":"RATCHET_HELD", "runner_sha256":new,
        "runner_components_sha256":{orchestrator:new,"tooling/retired-copy.rs":old},
        "source_sha256":{"src/file.py":"one","src/symbol.py":"old"}});
    assert_eq!(
        rejection(&c, &receipt, &runner, |_| Ok(Some("one".into()))).unwrap(),
        None
    );
    assert!(
        rejection(&c, &receipt, &runner, |_| Ok(Some("different".into())))
            .unwrap()
            .is_some()
    );
    let mut bad = receipt.clone();
    bad["status"] = json!("TIMEOUT");
    assert_eq!(
        rejection(&c, &bad, &runner, |_| Ok(None))
            .unwrap()
            .as_deref(),
        Some("status=TIMEOUT")
    );
    bad = receipt.clone();
    bad["runner_sha256"] = json!(old);
    bad["runner_components_sha256"] = json!({orchestrator:old});
    let judge = |value: &Value, runner: &Value| {
        rejection(&c, value, runner, |_| Ok(Some("one".into()))).unwrap()
    };
    assert!(judge(&bad, &runner).unwrap().contains("operator-pinned"));
    assert!(judge(&receipt, &json!({})).is_some());
    bad = receipt.clone();
    bad["runner_results_version"] = json!(0);
    assert!(judge(&bad, &runner).unwrap().contains("re-run"));
    // The corpus audit never asked for the separate orchestrator hash.
    bad = receipt.clone();
    bad.as_object_mut().unwrap().remove("runner_sha256");
    assert_eq!(judge(&bad, &runner), None);
}
#[test]
fn newest_acceptable_uses_timestamp_and_preserves_first_equal_timestamp() {
    let receipts = vec![
        json!({"generated_at":"2026-01-01","id":"old"}),
        json!({"generated_at":"2026-02-01","id":"first"}),
        json!({"generated_at":"2026-02-01","id":"second"}),
    ];
    let chosen = newest_acceptable(&receipts, |_| Ok(None)).unwrap().unwrap();
    assert_eq!(chosen["id"], "first");
    assert!(newest_acceptable(&[json!({"generated_at":42})], |_| Ok(None)).is_err());
}
#[test]
fn missing_invalid_and_inert_value_evidence_are_distinct() {
    let symbols = BTreeSet::new();
    let c = campaign(&symbols);
    let (missing, inert) = value_findings(&c, None).unwrap();
    assert_eq!(missing[0]["reason"], "NO_VALUE_ANALYSIS");
    assert!(inert.is_empty());
    let bad = json!({"test_value":{"tests":[{"nodeid":"t","classification":"DELETE_CANDIDATE"},{"nodeid":3}]}});
    let (unmeasured, inert) = value_findings(&c, Some(&bad)).unwrap();
    assert_eq!(unmeasured[0]["reason"], "INVALID_VALUE_ANALYSIS");
    assert_eq!(inert[0]["nodeid"], "t");
    let generated = Campaign {
        generated: true,
        ..c
    };
    assert!(value_findings(&generated, None).unwrap().0.is_empty());
}

mod native_receipts {
    use super::*;
    use crate::mutation_native_runner::{RUNNER_KIND, RUNNER_SCHEMA};

    pub(super) fn native_receipt() -> Value {
        json!({
            "status": "RATCHET_HELD",
            "execution_grants_sha256": "a".repeat(64),
            "process_cleanup": {"schema_version":1,"complete":true,"commands_observed":1},
            "process_commands": [{"state":"observed","confinement":{"cleanup_complete":true,"outcome":"exited","exit_code":0,"signal":null,"resources":{"verified":true},"errors":[]}}],
            "snapshot": {"removed":true},
            "runner_kind": RUNNER_KIND,
            "source_sha256": {"src/a.rs": "e".repeat(64)},
            "mutants": [{"path":"src/a.rs","outcome":"KILLED"}],
            "source_coverage": {"schema_version":1,"complete":true,"scored_by_source":{"src/a.rs":1},"missing":[]},
            "native_runner": {
                "schema_version": RUNNER_SCHEMA,
                "forge_version": "0.0.0",
                "executable_sha256": "d".repeat(64),
                "compiled_source_sha256": "e".repeat(64),
                "compiled_git_commit": "f".repeat(40),
                "source_matches_git": true,
            },
        })
    }

    fn check_stale_rows(
        campaign: &Campaign<'_>,
        receipt: &Value,
        expected: &crate::mutation_cargo_supporting_binding::SupportingInputs,
        check: &impl Fn(
            &Campaign<'_>,
            &Value,
            Option<&crate::mutation_cargo_supporting_binding::SupportingInputs>,
        ) -> Option<String>,
    ) {
        let mut older = receipt.clone();
        older["generated_at"] = json!("2026-01-01");
        for field in [
            "campaign_id",
            "manifest",
            "manifest_sha256",
            "source_sha256",
            "test_sha256",
        ] {
            let mut forged = receipt.clone();
            forged["generated_at"] = json!("2027-01-01");
            forged[field] = match field {
                "source_sha256" => json!({"src/a.rs":"0".repeat(64)}),
                "test_sha256" => json!({"tests/contract.rs":"0".repeat(64)}),
                _ => json!("wrong"),
            };
            assert!(
                check(campaign, &forged, Some(expected))
                    .unwrap()
                    .contains(field),
                "{field}"
            );
            let rows = vec![older.clone(), forged];
            let chosen = newest_acceptable(&rows, |row| Ok(check(campaign, row, Some(expected))))
                .unwrap()
                .unwrap();
            assert_eq!(chosen["generated_at"], "2026-01-01", "{field}");
        }
        let mut forged_detail = receipt.clone();
        forged_detail["detail"] =
            json!({"encoding":"json", "test_sha256":{"tests/contract.rs":"0".repeat(64)}});
        assert!(check(campaign, &forged_detail, Some(expected))
            .unwrap()
            .contains("test_sha256"));
        let rows = vec![older, forged_detail];
        let chosen = newest_acceptable(&rows, |row| Ok(check(campaign, row, Some(expected))))
            .unwrap()
            .unwrap();
        assert_eq!(chosen["generated_at"], "2026-01-01");
    }

    #[test]
    fn ordinary_native_receipt_requires_independent_current_supporting_identity() {
        use crate::mutation_cargo_supporting_binding::SupportingInputs;
        let symbols = BTreeSet::new();
        let contract = json!({"campaign_id":"c","manifest":"campaign.json","manifest_sha256":"f".repeat(64),
            "source_sha256":{"src/a.rs":"e".repeat(64)},"test_sha256":{"tests/contract.rs":"b".repeat(64)}});
        let campaign = Campaign {
            campaign_id: "c",
            generated: true,
            ordinary_cargo: true,
            execution_profile: None,
            ordinary_contract: Some(&contract),
            declares_value_analysis: false,
            source_symbols: &symbols,
        };
        let expected = SupportingInputs {
            schema_version: 1,
            algorithm: "sha256-framed-path-content-v1".into(),
            scope: "cargo-root-rust-discovery-v1".into(),
            digest: "a".repeat(64),
            files: 3,
        };
        let mut receipt = native_receipt();
        receipt["campaign_id"] = contract["campaign_id"].clone();
        receipt["manifest"] = contract["manifest"].clone();
        receipt["manifest_sha256"] = contract["manifest_sha256"].clone();
        receipt["test_sha256"] = contract["test_sha256"].clone();
        receipt["supporting_inputs"] = serde_json::to_value(&expected).unwrap();
        let check = |binding: &Campaign<'_>, value: &Value, identity: Option<&SupportingInputs>| {
            rejection_with_supporting(
                binding,
                value,
                &json!({}),
                |_| Ok(Some("e".repeat(64))),
                native_runner::RunnerPolicy::ResultsVersion,
                identity,
            )
            .unwrap()
        };
        assert!(check(&campaign, &receipt, Some(&expected)).is_none());
        let missing_contract = Campaign {
            ordinary_contract: None,
            ..campaign
        };
        assert!(check(&missing_contract, &receipt, Some(&expected))
            .unwrap()
            .contains("campaign binding unavailable"));

        check_stale_rows(&campaign, &receipt, &expected, &check);
        let mut python_row = receipt.clone();
        python_row["runner_kind"] = json!("python");
        python_row["detail"] = json!({"encoding":"json", "runner_kind":"forge-native"});
        assert!(check(&campaign, &python_row, Some(&expected))
            .unwrap()
            .contains("changes runner identity"));
        assert!(check(&campaign, &receipt, None).is_some());
        let mut stale = receipt.clone();
        stale["supporting_inputs"]["digest"] = json!("b".repeat(64));
        assert!(check(&campaign, &stale, Some(&expected)).is_some());
        let mut legacy = receipt;
        legacy.as_object_mut().unwrap().remove("supporting_inputs");
        assert!(check(&campaign, &legacy, Some(&expected)).is_some());
    }

    #[test]
    fn workspace_profile_requires_its_own_independent_identity() {
        use crate::mutation_cargo_supporting_binding::SupportingInputs;
        let symbols = BTreeSet::new();
        let contract = json!({"campaign_id":"c","manifest":"campaigns/a.json","manifest_sha256":"f".repeat(64),
            "source_sha256":{"src/a.rs":"e".repeat(64)},"test_sha256":{"tests/a.rs":"b".repeat(64)},
            "execution_profile":"cargo-workspace-v2"});
        let campaign = Campaign {
            campaign_id: "c",
            generated: true,
            ordinary_cargo: true,
            execution_profile: None,
            ordinary_contract: Some(&contract),
            declares_value_analysis: false,
            source_symbols: &symbols,
        };
        let expected = SupportingInputs {
            schema_version: 2,
            algorithm: "sha256-framed-path-content-v1".into(),
            scope: "complete-snapshot-inputs-v2".into(),
            digest: "a".repeat(64),
            files: 4,
        };
        let mut receipt = native_receipt();
        for field in ["campaign_id", "manifest", "manifest_sha256", "test_sha256"] {
            receipt[field] = contract[field].clone();
        }
        receipt["supporting_inputs"] = serde_json::to_value(&expected).unwrap();
        let check = |value: &Value, binding: Option<&SupportingInputs>| {
            rejection_with_supporting(
                &campaign,
                value,
                &json!({}),
                |_| Ok(Some("e".repeat(64))),
                native_runner::RunnerPolicy::ResultsVersion,
                binding,
            )
            .unwrap()
        };
        assert!(check(&receipt, Some(&expected)).is_none());
        assert!(check(&receipt, None).is_some());
        let mut forged = receipt.clone();
        forged["supporting_inputs"]["digest"] = json!("c".repeat(64));
        assert!(check(&forged, Some(&expected)).is_some());
        let root = SupportingInputs {
            schema_version: 1,
            scope: "cargo-root-rust-discovery-v1".into(),
            ..expected.clone()
        };
        let mut forged_scope = receipt;
        forged_scope["supporting_inputs"] = serde_json::to_value(&root).unwrap();
        assert!(check(&forged_scope, Some(&root)).is_some());
    }

    #[test]
    fn v3_corpus_refuses_missing_selection_even_with_valid_supporting_inputs() {
        use crate::mutation_cargo_supporting_binding::SupportingInputs;
        let symbols = BTreeSet::new();
        let contract = json!({"campaign_id":"c","manifest":"campaigns/a.json","manifest_sha256":"f".repeat(64),
            "source_sha256":{"src/a.rs":"e".repeat(64)},"test_sha256":{"tests/a.rs":"b".repeat(64)},
            "execution_profile":"cargo-workspace-v3","workspace_selector":{"schema_version":1,"target":{"kind":"lib"},"filter":null},
            "test_argv":["cargo","test","--manifest-path","Cargo.toml","--package","demo","--lib"]});
        let campaign = Campaign {
            campaign_id: "c",
            generated: true,
            ordinary_cargo: true,
            execution_profile: None,
            ordinary_contract: Some(&contract),
            declares_value_analysis: false,
            source_symbols: &symbols,
        };
        let expected = SupportingInputs {
            schema_version: 2,
            algorithm: "sha256-framed-path-content-v1".into(),
            scope: "complete-snapshot-inputs-v2".into(),
            digest: "a".repeat(64),
            files: 4,
        };
        let mut receipt = native_receipt();
        for field in ["campaign_id", "manifest", "manifest_sha256", "test_sha256"] {
            receipt[field] = contract[field].clone();
        }
        receipt["supporting_inputs"] = serde_json::to_value(&expected).unwrap();
        let error = rejection_with_supporting(
            &campaign,
            &receipt,
            &json!({}),
            |_| Ok(Some("e".repeat(64))),
            native_runner::RunnerPolicy::ResultsVersion,
            Some(&expected),
        )
        .unwrap()
        .unwrap();
        assert!(error.contains("selection"), "{error}");
    }

    #[test]
    fn v3_corpus_accepts_bound_selection_and_refuses_tampering_for_pass_or_ratchet() {
        use crate::mutation_cargo_supporting_binding::SupportingInputs;
        let symbols = BTreeSet::new();
        let (selector, argv, fields) = crate::mutation_workspace_receipt::tests::fixture();
        let contract = json!({"campaign_id":"c","manifest":"campaigns/a.json","manifest_sha256":"f".repeat(64),
            "source_sha256":{"src/a.rs":"e".repeat(64)},"test_sha256":{"tests/a.rs":"b".repeat(64)},
            "execution_profile":"cargo-workspace-v3","workspace_selector":selector,"test_argv":argv});
        let campaign = Campaign {
            campaign_id: "c",
            generated: true,
            ordinary_cargo: true,
            execution_profile: None,
            ordinary_contract: Some(&contract),
            declares_value_analysis: false,
            source_symbols: &symbols,
        };
        let expected = SupportingInputs {
            schema_version: 2,
            algorithm: "sha256-framed-path-content-v1".into(),
            scope: "complete-snapshot-inputs-v2".into(),
            digest: "a".repeat(64),
            files: 4,
        };
        let mut receipt = native_receipt();
        for field in ["campaign_id", "manifest", "manifest_sha256", "test_sha256"] {
            receipt[field] = contract[field].clone();
        }
        for (key, value) in fields {
            receipt[key] = value;
        }
        receipt["supporting_inputs"] = serde_json::to_value(&expected).unwrap();
        receipt["process_cleanup"]["commands_observed"] = json!(3);
        for row in receipt["process_commands"].as_array_mut().unwrap() {
            row["state"] = json!("observed");
            row["confinement"] = json!({"cleanup_complete":true,"outcome":"exited","exit_code":0,"signal":null,"resources":{"verified":true},"errors":[]});
        }
        let check = |row: &Value| {
            rejection_with_supporting(
                &campaign,
                row,
                &json!({}),
                |_| Ok(Some("e".repeat(64))),
                native_runner::RunnerPolicy::ResultsVersion,
                Some(&expected),
            )
            .unwrap()
        };
        for status in ["PASS", "RATCHET_HELD"] {
            receipt["status"] = json!(status);
            assert!(check(&receipt).is_none());
            let mut forged = receipt.clone();
            forged["workspace_baseline"]["engine"]["inventory_sha256"] = json!("c".repeat(64));
            assert!(check(&forged).is_some());
        }
        receipt["runner_kind"] = json!("python");
        receipt["runner_components_sha256"] = json!({"legacy":"a"});
        let error = rejection_with_supporting(
            &campaign,
            &receipt,
            &json!({"legacy":"a"}),
            |_| Ok(Some("e".repeat(64))),
            native_runner::RunnerPolicy::ResultsVersion,
            Some(&expected),
        )
        .unwrap()
        .unwrap();
        assert!(error.contains("requires a native runner"), "{error}");
    }

    fn judged(receipt: &Value, hash: &str) -> Option<String> {
        let symbols = std::collections::BTreeSet::new();
        let campaign = Campaign {
            campaign_id: "c",
            generated: true,
            ordinary_cargo: false,
            execution_profile: None,
            ordinary_contract: None,
            declares_value_analysis: false,
            source_symbols: &symbols,
        };
        rejection(&campaign, receipt, &json!({}), |_| {
            Ok(Some(hash.to_owned()))
        })
        .expect("rejection")
    }

    #[test]
    fn native_acceptance_requires_consistent_owned_cleanup() {
        let mut receipt = native_receipt();
        receipt
            .as_object_mut()
            .unwrap()
            .remove("execution_grants_sha256");
        assert!(judged(&receipt, &"e".repeat(64))
            .unwrap()
            .contains("historical"));
        let mut receipt = native_receipt();
        receipt["process_cleanup"]["commands_observed"] = json!(2);
        assert!(judged(&receipt, &"e".repeat(64))
            .unwrap()
            .contains("inconsistent"));
        let mut receipt = native_receipt();
        receipt["snapshot"]["removed"] = json!(false);
        assert!(judged(&receipt, &"e".repeat(64))
            .unwrap()
            .contains("inconsistent"));
    }

    #[test]
    fn an_operator_pin_requires_that_exact_native_runner() {
        let receipt = native_receipt();
        let symbols = BTreeSet::new();
        let c = campaign(&symbols);
        let pin = native_runner::InstalledIdentity {
            executable_sha256: "d".repeat(64),
            compiled_source_sha256: "e".repeat(64),
            compiled_git_commit: "f".repeat(40),
        };
        let check = |pin: &native_runner::InstalledIdentity| {
            let hash = |_: &str| Ok(Some("e".repeat(64)));
            rejection_with_policy(
                &c,
                &receipt,
                &json!({}),
                hash,
                native_runner::RunnerPolicy::Pinned(pin),
            )
            .unwrap()
        };
        assert_eq!(check(&pin), None);
        let other = native_runner::InstalledIdentity {
            executable_sha256: "a".repeat(64),
            ..pin
        };
        assert!(check(&other).unwrap().contains("operator-pinned"));
    }

    fn fest_receipt(
        contract: &Value,
        expected: &crate::mutation_cargo_supporting_binding::SupportingInputs,
    ) -> Value {
        let mut receipt = native_receipt();
        for key in [
            "campaign_id",
            "manifest",
            "manifest_sha256",
            "source_sha256",
            "test_sha256",
        ] {
            receipt[key] = contract[key].clone();
        }
        receipt["mutants"][0]["path"] = json!("src/a.py");
        receipt["mutants"][0]["id"] = json!("m");
        let evidence = crate::mutation_fest_receipt::attribution_tests::fixture();
        for key in ["attribution", "fest_attribution_observations", "test_value"] {
            receipt[key] = evidence[key].clone();
        }
        receipt["source_coverage"]["scored_by_source"] = json!({"src/a.py":1});
        receipt["fest_cache"] = json!({"schema_version":1,"path":"/private/cache",
            "initially_empty":true,"read_only":true,"removed":true});
        receipt["supporting_inputs"] = serde_json::to_value(expected).unwrap();
        receipt
    }

    #[test]
    fn confined_fest_receipt_requires_native_runner_and_independent_snapshot() {
        use crate::mutation_cargo_supporting_binding::SupportingInputs;
        let symbols = BTreeSet::new();
        let contract = json!({"campaign_id":"c","execution_profile":"fest-confined-v1",
            "manifest":"campaign.json","manifest_sha256":"f".repeat(64),
            "source_sha256":{"src/a.py":"e".repeat(64)},"test_sha256":{"tests/test_a.py":"b".repeat(64)}});
        let campaign = Campaign {
            campaign_id: "c",
            generated: true,
            ordinary_cargo: false,
            execution_profile: Some("fest-confined-v1"),
            ordinary_contract: Some(&contract),
            declares_value_analysis: false,
            source_symbols: &symbols,
        };
        let expected = SupportingInputs {
            schema_version: 2,
            algorithm: "sha256-framed-path-content-v1".into(),
            scope: "complete-snapshot-inputs-v2".into(),
            digest: "a".repeat(64),
            files: 3,
        };
        let mut receipt = fest_receipt(&contract, &expected);
        let check = |value: &Value, identity: Option<&SupportingInputs>| {
            rejection_with_supporting(
                &campaign,
                value,
                &json!({}),
                |_| Ok(Some("e".repeat(64))),
                native_runner::RunnerPolicy::ResultsVersion,
                identity,
            )
            .unwrap()
        };
        for status in ["PASS", "RATCHET_HELD"] {
            receipt["status"] = json!(status);
            assert!(check(&receipt, Some(&expected)).is_none());
            let mut missing_attribution = receipt.clone();
            missing_attribution
                .as_object_mut()
                .unwrap()
                .remove("fest_attribution_observations");
            assert!(check(&missing_attribution, Some(&expected))
                .unwrap()
                .contains("attribution"));
            let mut retained = receipt.clone();
            retained["fest_cache"]["removed"] = json!(false);
            assert!(check(&retained, Some(&expected))
                .unwrap()
                .contains("cleanup"));
            assert!(check(&receipt, None).unwrap().contains("unavailable"));
            let mut drift = receipt.clone();
            drift["supporting_inputs"]["digest"] = json!("d".repeat(64));
            assert!(check(&drift, Some(&expected)).unwrap().contains("changed"));
            let mut forged = receipt.clone();
            forged["test_sha256"] = json!({"other.py":"b".repeat(64)});
            assert!(check(&forged, Some(&expected))
                .unwrap()
                .contains("test_sha256"));
            let mut python = receipt.clone();
            python["runner_kind"] = json!("python");
            assert!(check(&python, Some(&expected))
                .unwrap()
                .contains("native runner"));
        }
        let missing = Campaign {
            ordinary_contract: None,
            ..campaign
        };
        let rejection = rejection_with_supporting(
            &missing,
            &receipt,
            &json!({}),
            |_| Ok(Some("e".repeat(64))),
            native_runner::RunnerPolicy::ResultsVersion,
            Some(&expected),
        )
        .unwrap();
        assert!(rejection.unwrap().contains("binding unavailable"));
    }

    #[test]
    fn native_receipts_are_judged_by_results_version_and_source_under_test() {
        let mut receipt = native_receipt();
        assert_eq!(judged(&receipt, &"e".repeat(64)), None);
        assert!(judged(&receipt, "changed source").is_some());
        receipt["runner_results_version"] = json!(0);
        assert!(judged(&receipt, &"e".repeat(64))
            .unwrap()
            .contains("re-run this campaign"));
    }

    #[test]
    fn a_dirty_native_build_is_not_corpus_evidence() {
        let mut receipt = native_receipt();
        receipt["native_runner"]["source_matches_git"] = json!(false);
        assert_eq!(
            judged(&receipt, "c").as_deref(),
            Some("native_runner was built from a dirty source tree")
        );
    }

    #[test]
    fn a_non_passing_native_status_stops_before_identity() {
        let mut receipt = native_receipt();
        receipt["status"] = json!("CANCELLED");
        assert_eq!(judged(&receipt, "c").as_deref(), Some("status=CANCELLED"));
    }
}
