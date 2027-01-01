//! Synthetic owner subscriptions and the real local audit policy. No module
//! installation, system UI, native permissions or package execution here.
use super::*;
use std::sync::atomic::Ordering;
use tempfile::TempDir;

pub(super) fn client(service: Arc<OrchestrationService>, registry: Arc<PluginRegistry>) -> Client {
    let mut c = super::tests::client(service, registry, Target::Image);
    c.owner.intent = Intent::DisableImage;
    c
}

fn fixture() -> (TempDir, Client) {
    let root = tempfile::tempdir().unwrap();
    let service =
        Arc::new(OrchestrationService::open_persistent(root.path(), "deactivation-test").unwrap());
    let registry = Arc::new(PluginRegistry::new(root.path().join("plugins")));
    service.attach_live_plugin_registry(registry.clone());
    (root, client(service, registry))
}

pub(super) fn command(view: &Value) -> Value {
    let mut evidence = view["result"]["package"].clone();
    evidence["confirmation"] = view["result"]["confirmation"].clone();
    evidence["confirmed"] = json!(true);
    json!({"type":"disable","approval":{"evidence":evidence,"exclusiveSession":true,"preserveData":true}})
}

pub(super) fn disable(view: &Value) -> Action {
    serde_json::from_value(command(view)).unwrap()
}

fn prepare(c: &Client) -> Value {
    c.owned(|p| p.begin(&c.owner)).unwrap();
    let ticket = Ticket::new(
        c.owner.clone(),
        Proof::detached_verified(c.owner.binding.module),
    )
    .unwrap();
    let view = c.response(ticket.view());
    c.record(Decision::Reviewed, Some(&ticket.proof)).unwrap();
    c.owned(|p| p.publish(ticket)).unwrap();
    view
}

fn decisions(c: &Client) -> String {
    let store = c.service.store_guard().unwrap();
    store
        .conn
        .query_row(
            "SELECT group_concat(decision,',') FROM (SELECT decision FROM audit_log
         WHERE policy='person-only.module.disable.v1/taoffice-image@0.2.5' ORDER BY id)",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn r1476_dedicated_image_wire_requires_separate_typed_consent_and_rejects_generic_flags() {
    let (_tmp, c) = fixture();
    let view = prepare(&c);
    assert_eq!(view["result"]["status"], "reviewDisable");
    let payload = command(&view);
    let valid = json!({"binding":c.owner.binding,"command":payload});
    let parsed: Request = serde_json::from_value(valid.clone()).unwrap();
    assert!(parsed.command.intent() == Intent::DisableImage);
    for bad in [
        json!({"type":"disable"}),
        json!({"type":"disable","approval":valid["command"]["approval"]["evidence"]}),
        json!({"type":"enable","approval":valid["command"]["approval"]}),
        json!({"type":"reviewDisable","enabled":false}),
        json!({"type":"reviewDisable","exclusiveSession":true}),
        json!({"type":"cancelDisable","slug":"taoffice-image"}),
        json!({"type":"disable","approval":{"evidence":valid["command"]["approval"]["evidence"],"preserveData":true}}),
        json!({"type":"disable","approval":{"evidence":valid["command"]["approval"]["evidence"],"exclusiveSession":true,"preserveData":true,"uninstall":false}}),
    ] {
        let mut data = valid.clone();
        data["command"] = bad;
        assert!(serde_json::from_value::<Request>(data).is_err());
    }
    for field in [
        "path",
        "profile",
        "slug",
        "permission",
        "window",
        "exclusiveSession",
    ] {
        let mut data = valid.clone();
        data["binding"][field] = json!(true);
        assert!(serde_json::from_value::<Request>(data).is_err());
    }
}

