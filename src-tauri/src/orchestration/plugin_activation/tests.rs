//! Temporary owner database only. No granted Vault service, real manifest,
//! external process or plugin host participates in these unit tests.
use super::*;
use crate::orchestration::{
    command_authority::{is_read_only_command, requires_unlocked_vault},
    contract::{AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
    plugin_bridge::default_core_plugin_registry,
};
use std::sync::atomic::{AtomicU64, Ordering};
use tempfile::TempDir;

const ACTIVATION_CAPABILITIES: [&str; 9] = [
    "plugin.ownerActivation",
    "plugin.ownerVisioActivation",
    "plugin.ownerWordActivation",
    "plugin.ownerPptActivation",
    "plugin.ownerImageReview",
    "plugin.ownerWordReview",
    "plugin.ownerPptReview",
    "plugin.ownerVisioReview",
    "plugin.ownerPdfReview",
];

pub(super) fn client(
    service: Arc<OrchestrationService>,
    registry: Arc<PluginRegistry>,
    module: Target,
) -> Client {
    let s = service.subscribe("main").unwrap();
    for capability in ACTIVATION_CAPABILITIES {
        assert_eq!(
            s.capabilities.iter().any(|v| v == capability),
            crate::plugin::current_platform() != "unsupported"
        );
    }
    let b = Binding {
        generation: service.generation().to_owned(),
        subscription_id: s.subscription_id,
        operation: fresh(),
        module,
    };
    let owner = Owner::capture(&service, "main", 11, b).unwrap();
    Client {
        service,
        registry,
        owner,
        window: session::Window::Fixture(AtomicU64::new(11)),
    }
}

fn fixture() -> (TempDir, Client) {
    let root = tempfile::tempdir().unwrap();
    let service =
        Arc::new(OrchestrationService::open_persistent(root.path(), "module-test").unwrap());
    let registry = Arc::new(PluginRegistry::new(root.path().join("plugins")));
    service.attach_live_plugin_registry(registry.clone());
    (root, client(service, registry, Target::Image))
}

pub(super) fn approval(view: &Value) -> Approval {
    let mut value = view["result"]["package"].clone();
    value["confirmation"] = view["result"]["confirmation"].clone();
    value["confirmed"] = json!(true);
    serde_json::from_value(value).unwrap()
}

fn staged(c: &Client) -> Approval {
    let original = &c.owner;
    c.owned(|p| p.begin(original)).unwrap();
    let ticket = Ticket::new(original.clone(), Proof::detached(original.binding.module)).unwrap();
    let confirm = approval(&c.response(ticket.view()));
    c.record(Decision::Reviewed, Some(&ticket.proof)).unwrap();
    c.owned(|p| p.publish(ticket)).unwrap();
    confirm
}

#[test]
fn r2291_same_window_cannot_reuse_a_document_approval_for_another_editor() {
    for (selected, foreign) in [(Target::Word, Target::Ppt), (Target::Ppt, Target::Word)] {
        let (_tmp, mut c) = fixture();
        c.owner.binding.module = selected;
        let mut changed = c.owner.clone();
        changed.binding.module = foreign;
        assert!(Ticket::new(changed.clone(), Proof::detached(selected)).is_err());
        let original = staged(&c);
        assert!(c.owned(|p| p.claim(&changed, &original)).is_err());
        let ticket = c.owned(|p| p.claim(&c.owner, &original)).unwrap();
        assert_eq!(ticket.proof.target(), selected);
        assert!(c.owned(|p| p.claim(&c.owner, &original)).is_err());
    }
}

#[test]
fn r1326_local_shell_rejects_plugin_and_remote_documents_and_release_dev_server() {
    let local = |s: &str, d, w| session::local_shell(&tauri::Url::parse(s).unwrap(), d, w);
    assert!(local("tauri://localhost/index.html", false, false));
    assert!(local("http://tauri.localhost/", false, true));
    assert!(local("https://tauri.localhost/", false, true));
    assert!(local("http://localhost:1980/", true, false));
    for s in [
        "http://localhost:1980/",
        "tauri://localhost/plugin.html",
        "tauri://user@localhost/",
        "https://tauri.localhost:8443/",
        "https://other.invalid/",
        "https://tauri.localhost/fake/index.html",
        "plugin://localhost/",
        "tauri://localhost:1234/",
    ] {
        assert!(!local(s, false, false) && !local(s, false, true), "{s}");
    }
}

#[test]
fn r1326_wire_is_closed_to_paths_hosts_capabilities_and_unsigned_slugs() {
    let (_tmp, c) = fixture();
    let base = json!({"binding":c.owner.binding,"command":{"type":"review"}});
    assert!(serde_json::from_value::<Request>(base.clone()).is_ok());
    for command in [
        json!({"type":"review","slug":"mail"}),
        json!({"type":"review","archive":"/tmp/archive"}),
        json!({"type":"inspect","command":"plugin.invoke"}),
        json!({"type":"enable","approval":{"confirmed":true}}),
        json!({"type":"cancel","reason":"value"}),
        json!({"type":"install"}),
        json!({"type":"disable"}),
    ] {
        let mut v = base.clone();
        v["command"] = command;
        assert!(serde_json::from_value::<Request>(v).is_err());
    }
    for slug in [
        "mfa",
        "mail",
        "taoffice-excel",
        "taoffice-project",
        "../taoffice-image",
        "TaOffice-PDF",
    ] {
        let mut v = base.clone();
        v["binding"]["module"] = json!(slug);
        assert!(serde_json::from_value::<Request>(v).is_err());
    }
    let mut v = base.clone();
    v["binding"]["epoch"] = json!(1);
    assert!(serde_json::from_value::<Request>(v).is_err());
    let mut v = base;
    v["window"] = json!("main");
    assert!(serde_json::from_value::<Request>(v).is_err());
}

#[test]
fn r1326_no_worker_dispatch_or_existing_plugin_invoke_permission_enables_modules() {
    assert!(!is_read_only_command(COMMAND));
    assert!(requires_unlocked_vault(COMMAND));
    let (_tmp, c) = fixture();
    let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
    for cmd in [COMMAND, "plugin.enable", "domain.execute"] {
        let request = OrchestrationRequest {
            request_id: fresh(),
            command: cmd.into(),
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            params: json!({"action":"plugin.enable","slug":"taoffice-image","approved":true}),
        };
        assert!(!c.service.execute(&actor, request).ok);
    }
    let mut map = default_core_plugin_registry();
    for t in [
        Target::Image,
        Target::Pdf,
        Target::Visio,
        Target::Word,
        Target::Ppt,
    ] {
        map.set_plugin_enabled(t.slug(), true);
        assert!(
            map.authorize_plugin_command(
                t.slug(),
                "plugin.enable",
                &[PERMISSION.to_owned()].into(),
                true
            )
            .is_err()
        );
    }
}

#[test]
fn r1326_only_original_main_subscription_and_generation_can_begin() {
    let (_tmp, c) = fixture();
    let b = &c.owner.binding;
    let service = &c.service;
    assert!(Owner::capture(service, "floating", 11, b.clone()).is_err());
    let other = service.subscribe("floating").unwrap();
    assert!(
        !other
            .capabilities
            .iter()
            .any(|v| ACTIVATION_CAPABILITIES.contains(&v.as_str()))
    );
    for invalid in [
        Binding {
            operation: "not-a-review".into(),
            ..b.clone()
        },
        Binding {
            generation: "earlier".into(),
            ..b.clone()
        },
        Binding {
            subscription_id: other.subscription_id,
            ..b.clone()
        },
        Binding {
            subscription_id: format!("sub-{}", Uuid::new_v4().simple()),
            ..b.clone()
        },
    ] {
        assert!(Owner::capture(service, "main", 11, invalid).is_err());
    }
    let volatile = OrchestrationService::open_in_memory(service.generation()).unwrap();
    assert!(Owner::capture(&volatile, "main", 11, b.clone()).is_err());
}

#[test]
fn r1326_missing_signed_package_reports_no_host_or_raw_paths() {
    let (tmp, c) = fixture();
    for mode in [Action::Inspect {}, Action::Review {}] {
        let view = c.run(mode).unwrap();
        assert_eq!(view["result"], json!({"status":"unavailable"}));
        assert!(!view.to_string().contains(tmp.path().to_str().unwrap()));
    }
    assert!(!c.registry.root().exists());
}

#[test]
fn r1326_unsubscribe_drops_pending_intent_without_disturbing_new_main_window() {
    let (_tmp, c) = fixture();
    let a = staged(&c);
    let sub = &c.owner.binding.subscription_id;
    assert!(!c.service.unsubscribe_window(sub, "detached"));
    assert!(c.service.unsubscribe_window(sub, "main"));
    assert!(!c.live());
    let next = client(c.service.clone(), c.registry.clone(), Target::Image);
    assert!(next.owned(|p| p.claim(&next.owner, &a)).is_err());
    assert!(next.live());
    assert!(
        next.service
            .unsubscribe(&next.owner.binding.subscription_id)
    );
    assert!(!next.live());
}

#[test]
fn r1326_expired_renderer_and_replaced_registry_cannot_consume_consent() {
    let (tmp, c) = fixture();
    let a = staged(&c);
    let session::Window::Fixture(generation) = &c.window else {
        unreachable!()
    };
    generation.store(12, Ordering::Release);
    assert!(c.owned(|p| p.claim(&c.owner, &a)).is_err());
    assert!(
        c.window
            .publish::<()>(11, || panic!("expired renderer"))
            .is_err()
    );
    let next = client(c.service.clone(), c.registry.clone(), Target::Image);
    c.service
        .attach_live_plugin_registry(Arc::new(PluginRegistry::new(tmp.path())));
    assert!(!next.live());
}

#[test]
fn r1326_relocking_never_reassigns_the_old_review_on_unlock() {
    let (_tmp, c) = fixture();
    let a = staged(&c);
    c.service.on_vault_locked(now_ms()).unwrap();
    assert!(!c.live());
    let locked = c.service.subscribe("main").unwrap();
    assert!(
        !locked
            .capabilities
            .iter()
            .any(|v| ACTIVATION_CAPABILITIES.contains(&v.as_str()))
    );
    c.service.on_vault_unlocked();
    assert!(!c.live());
    let mut b = c.owner.binding.clone();
    b.operation = fresh();
    let next = Owner::capture(&c.service, "main", 11, b).unwrap();
    assert_ne!(next.epoch, c.owner.epoch);
    c.service
        .with_owner_activation(&next.binding.subscription_id, |p| {
            assert!(p.claim(&next, &a).is_err());
            p.begin(&next)
        })
        .unwrap();
}

#[test]
fn r1326_cancel_during_review_is_durable_and_late_approval_is_invalid() {
    let (_tmp, c) = fixture();
    c.owned(|p| p.begin(&c.owner)).unwrap();
    assert_eq!(
        c.run(Action::Cancel {}).unwrap()["result"]["status"],
        "cancelled"
    );
    let proof = Proof::detached(c.owner.binding.module);
    assert!(c.record(Decision::Reviewed, Some(&proof)).is_err());
    assert!(c.record(Decision::Approved, Some(&proof)).is_err());
    let t = Ticket::new(c.owner.clone(), proof).unwrap();
    assert!(c.owned(|p| p.publish(t)).is_err());
}

#[test]
fn r1326_confirmation_consumed_before_failure_cannot_be_retried() {
    let (_tmp, c) = fixture();
    let a = staged(&c);
    // Detached unit evidence cannot pass the independent signed registry.
    assert!(c.run(Action::Enable { approval: a }).is_err());
    assert!(c.run(Action::Cancel {}).is_err());
    let proof = Proof::detached(c.owner.binding.module);
    assert!(c.record(Decision::Reviewed, Some(&proof)).is_err());
    let store = c.service.store_guard().unwrap();
    let decisions:String=store.conn.query_row(
        "SELECT GROUP_CONCAT(decision, ',') FROM
            (SELECT decision FROM audit_log WHERE policy LIKE 'person-only.module.enable.%' ORDER BY id)",
        [],|r|r.get(0)).unwrap();
    assert_eq!(decisions, "reviewed,approved-once,outcome-unconfirmed");
}

#[test]
fn r1326_unacknowledged_commit_cannot_claim_success_or_reissue_permissions() {
    let (tmp, c) = fixture();
    let t = c.owner.binding.module;
    let evidence = Proof::detached(t);
    let approval = staged(&c);
    let pending = c.owned(|p| p.claim(&c.owner, &approval)).unwrap();
    c.record(Decision::Approved, Some(&pending.proof)).unwrap();
    assert!(c.record(Decision::Observed, Some(&evidence)).is_err());
    assert!(c.record(Decision::Cancelled, None).is_err());
    let b = c.owner.binding.clone();
    let generation = c.service.generation().to_owned();
    drop(c);
    let reopened = OrchestrationService::open_persistent(tmp.path(), generation).unwrap();
    assert!(Owner::capture(&reopened, "main", 11, b).is_err());
    let store = reopened.store_guard().unwrap();
    let unconfirmed: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE decision='approved-once'
         AND policy LIKE 'person-only.module.enable.%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unconfirmed, 1);
}

#[test]
fn r1326_audit_requires_original_signed_identity_and_no_replayable_credential() {
    let (_tmp, c) = fixture();
    let t = c.owner.binding.module;
    let a = staged(&c);
    let ticket = c.owned(|p| p.claim(&c.owner, &a)).unwrap();
    c.record(Decision::Approved, Some(&ticket.proof)).unwrap();
    assert!(
        c.record(
            Decision::Observed,
            Some(&Proof::detached_verified(Target::Pdf))
        )
        .is_err()
    );
    c.record(Decision::Observed, Some(&Proof::detached_verified(t)))
        .unwrap();
    assert!(
        c.record(Decision::Observed, Some(&Proof::detached_verified(t)))
            .is_err()
    );
    let store = c.service.store_guard().unwrap();
    let text: String = store
        .conn
        .query_row(
            "SELECT GROUP_CONCAT(operation_id||actor||policy||decision||result,';')
         FROM audit_log WHERE policy LIKE 'person-only.module.enable.%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let token = ticket.view()["confirmation"].as_str().unwrap().to_owned();
    for raw in [
        &c.owner.binding.subscription_id,
        &c.owner.binding.operation,
        &token,
    ] {
        assert!(!text.contains(raw.as_str()));
    }
    assert!(text.contains("verified-enabled"));
    assert!(text.contains(t.version()));
}

#[test]
fn r1326_failed_preparation_never_publishes_or_falls_back_to_settings() {
    let (_tmp, c) = fixture();
    let approval = staged(&c);
    let store = c.service.store_guard().unwrap();
    store
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER reject_approval BEFORE INSERT ON audit_log
        WHEN NEW.decision='approved-once' BEGIN SELECT RAISE(ABORT,'intent blocked'); END;",
        )
        .unwrap();
    drop(store);
    assert!(c.run(Action::Enable { approval }).is_err());
    assert!(!c.registry.root().exists());
    assert!(c.run(Action::Cancel {}).is_ok());
}
