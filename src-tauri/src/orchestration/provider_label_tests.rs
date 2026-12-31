use super::*;

#[test]
fn r1336_unknown_acp_labels_never_inherit_the_gemini_adapter() {
    for name in [
        "acp-other",
        "ACP · Qwen",
        "ACP · Gemini preview",
        "acp-gemini-next",
        "acp -",
        "acp-1",
        "acp v3",
        "acp-v1:preview",
        "acp-v2-preview",
        "ACP v2 Preview",
        "ACP ·",
        "acp v1 preview",
        "acp-v2 :model",
    ] {
        for model in [None, Some("gemini-2.5-pro")] {
            assert!(parse(name, model).is_err(), "{name}");
        }
        assert_eq!(canonical(name), name.to_ascii_lowercase());
    }
}

#[test]
fn r1336_valid_protocol_names_and_qualified_models_keep_the_exact_peer() {
    for (raw, route, expected) in [
        ("ACP", Route::Gemini, None),
        ("AcP · Gemini", Route::Gemini, None),
        ("acp-gemini", Route::Gemini, None),
        ("acp v1", Route::Gemini, None),
        ("acp-v1", Route::Gemini, None),
        ("gemini", Route::Gemini, None),
        ("Gemini-X", Route::Gemini, Some("Gemini-X")),
        (
            "gemini:gemini-2.5-pro",
            Route::Gemini,
            Some("gemini-2.5-pro"),
        ),
        ("acp:custom", Route::Gemini, Some("custom")),
        ("acp-v2", Route::AcpV2, None),
        (
            " ACP-V2:project/Model:123 ",
            Route::AcpV2,
            Some("project/Model:123"),
        ),
    ] {
        assert_eq!(
            parse(raw, None),
            Ok(Target {
                route,
                model: expected
            })
        );
        assert_eq!(canonical(raw), "acp");
    }
}

#[test]
fn r1336_model_namespaces_are_not_lost_between_dispatch_and_accounting() {
    for (label, route, model) in [
        ("Claude Code:sonnet", Route::Claude, "sonnet"),
        (
            "claude-code:org/custom:latest",
            Route::Claude,
            "org/custom:latest",
        ),
        ("claude:MyModel", Route::Claude, "MyModel"),
        ("claude-sonnet-4-5", Route::Claude, "claude-sonnet-4-5"),
        ("openai-codex:GPT-5", Route::Codex, "GPT-5"),
        (
            "codex:ft:gpt-5:project:ID",
            Route::Codex,
            "ft:gpt-5:project:ID",
        ),
        ("gpt-5.1-codex", Route::Codex, "gpt-5.1-codex"),
        ("codex-mini-latest", Route::Codex, "codex-mini-latest"),
        ("o3", Route::Codex, "o3"),
        ("O4-mini", Route::Codex, "O4-mini"),
    ] {
        assert_eq!(
            parse(label, None),
            Ok(Target {
                route,
                model: Some(model)
            })
        );
        assert_eq!(canonical(label), route.provider());
        assert_eq!(
            parse(label, Some(" Explicit ")).unwrap().model,
            Some("Explicit")
        );
        assert_eq!(parse(label, Some("  ")).unwrap().model, Some(model));
    }
}

#[test]
fn r1336_malformed_models_and_partial_family_names_cannot_become_launch_options() {
    for id in [
        "acp:",
        "acp-v2:",
        "codex:",
        "claude:-h",
        "codex:--model",
        "gemini:abc def",
        "acp-v2:abc\n--next",
        "acp:foo\u{2066}bar",
        "o3example",
        "o4preview",
        "gpt-50",
        "gpt-5x",
        "gpt-5.",
        "o3-",
        "codex-",
        "claude-",
        "gemini-",
        "codex-something --extra",
    ] {
        assert!(parse(id, None).is_err(), "{id}");
        assert!(parse(id, Some("real")).is_err(), "{id}");
    }
    for model in ["--system", "two words", "z\u{0}", "abc\u{202e}p"] {
        assert!(parse("Codex", Some(model)).is_err());
    }
}

#[test]
fn r1336_source_only_aliases_do_not_grant_launch_authority() {
    for (name, canonical_name) in [
        (" OpenAI-Codex ", "codex"),
        ("Google-Gemini", "google-gemini"),
        ("Other:Instance", "other:instance"),
        ("", "unknown"),
        ("acp-v2-preview", "acp-v2-preview"),
        ("pty:cline", "pty:cline"),
    ] {
        assert_eq!(canonical(name), canonical_name);
        assert!(parse(name, None).is_err());
    }
}