#[test]
fn r1476_disabled_sources_and_pdf_can_never_become_image_deactivation_tickets() {
    let (_tmp, mut c) = fixture();
    assert!(Ticket::new(c.owner.clone(), Proof::detached(Target::Image)).is_err());
    assert!(Ticket::new(c.owner.clone(), Proof::detached_verified(Target::Pdf)).is_err());
    c.owner.binding.module = Target::Pdf;
    assert!(Ticket::new(c.owner.clone(), Proof::detached_verified(Target::Pdf)).is_err());
    assert!(c.run(Action::ReviewDisable {}).is_err());
    assert!(c.run(Action::CancelDisable {}).is_err());
    assert!(
        c.record(
            Decision::Reviewed,
            Some(&Proof::detached_verified(Target::Pdf))
        )
        .is_err()
    );
}

#[test]
fn r1476_enable_and_disable_share_one_review_slot_but_never_share_approval_or_cancellation() {
    let (_tmp, c) = fixture();
    let view = prepare(&c);
    let mut other = c.owner.clone();
    other.intent = Intent::Enable;
    assert!(c.owned(|p| p.begin(&other)).is_err());
    let wrong = super::tests::approval(&view);
    assert!(c.owned(|p| p.claim(&other, &wrong)).is_err());
    assert!(c.run(Action::Enable { approval: wrong }).is_err());
    assert!(c.run(Action::Cancel {}).is_err());
    assert_eq!(
        c.run(Action::CancelDisable {}).unwrap()["result"]["status"],
        "cancelledDisable"
    );
    assert!(c.run(disable(&view)).is_err());
    assert_eq!(decisions(&c), "reviewed,cancelled-before-approval");
}

#[test]
fn r1476_cancelled_offer_records_a_tombstone_and_rejects_a_late_image_review() {
    let (_tmp, c) = fixture();
    c.owned(|p| p.begin(&c.owner)).unwrap();
    assert_eq!(
        c.run(Action::CancelDisable {}).unwrap()["result"]["status"],
        "cancelledDisable"
    );
    let proof = Proof::detached_verified(Target::Image);
    assert!(c.record(Decision::Reviewed, Some(&proof)).is_err());
    assert!(
        c.owned(|p| p.publish(Ticket::new(c.owner.clone(), proof)?))
            .is_err()
    );
    assert_eq!(decisions(&c), "cancelled-before-approval");
}

#[test]
fn r1476_false_deactivation_acknowledgements_consume_the_review_before_any_registry_access() {
    for key in ["exclusiveSession", "preserveData", "confirmed"] {
        let (_tmp, c) = fixture();
        let view = prepare(&c);
        let mut request = command(&view);
        if key == "confirmed" {
            request["approval"]["evidence"][key] = json!(false);
        } else {
            request["approval"][key] = json!(false);
        }
        let action = serde_json::from_value(request).unwrap();
        assert!(c.run(action).is_err());
        assert!(c.run(disable(&view)).is_err());
        assert!(!c.registry.root().exists());
        assert_eq!(decisions(&c), "reviewed");
    }
}

#[test]
fn r1476_changed_source_version_permission_or_receipt_cannot_be_replayed() {
    for key in [
        "confirmation",
        "moduleId",
        "archiveSha256",
        "permission",
        "version",
    ] {
        let (_tmp, c) = fixture();
        let view = prepare(&c);
        let mut request = command(&view);
        request["approval"]["evidence"][key] = json!("different");
        assert!(c.run(serde_json::from_value(request).unwrap()).is_err());
        assert!(c.run(disable(&view)).is_err());
        assert_eq!(decisions(&c), "reviewed");
    }
}

#[test]
fn r1476_missing_image_source_never_invokes_settings_and_has_no_success_receipt() {
    let (_tmp, c) = fixture();
    assert_eq!(
        c.run(Action::ReviewDisable {}).unwrap()["result"],
        json!({"status":"unavailable"})
    );
    assert!(!c.registry.root().exists());
    let view = prepare(&c);
    assert!(c.run(disable(&view)).is_err());
    assert!(c.run(disable(&view)).is_err());
    assert!(c.run(Action::CancelDisable {}).is_err());
    assert_eq!(decisions(&c), "reviewed,approved-once,outcome-unconfirmed");
    let store = c.service.store_guard().unwrap();
    let tokens: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE instr(result,?1)>0 OR instr(result,?2)>0",
            [
                view["result"]["confirmation"].as_str().unwrap(),
                &c.owner.binding.subscription_id,
            ],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tokens, 0);
}

