//! Owner admission and receipts on the original synthetic workspace and
//! SQLite fixtures. Positive unit paths stop before invoking a process.
use super::*;

const RENAME: Recipe = Recipe::CppRenamePreview;
const POLICY: &str = "worker.language.headers.rename-preview.v1";

fn preview(sub: &str, command: Value) -> Value {
    json!({"type":"publicRename","previewOnly":true,"preview":{"subscriptionId":sub,"command":command}})
}
fn select(n: usize) -> Value {
    let names = if n == 1 {
        vec!["math.hpp".to_string()]
    } else {
        files(n)
    };
    json!({"type":"inspect","recipe":RENAME,"relativePath":FILE,"headerNames":names,
        "query":{"identifier":"total","replacement":"amount","dryRun":true,"position":{"line":1,"character":20}}})
}

fn available() -> bool {
    if !RENAME.available() {
        assert!(RENAME.require(RENAME.scope(), FILE).is_err());
        return false;
    }
    true
}
fn inputs(n: usize) -> (Fixture, String) {
    if n == 1 {
        fixture(RENAME)
    } else {
        project(RENAME, n)
    }
}

#[test]
fn r1026_rename_preview_requires_the_explicit_read_only_command_and_never_a_write_or_path_list() {
    let valid = |request: &Value| {
        serde_json::from_value::<sessions::Request>(json!({
            "generation":"g","taskId":"t","dispatchId":"d","command":request
        }))
        .is_ok()
    };
    let command = preview("sub", select(2));
    assert!(valid(&command));
    let mut implicit = command.clone();
    implicit.as_object_mut().unwrap().remove("previewOnly");
    assert!(!valid(&implicit));
    for field in [
        "apply",
        "write",
        "paths",
        "headerName",
        "headerPaths",
        "documentChanges",
        "index",
        "flags",
        "permission",
        "cwd",
        "env",
        "backup",
    ] {
        let mut root = command.clone();
        root[field] = json!(true);
        assert!(!valid(&root));
        let mut inner = command.clone();
        inner["preview"]["command"][field] = json!(true);
        assert!(!valid(&inner));
    }
    let mut old = command;
    old["type"] = json!("publicHeaders");
    assert!(!valid(&old));
}

#[tokio::test]
async fn r1026_only_original_rename_scope_can_review_a_closed_set_of_one_to_eight_headers() {
    if !available() {
        return;
    }
    for n in [1, 2, 8] {
        let (f, sub) = inputs(n);
        assert!(f.command(set(&sub, select(n))).is_err());
        assert!(f.command(request(&sub, inspect(RENAME))).is_err());
        let mut other = preview(&sub, select(n));
        other["previewOnly"] = json!(false);
        assert!(f.command(other).is_err());
        let initial = f.command(preview(&sub, select(n))).unwrap();
        assert_eq!(initial["status"], "review");
        assert_eq!(initial["subscriptionId"], sub);
        assert_eq!(
            initial["target"]["headerSet"]["members"]
                .as_array()
                .unwrap()
                .len(),
            n
        );
        assert_eq!(initial["target"]["query"]["replacement"], "amount");
        assert!(initial["target"]["header"].is_null());
        assert_eq!(history(&f), json!([]));
        let old = initial["review"].clone();
        f.command(json!({"type":"dismiss","review":old})).unwrap();
        assert!(f.command(preview(&sub, confirm(&initial))).is_err());
        let mut updated = select(n);
        updated["query"]["replacement"] = json!("alternate");
        let newer = f.command(preview(&sub, updated)).unwrap();
        assert_ne!(newer["review"], old);
        assert_ne!(
            initial["target"]["headerSet"]["manifestDigest"],
            newer["target"]["headerSet"]["manifestDigest"]
        );
        let mut forged = confirm(&initial);
        forged["review"] = newer["review"].clone();
        assert!(f.command(preview(&sub, forged)).is_err());
        assert_eq!(history(&f), json!([]));
    }
    for scope in [Recipe::CppDefinition, Recipe::CppReferences] {
        let (f, sub) = project(scope, 2);
        assert!(f.command(preview(&sub, select(2))).is_err());
        assert!(f.command(preview(&sub, inspect_set(scope, 2))).is_err());
    }
}

