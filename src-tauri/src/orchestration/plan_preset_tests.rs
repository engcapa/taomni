//! Plan-only fixtures. No provider, process, account or IPC transport.
use super::*;
use crate::orchestration::{
    contract::{AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
    plan_continuation,
};
use serde_json::json;

fn proposal(agent: &str) -> OrchestrationRequest {
    OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: "label-check".into(),
        command: "run.plan".into(),
        params: json!({
            "leadAgent": agent, "objective": "Check public examples", "projectId": "example",
            "baseRef":"main","requestedScope":["worktree:read"]
        }),
    }
}

fn plan(s: &mut OrchestrationStore, request: &OrchestrationRequest) -> Result<String> {
    let principal = AuthenticatedPrincipal::desktop_human("main", 100);
    plan_continuation::create(s, &principal, request, 100, None, None).map(|v| v.3)
}

fn decide(s: &mut OrchestrationStore, run: &str, action: &str) -> Result<usize> {
    s.approve_or_cancel_plan(
        run,
        "desktop-human",
        action,
        Some("example"),
        Some("main"),
        Some(&["worktree:read".into()]),
        101,
    )
    .map(|v| v.0)
}

fn untouched(s: &OrchestrationStore) -> (i64, i64, i64) {
    s.conn
        .query_row(
            "SELECT (SELECT count(*) FROM runs), (SELECT count(*) FROM tasks),
        (SELECT count(*) FROM events)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
}

#[test]
fn r2476_all_42_presets_keep_only_their_declared_plan_routes() {
    let mut s = OrchestrationStore::open_in_memory("catalog").unwrap();
    let entries = agent_catalog();
    assert_eq!(entries.len(), 42);
    let mut forbidden = 0;
    for row in entries {
        for label in [row.id, row.name] {
            match row.id {
                "claude-code" | "codex" | "acp-gemini" => {
                    let run = plan(&mut s, &proposal(label)).unwrap();
                    assert_eq!(decide(&mut s, &run, "approve").unwrap(), 3);
                }
                "builtin-llm" if label == "Taomni Built-in" => {
                    // Exact spelling is routed to the existing Git pin check.
                    check_plan_preset(label).unwrap();
                }
                _ => {
                    forbidden += 1;
                    let before = untouched(&s);
                    let error = plan(&mut s, &proposal(label)).unwrap_err();
                    assert_eq!(error.code, ErrorCode::ScopeDenied, "{label}");
                    assert_eq!(error.message_key, "orch.error.unsupportedAgent", "{label}");
                    assert_eq!(untouched(&s), before, "{label}");
                }
            }
        }
    }
    assert_eq!(forbidden, 77);
}

#[test]
fn r2476_normalized_passive_names_do_not_create_run_rows_or_touch_the_repository() {
    let mut s = OrchestrationStore::open_in_memory("catalog").unwrap();
    let before = untouched(&s);
    for label in [
        "   AiDeR  ",
        "ＡＣＰ v2 Preview",
        "\u{feff}Ｃｌｉｎｅ",
        "aCp-V2-pReViEw",
        " Custom PTY Agent ",
        "Ｔaomni Built-in",
        " Taomni Built-in ",
        "BUILTIN-LLM",
        "DeepSeek CLI",
    ] {
        let mut request = proposal(label);
        request.params["projectId"] = json!("/invalid/project");
        request
            .params
            .as_object_mut()
            .unwrap()
            .remove("requestedScope");
        let error = plan(&mut s, &request).unwrap_err();
        assert_eq!(error.message_key, "orch.error.unsupportedAgent", "{label}");
        assert_eq!(untouched(&s), before);
    }
}

#[test]
fn r2477_only_whole_labels_are_blocked_and_custom_provider_models_keep_their_identity() {
    let mut s = OrchestrationStore::open_in_memory("catalog").unwrap();
    for label in [
        "codex:aider",
        "Claude Code:cline",
        "claude-code:org/custom-pty:latest",
        "gemini:qwen-code",
        "acp:acp-v2-preview",
        "codex:builtin-llm",
        "codex-custom",
        "claude-sonnet-4-5",
        "openai-codex:GPT-5",
        "o4-mini",
        "gpt-5.1-codex",
        "acp-v1",
        "gemini",
        "ACP",
    ] {
        crate::orchestration::provider_label::parse(label, None).unwrap();
        let run = plan(&mut s, &proposal(label)).unwrap();
        let agent: String = s
            .conn
            .query_row("SELECT lead_agent FROM runs WHERE id=?1", [&run], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(agent, label);
        assert_eq!(decide(&mut s, &run, "approve").unwrap(), 3);
    }
    // A separate peer or API still needs its own admission. This name check grants nothing.
    for label in [
        "acp-v2",
        "acp-v2:example",
        "DeepSeek API",
        "custom:unregistered",
    ] {
        check_plan_preset(label).unwrap();
    }
}

#[test]
fn r2477_a_saved_passive_lead_or_pending_stage_cannot_be_approved_but_can_be_cancelled() {
    let mut s = OrchestrationStore::open_in_memory("catalog").unwrap();
    for (label, stage) in [
        ("aider", None),
        ("ACP v2 Preview", None),
        ("builtin-llm", None),
        ("Ａｍｐ", Some("analyze")),
        ("cline", Some("implement")),
        ("Taomni Built-in", Some("verify")),
    ] {
        let run = plan(&mut s, &proposal("Codex")).unwrap();
        let changed = if let Some(phase) = stage {
            s.conn.execute("UPDATE tasks SET agent_id=?2 WHERE run_id=?1 AND json_extract(spec_json,'$.phase')=?3",
                params![run,label,phase])
        } else {
            s.conn.execute("UPDATE runs SET lead_agent=?2 WHERE id=?1",params![run,label])
        }.unwrap();
        assert_eq!(changed, 1);
        let before = untouched(&s);
        assert_eq!(
            decide(&mut s, &run, "approve").unwrap_err().code,
            ErrorCode::ScopeDenied,
            "{label}"
        );
        assert_eq!(untouched(&s), before);
        let n: i64 = s.conn.query_row(
            "SELECT count(*) FROM tasks WHERE run_id=?1 AND json_extract(spec_json,'$.planOnly')=1
              AND json_type(spec_json,'$.approvedBy') IS NULL AND attempt_count=0",
             [&run],|r|r.get(0)).unwrap();
        assert_eq!(n, 3);
        assert_eq!(decide(&mut s, &run, "cancel").unwrap(), 3);
        let cancelled: i64 = s.conn.query_row(
            "SELECT count(*) FROM tasks WHERE run_id=?1 AND failure_reason='PLAN_CANCELLED_UNAPPROVED'",
            [&run],|r|r.get(0)).unwrap();
        assert_eq!(cancelled, 3);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn r2477_all_37_independent_linux_selectors_still_require_their_own_binding_and_review() {
    use crate::orchestration::pty_catalog;
    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            pty_catalog::FIXTURE.with(|fixture| fixture.replace(self.0.take()));
        }
    }
    let catalog: Vec<_> = agent_catalog()
        .into_iter()
        .filter(|row| row.transport == "pty")
        .map(|row| {
            json!({"id":row.id, "version":"1.0", "executable":"/opt/example",
            "workerSha256":"a".repeat(64), "cliSha256":"b".repeat(64)})
        })
        .collect();
    assert_eq!(catalog.len(), 37);
    let _restore =
        Restore(pty_catalog::FIXTURE.with(|slot| slot.replace(Some(json!(catalog).to_string()))));
    let mut s = OrchestrationStore::open_in_memory("catalog").unwrap();
    let scope = ["worktree:read".to_owned(), "pty.review".to_owned()];
    for item in catalog {
        let agent = format!("pty:{}", item["id"].as_str().unwrap());
        let mut request = proposal(&agent);
        request.params["requestedScope"] = json!(scope);
        request.params["ptyPeerRef"] = json!("0".repeat(64));
        let before = untouched(&s);
        assert!(plan(&mut s, &request).is_err());
        assert_eq!(untouched(&s), before);
        request.params["ptyPeerRef"] = json!(pty_catalog::target(&agent).unwrap().binding());
        let run = plan(&mut s, &request).unwrap();
        assert!(decide(&mut s, &run, "approve").is_err());
        let (count, _) = s
            .approve_or_cancel_plan(
                &run,
                "desktop-human",
                "approve",
                Some("example"),
                Some("main"),
                Some(&scope),
                102,
            )
            .unwrap();
        assert_eq!(count, 1);
    }
}