#[test]
fn r1476_revoked_image_review_does_not_transfer_to_another_subscription_or_unlocked_vault() {
    let (_tmp, c) = fixture();
    let view = prepare(&c);
    assert!(
        c.service
            .unsubscribe_window(&c.owner.binding.subscription_id, "main")
    );
    let next = client(c.service.clone(), c.registry.clone());
    assert!(c.run(disable(&view)).is_err());
    assert!(next.run(disable(&view)).is_err());
    let second = prepare(&next);
    c.service.on_vault_locked(now_ms()).unwrap();
    assert!(
        !c.service
            .subscribe("main")
            .unwrap()
            .capabilities
            .iter()
            .any(|v| v == "plugin.ownerImageReview")
    );
    c.service.on_vault_unlocked();
    assert!(next.run(disable(&second)).is_err());
    let third = client(c.service.clone(), c.registry.clone());
    assert!(third.run(disable(&second)).is_err());
    assert_eq!(decisions(&c), "reviewed,reviewed");
}

#[test]
fn r1476_expired_document_and_replaced_registry_cannot_submit_image_deactivation() {
    let (root, c) = fixture();
    let view = prepare(&c);
    let session::Window::Fixture(generation) = &c.window else {
        unreachable!()
    };
    generation.store(12, Ordering::Release);
    assert!(c.run(disable(&view)).is_err());
    let other = client(c.service.clone(), c.registry.clone());
    let next = prepare(&other);
    c.service
        .attach_live_plugin_registry(Arc::new(PluginRegistry::new(root.path().join("other"))));
    assert!(other.run(disable(&next)).is_err());
    assert_eq!(decisions(&c), "reviewed,reviewed");
}

#[test]
fn r1476_disabled_observation_requires_exact_approval_history_and_an_opposite_state() {
    let (_root, c) = fixture();
    let enabled = Proof::detached_verified(Target::Image);
    let disabled = Proof::detached(Target::Image);
    assert!(c.record(Decision::Reviewed, Some(&disabled)).is_err());
    let view = prepare(&c);
    let Action::Disable { approval } = disable(&view) else {
        unreachable!()
    };
    let ticket = c
        .owned(|p| p.claim(&c.owner, &approval.into_approval()))
        .unwrap();
    c.record(Decision::Approved, Some(&ticket.proof)).unwrap();
    assert!(c.record(Decision::Observed, Some(&enabled)).is_err());
    assert!(c.record(Decision::Cancelled, None).is_err());
    c.record(Decision::Observed, Some(&disabled)).unwrap();
    assert!(c.record(Decision::Observed, Some(&disabled)).is_err());
    assert_eq!(decisions(&c), "reviewed,approved-once,verified-disabled");
}

#[test]
fn r1476_orphaned_image_approval_cannot_be_reapplied_after_reopen() {
    let (root, c) = fixture();
    let view = prepare(&c);
    let Action::Disable { approval } = disable(&view) else {
        unreachable!()
    };
    let ticket = c
        .owned(|p| p.claim(&c.owner, &approval.into_approval()))
        .unwrap();
    c.record(Decision::Approved, Some(&ticket.proof)).unwrap();
    let original = c.owner.binding.clone();
    let generation = c.service.generation().to_owned();
    drop(c);
    let reopened = OrchestrationService::open_persistent(root.path(), generation).unwrap();
    assert!(Owner::capture(&reopened, "main", 11, original).is_err());
    let seen: i64 = reopened
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE decision='verified-disabled'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(seen, 0);
}

const EDITORS: [Target; 3] = [Target::Word, Target::Ppt, Target::Visio];

fn editor(target: Target) -> (TempDir, Client) {
    let (tmp, mut c) = fixture();
    c.owner.binding.module = target;
    c.owner.intent = Intent::DisableEditor;
    (tmp, c)
}

fn editor_command(view: &Value) -> Value {
    let mut data = command(view);
    data["type"] = json!("disableEditor");
    data
}