#[tokio::test]
async fn r1026_rename_does_not_accept_legacy_starts_missing_member_checks_or_subscriber_substitution()
 {
    if !available() {
        return;
    }
    for invalid in 0..10 {
        let (f, sub) = inputs(2);
        let row = f.command(preview(&sub, select(2))).unwrap();
        let mut start = confirm(&row);
        let mut target = sub.clone();
        match invalid {
            0 => start["reviewedHeaders"][1]["parent"] = json!(0),
            1 => start["reviewedHeaders"].as_array_mut().unwrap().truncate(1),
            2 => start["reviewedHeaders"][0]["bytes"] = json!(0),
            3 => start["reviewedHeaders"][1]["sha256"] = json!("f".repeat(64)),
            4 => start["confirmed"] = json!(false),
            5 => start["publicSources"] = json!(false),
            6 => target = f.owner.subscribe("main").unwrap().subscription_id,
            7 => {
                assert!(f.command(set(&sub, start.clone())).is_err());
                start["manifestDigest"] = json!("0".repeat(64));
            }
            8 => assert!(
                f.command(json!({"type":"start","review":row["review"],"confirmed":true}))
                    .is_err()
            ),
            _ => change(&f.tree.join(SECOND), HEADER),
        }
        assert!(f.command(preview(&target, start)).is_err(), "{invalid}");
        assert!(f.command(preview(&sub, confirm(&row))).is_err());
        assert_eq!(history(&f), json!([]));
    }
}

#[tokio::test]
async fn r1026_rename_receipt_preserves_private_ownership_and_cannot_survive_restart_or_audit_changes()
 {
    if !available() {
        return;
    }
    for mode in ["restart", "subscriber", "policy", "source", "second"] {
        let (f, sub) = inputs(2);
        let row = f.command(preview(&sub, select(2))).unwrap();
        let approved = confirm(&row);
        let review = f
            .owner
            .worker_sessions
            .take_for(
                f.lease.dispatch_id.as_deref().unwrap(),
                &f.task,
                row["review"].as_str().unwrap(),
                f.owner.vault_epoch(),
                COMMAND,
            )
            .unwrap();
        let input = review.input().ok().unwrap();
        let proofs = approved["reviewedHeaders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["ordinal"].as_u64().unwrap() as usize,
                    m["parent"].as_u64().unwrap() as usize,
                    m["bytes"].as_u64().unwrap(),
                    m["sha256"].as_str().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        let digest = approved["manifestDigest"].as_str().unwrap();
        assert!(input.confirm_pair(&sub, digest).is_err());
        input.confirm_headers(&sub, digest, &proofs).unwrap();
        let op = sessions::Operation::new(review.clone()).unwrap();
        op.start(&f.owner).unwrap();
        assert!(op.ensure_current().is_ok());
        assert!(input.confirm_headers(&sub, digest, &proofs).is_err());
        let rows = history(&f);
        assert_eq!(rows[0]["action"], "lsp.rename");
        assert_eq!(rows[0]["view"], "publicRename");
        assert_eq!(rows[0]["state"], "reading");
        for secret in [
            "math.hpp",
            "example.cpp",
            "total",
            "amount",
            "sha256",
            "candidateDigests",
            "manifestDigest",
            "/review/",
        ] {
            assert!(!rows.to_string().contains(secret));
        }
        let status = f.invoke(json!({"action":"session.get","operationId":op.id}));
        assert!(status.ok);
        for forbidden in [
            json!({"action":"lsp.rename","operationId":op.id}),
            json!({"action":"lsp.references","operationId":op.id,"view":"publicHeaders"}),
            json!({"action":"lsp.rename","operationId":op.id,"view":"publicRename","write":true}),
        ] {
            assert!(!f.invoke(forbidden).ok);
        }
        assert!(op.ensure_current().is_ok());
        match mode {
            "restart" => {
                let store = f.owner.store_guard().unwrap();
                let audit = || {
                    store
                        .conn
                        .query_row(
                            "SELECT policy,result FROM audit_log WHERE operation_id=?1",
                            [&op.id],
                            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                        )
                        .unwrap()
                };
                assert_eq!(audit(), (POLICY.into(), "reading".into()));
                sessions::recover(&store.conn, now_ms()).unwrap();
                sessions::recover(&store.conn, now_ms()).unwrap();
                assert_eq!(audit(), (POLICY.into(), "interrupted".into()));
            }
            "subscriber" => assert!(f.owner.unsubscribe(&sub)),
            "policy" => {
                f.owner.store_guard().unwrap().conn.execute(
                "UPDATE audit_log SET policy='worker.language.rename.v1' WHERE operation_id=?1",[&op.id]).unwrap();
            }
            "source" => change(&f.tree.join(FILE), MAIN),
            _ => change(&f.tree.join(SECOND), HEADER),
        }
        assert!(op.ensure_current().is_err(), "{mode}");
        let get = preview(&sub, json!({"type":"locations","operationId":op.id}));
        assert!(f.command(get).is_err());
        f.owner.worker_sessions.release(&op);
    }
}

#[path = "rename_discovery_flows.rs"]
mod discovery_preview;

#[path = "header_rename_hosted.rs"]
mod hosted;