#[test]
fn r1336_legacy_ceiling_aliases_stay_restrictive_without_becoming_usage_aliases() {
    for (old, provider) in [
        ("acp-v2-preview", "acp"),
        ("ACP · Qwen", "acp"),
        ("acp: ", "acp"),
        ("o3other", "codex"),
        ("gpt-50", "codex"),
        ("claude-", "claude-code"),
        ("codex:-x", "codex"),
    ] {
        assert!(policy_covers(provider, old));
        assert_ne!(canonical(old), provider);
        assert!(!policy_covers("google-gemini", old));
    }
    assert!(!policy_covers("acp", "google-gemini"));
    assert!(!policy_covers("codex", "claude-code"));
}

#[test]
fn r1336_only_the_three_registered_external_presets_resolve_by_id_and_display_name() {
    use crate::orchestration::adapters::agent_catalog;
    use crate::orchestration::supervisor_actors::{ResolvedAdapter, resolve_provider_model};
    let rows = agent_catalog();
    assert_eq!(rows.len(), 42);
    let mut accepted = 0;
    for row in rows {
        let expected = match row.id {
            "claude-code" => Some(ResolvedAdapter::ClaudeCode),
            "codex" => Some(ResolvedAdapter::Codex),
            "acp-gemini" => Some(ResolvedAdapter::Acp),
            _ => None,
        };
        for label in [row.id, row.name] {
            let actual = resolve_provider_model(label, None);
            assert_eq!(actual.as_ref().ok().map(|r| r.adapter), expected, "{label}");
            if let Ok(resolved) = actual {
                accepted += 1;
                assert_eq!(canonical(label), resolved.provider_instance);
                assert_eq!(resolved.model, None);
            }
        }
    }
    assert_eq!(accepted, 6);
}

#[test]
fn r1336_conservative_source_matching_includes_retired_and_composite_ceilings() {
    use crate::orchestration::store::OrchestrationStore;
    let mut s = OrchestrationStore::open_in_memory("r1336-source-keys").unwrap();
    let composite = "acct:example|src:acp-v2-preview|env:local|run:*|reset:none";
    for scope in [
        composite,
        "source:ACP · Qwen",
        "provider:acp",
        "src:gemini:model",
        "src:codex",
    ] {
        s.set_budget_policy(scope, 100, None, 1000).unwrap();
    }
    let scopes = |label| {
        s.matching_budget_scopes(None, label, "local", None)
            .unwrap()
    };
    for label in ["gemini:custom", "ACP · Gemini", "acp-v2"] {
        assert_eq!(
            scopes(label),
            [
                composite,
                "provider:acp",
                "source:ACP · Qwen",
                "src:gemini:model"
            ]
        );
    }
    assert_eq!(scopes("openai-codex:gpt-5"), ["src:codex"]);
    assert_eq!(scopes("acp-unknown").len(), 5);
    assert!(scopes("claude-code").is_empty());
}

#[test]
fn r1336_the_ledger_reconciles_qualified_codex_and_rejects_foreign_attribution() {
    use crate::orchestration::store::OrchestrationStore;
    use crate::orchestration::usage_ledger::CanonicalUsageInput;
    let mut store = OrchestrationStore::open_in_memory("r1336-record").unwrap();
    let mut item = CanonicalUsageInput {
        record_key: "r1336-entry".into(),
        source_kind: "codex_jsonl".into(),
        provider_instance: "openai-codex:gpt-5".into(),
        account_scope: "test".into(),
        model: "gpt-5".into(),
        session_id: "session".into(),
        turn_id: Some("turn".into()),
        request_id: Some("request".into()),
        dispatch_id: None,
        category: "primary".into(),
        non_cached_input: 10,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        output: 2,
        reasoning: 0,
        usage_quality: "confirmed".into(),
        reported_cost_nano: None,
        observed_at_ms: 1000,
        correction_reason: None,
    };
    store.upsert_canonical_usage(&item, 1000).unwrap();
    item.provider_instance = "codex".into();
    store.upsert_canonical_usage(&item, 1001).unwrap();
    item.provider_instance = "o3other".into();
    assert!(store.upsert_canonical_usage(&item, 1002).is_err());
    let row: (String, i64) = store
        .conn
        .query_row(
            "SELECT MIN(provider_instance), COUNT(*) FROM usage_records",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(row, ("codex".into(), 1));
}