#[test]
fn r2346_editor_deactivation_and_image_commands_never_authorize_each_other_or_pdf() {
    for target in [Target::Image, Target::Pdf] {
        let (_tmp, c) = editor(target);
        assert!(Ticket::new(c.owner.clone(), Proof::detached_verified(target)).is_err());
        assert!(c.run(Action::ReviewDisableEditor {}).is_err());
        assert!(c.run(Action::CancelDisableEditor {}).is_err());
    }
    for target in EDITORS {
        let (_tmp, mut c) = editor(target);
        assert!(Ticket::new(c.owner.clone(), Proof::detached(target)).is_err());
        assert_eq!(
            c.run(Action::ReviewDisableEditor {}).unwrap()["result"],
            json!({"status":"unavailable"})
        );
        let view = prepare(&c);
        assert_eq!(view["result"]["status"], "reviewDisableEditor");
        assert_eq!(view["result"]["package"]["moduleId"], target.id());
        assert_eq!(view["result"]["package"]["version"], target.version());
        let request = editor_command(&view);
        assert!(c.run(disable(&view)).is_err());
        c.owner.intent = Intent::DisableImage;
        assert!(c.run(disable(&view)).is_err());
        assert!(c.run(Action::ReviewDisable {}).is_err());
        assert!(c.run(Action::CancelDisable {}).is_err());
        c.owner.intent = Intent::DisableEditor;
        let other = if target == Target::Word {
            Target::Visio
        } else {
            Target::Word
        };
        c.owner.binding.module = other;
        assert!(
            c.run(serde_json::from_value(request.clone()).unwrap())
                .is_err()
        );
        assert!(c.run(Action::CancelDisableEditor {}).is_err());
        c.owner.binding.module = target;
        assert_eq!(
            c.run(Action::CancelDisableEditor {}).unwrap()["result"]["status"],
            "cancelledDisableEditor"
        );
        assert!(c.run(serde_json::from_value(request).unwrap()).is_err());
        assert_eq!(c.owner.intent.observed_status(), "deactivatedEditor");
    }
}

#[test]
fn r2346_editor_approval_requires_the_original_module_signature_version_and_both_declarations() {
    for field in [
        "moduleId",
        "version",
        "permission",
        "archiveSha256",
        "confirmation",
        "confirmed",
        "preserveData",
        "exclusiveSession",
    ] {
        let (_tmp, c) = editor(Target::Ppt);
        let view = prepare(&c);
        let mut data = editor_command(&view);
        match field {
            "exclusiveSession" | "preserveData" => data["approval"][field] = json!(false),
            "confirmed" => data["approval"]["evidence"][field] = json!(false),
            _ => data["approval"]["evidence"][field] = json!("different"),
        }
        assert!(c.run(serde_json::from_value(data).unwrap()).is_err());
        assert!(
            c.run(serde_json::from_value(editor_command(&view)).unwrap())
                .is_err()
        );
        assert!(!c.registry.root().exists());
        let store = c.service.store_guard().unwrap();
        let decisions: String = store.conn.query_row(
            "SELECT group_concat(decision,',') FROM audit_log WHERE policy='person-only.module.disable.v1/taoffice-ppt@0.3.65'",
            [], |r| r.get(0)).unwrap();
        assert_eq!(decisions, "reviewed");
    }
}

#[test]
fn r2346_changed_renderer_subscription_or_vault_retires_editor_consent() {
    for cause in ["renderer", "subscription", "vault"] {
        let (_tmp, c) = editor(Target::Visio);
        let view = prepare(&c);
        assert!(Owner::capture(&c.service, "detached", 11, c.owner.binding.clone()).is_err());
        match cause {
            "renderer" => {
                let session::Window::Fixture(id) = &c.window else {
                    unreachable!()
                };
                id.store(12, Ordering::Release);
            }
            "subscription" => assert!(
                c.service
                    .unsubscribe_window(&c.owner.binding.subscription_id, "main")
            ),
            _ => {
                c.service.on_vault_locked(now_ms()).unwrap();
                c.service.on_vault_unlocked();
            }
        }
        assert!(
            c.run(serde_json::from_value(editor_command(&view)).unwrap())
                .is_err()
        );
        let mut next = super::tests::client(c.service.clone(), c.registry.clone(), Target::Visio);
        next.owner.intent = Intent::DisableEditor;
        assert!(
            next.run(serde_json::from_value(editor_command(&view)).unwrap())
                .is_err()
        );
        assert!(!c.registry.root().exists());
    }
}

#[test]
fn r2346_only_a_fresh_disabled_editor_readback_can_complete_the_existing_signed_policy() {
    for target in EDITORS {
        let (_tmp, c) = editor(target);
        let view = prepare(&c);
        let Action::DisableEditor { approval } =
            serde_json::from_value(editor_command(&view)).unwrap()
        else {
            unreachable!()
        };
        let ticket = c
            .owned(|p| p.claim(&c.owner, &approval.into_approval()))
            .unwrap();
        c.record(Decision::Approved, Some(&ticket.proof)).unwrap();
        assert!(c.record(Decision::Observed, Some(&ticket.proof)).is_err());
        assert!(
            c.record(Decision::Observed, Some(&Proof::detached(Target::Image)))
                .is_err()
        );
        c.record(Decision::Observed, Some(&Proof::detached(target)))
            .unwrap();
        let policy = format!(
            "person-only.module.disable.v1/{}@{}",
            target.slug(),
            target.version()
        );
        let store = c.service.store_guard().unwrap();
        let observed: i64 = store.conn.query_row(
            "SELECT count(*) FROM audit_log WHERE actor='desktop-human' AND policy=?1 AND decision='verified-disabled'",
            [policy],|row|row.get(0)).unwrap();
        assert_eq!(observed, 1);
    }
}

#[test]
fn r2481_pdf_review_is_separate_from_image_and_editor_commands_and_can_be_withdrawn() {
    let (_tmp, mut c) = fixture();
    c.owner.intent = Intent::DisablePdf;
    for target in [Target::Image, Target::Word, Target::Ppt, Target::Visio] {
        c.owner.binding.module = target;
        assert!(c.run(Action::ReviewDisablePdf {}).is_err());
        assert!(Ticket::new(c.owner.clone(), Proof::detached_verified(target)).is_err());
    }
    c.owner.binding.module = Target::Pdf;
    let view = prepare(&c);
    assert_eq!(view["result"]["status"], "reviewDisablePdf");
    assert_eq!(
        view["result"]["package"]["moduleId"],
        "taomni-plugin-taoffice-pdf"
    );
    assert_eq!(view["result"]["package"]["version"], "0.3.47");
    assert!(c.run(disable(&view)).is_err());
    assert!(
        c.run(serde_json::from_value(editor_command(&view)).unwrap())
            .is_err()
    );
    assert!(c.run(Action::CancelDisableEditor {}).is_err());
    assert!(c.run(Action::CancelDisable {}).is_err());
    let mut request = command(&view);
    request["type"] = json!("disablePdf");
    assert_eq!(
        c.run(Action::CancelDisablePdf {}).unwrap()["result"]["status"],
        "cancelledDisablePdf"
    );
    assert!(c.run(serde_json::from_value(request).unwrap()).is_err());
}

#[test]
fn r2482_pdf_review_requires_both_decisions_and_cannot_survive_a_lock() {
    for change in ["exclusiveSession", "preserveData", "vault", "operation"] {
        let (_tmp, mut c) = fixture();
        c.owner.intent = Intent::DisablePdf;
        c.owner.binding.module = Target::Pdf;
        let view = prepare(&c);
        let mut request = command(&view);
        request["type"] = json!("disablePdf");
        match change {
            "vault" => {
                c.service.on_vault_locked(now_ms()).unwrap();
                c.service.on_vault_unlocked();
            }
            "operation" => {
                request["approval"]["evidence"]["confirmation"] = json!(Uuid::new_v4().to_string())
            }
            _ => request["approval"][change] = json!(false),
        }
        assert!(c.run(serde_json::from_value(request).unwrap()).is_err());
        let store = c.service.store_guard().unwrap();
        let observed: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE decision='verified-disabled'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(observed, 0);
    }
}
