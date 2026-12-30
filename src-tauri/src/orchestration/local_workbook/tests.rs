use super::*;
use crate::orchestration::{
    contract::{AuthenticatedPrincipal, PrincipalRole},
    domain_auth::dispatch_has_public_code_egress,
    policy::{GrantScope, SensitivityLabel},
    store::OrchestrationStore,
};
use std::fs;
const SAMPLE: &[u8] =
    include_bytes!("../../../../qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx");

fn sample() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let profile = root.join("profile");
    let parent = root.join("documents");
    fs::create_dir(&profile).unwrap();
    fs::create_dir(&parent).unwrap();
    let path = parent.join("quarterly.xlsx");
    write(&path);
    (temp, profile, path)
}
fn write(path: &Path) {
    use std::io::Write;
    let mut f = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    f.write_all(SAMPLE).unwrap();
    f.persist_noclobber(path).unwrap();
}
fn ticket() -> Ticket {
    Ticket::new(7, "sub".into(), fresh(), 3, Weak::new(), Format::Workbook)
}
fn prepared(profile: &Path, path: &Path) -> Ticket {
    let t = ticket();
    let src =
        source::Source::choose(profile, Selection::Native(path.to_owned()), 3, &|| true).unwrap();
    assert!(t.source.set(src).is_ok());
    t.transition(PICKER, CHOICE).unwrap();
    let target = t.file().unwrap().range(2, "A1:B2".into()).unwrap();
    assert!(t.decision.set(target.into()).is_ok());
    t.transition(CHOICE, REVIEW).unwrap();
    t
}

#[test]
fn r691_desktop_workbook_receives_only_an_opaque_selection_and_two_explicit_booleans() {
    let request = |cmd: Value| {
        serde_json::from_value::<Request>(json!({
            "generation":"g","subscriptionId":"sub","context":fresh(),"command":cmd
        }))
    };
    assert!(request(json!({"type":"choose"})).is_ok());
    assert!(request(json!({"type":"review","review":fresh(),"sheet":2,"range":"A1:B2"})).is_ok());
    let allow = json!({"type":"read","review":fresh(),"decision":fresh(),"confirmed":true,"privateOnly":true});
    assert!(request(allow.clone()).is_ok());
    for name in ["privateOnly", "confirmed", "review", "decision"] {
        let mut incomplete = allow.clone();
        incomplete.as_object_mut().unwrap().remove(name);
        assert!(request(incomplete).is_err());
    }
    for field in [
        "path",
        "target",
        "engine",
        "bytes",
        "cells",
        "password",
        "cloudOptIn",
        "sheet",
        "range",
        "session",
        "dispatchId",
        "formula",
    ] {
        let mut forged = allow.clone();
        forged[field] = json!("caller");
        assert!(request(forged).is_err(), "{field}");
    }
    assert!(request(json!({"type":"choose","path":"fake.xlsx"})).is_err());
    assert!(
        request(json!({"type":"reveal","review":fresh(),"decision":fresh(),"cell":"text"}))
            .is_err()
    );
    assert!(request(json!({"type":"write"})).is_err());
}

#[test]
fn r691_qa_cache_can_only_replace_the_chooser_in_the_qa_bundle_for_the_one_pinned_fixture() {
    for (profile, id) in [
        (false, crate::QA_APP_ID),
        (true, "com.taomni.app"),
        (true, "com.taomni.app.qa.preview"),
    ] {
        assert!(
            qa_sample(Format::Workbook, profile, id, || panic!(
                "never consult the cache"
            ))
            .is_none()
        );
    }
    let (_temp, profile, path) = sample();
    let cache = path.parent().unwrap().to_owned();
    let pick = || {
        qa_sample(Format::Workbook, true, crate::QA_APP_ID, || {
            Some(cache.clone())
        })
    };
    assert!(pick().is_none());
    let stage = cache.join("agent-owner-workbook");
    fs::create_dir(&stage).unwrap();
    let staged = stage.join("quarterly.xlsx");
    write(&staged);
    let item = source::Source::choose(&profile, pick().unwrap(), 3, &|| true).unwrap();
    assert_eq!(item.name, "quarterly.xlsx");
    let mut changed = SAMPLE.to_vec();
    // A ZIP timestamp change keeps this a readable, valid workbook.
    // It does not turn a different source into the review fixture.
    let central = changed.windows(4).position(|s| s == b"PK\x01\x02").unwrap();
    changed[10] ^= 1;
    changed[central + 12] ^= 1;
    fs::write(&staged, changed).unwrap();
    assert!(source::Source::choose(&profile, Selection::Native(staged), 3, &|| true).is_ok());
    assert!(source::Source::choose(&profile, pick().unwrap(), 3, &|| true).is_err());
}

#[test]
fn r691_original_selector_rechecks_the_complete_digest_parent_and_identity_before_any_projection() {
    let (_temp, profile, path) = sample();
    let src =
        source::Source::choose(&profile, Selection::Native(path.clone()), 3, &|| true).unwrap();
    assert_eq!(src.name, "quarterly.xlsx");
    assert_eq!(src.size(), 7115);
    assert_eq!(
        src.digest,
        "a90c23459760adafb951109ce2d94fa9bd21ab758d6e86e39f2bed7ca6bbee5f"
    );
    assert_eq!(src.sheets.len(), 2);
    assert!(src.range(3, "A1".into()).is_err());
    assert!(src.range(1, "A1:I21".into()).is_err());
    let selected = src.range(2, "A1:B2".into()).unwrap();
    let approved = src.read(&profile, &|| true).unwrap();
    let cells = viewer::project(&approved, &selected.sheet, selected.area, &|| true).unwrap();
    assert_eq!(cells[2].value, "上海");
    assert!(src.read(&profile, &|| false).is_err());
    fs::rename(&path, path.with_extension("before")).unwrap();
    write(&path);
    assert!(src.read(&profile, &|| true).is_err());
    let other =
        source::Source::choose(&profile, Selection::Native(path.clone()), 3, &|| true).unwrap();
    let folder = path.parent().unwrap();
    fs::rename(folder, folder.with_file_name("old")).unwrap();
    fs::create_dir(folder).unwrap();
    write(&path);
    assert!(other.read(&profile, &|| true).is_err());
    fs::hard_link(&path, folder.join("link.xlsx")).unwrap();
    assert!(source::Source::choose(&profile, Selection::Native(path), 3, &|| true).is_err());
}

#[test]
fn r691_refuses_profile_overlap_unreviewed_extensions_unsupported_sources_and_sensitive_literals() {
    let (_temp, profile, path) = sample();
    for value in [
        profile.join("inside.xlsx"),
        profile.parent().unwrap().join("parent.xlsx"),
        path.with_extension("xlsm"),
        path.with_file_name("~$quarterly.xlsx"),
        path.with_file_name("test@example.xlsx"),
        path.with_file_name("fake\u{202e}.xlsx"),
    ] {
        write(&value);
        assert!(source::Source::choose(&profile, Selection::Native(value), 3, &|| true).is_err());
    }
    let t = prepared(&profile, &path);
    let mut changed = SAMPLE.to_owned();
    changed[141] ^= 3;
    fs::write(path, changed).unwrap();
    assert!(t.file().unwrap().read(&profile, &|| true).is_err());
    for value in [
        "person@example.invalid",
        "https://example.invalid",
        "api-key",
        "token",
        "密码",
        "12345678",
        "ab\u{200b}cd",
        "<img>",
    ] {
        assert!(!source::permitted(value, 3));
    }
    for value in ["上海", "Inventory", "Keyboard", "12", "true", ""] {
        assert!(source::permitted(value, 3));
    }
}

#[test]
fn r691_file_and_range_decisions_are_bound_to_the_original_subscription_epoch_renderer_and_clock() {
    let (_temp, profile, path) = sample();
    let mut entry = prepared(&profile, &path);
    let target = entry.decision.get().unwrap().id.clone();
    assert!(entry.permitted(&target, true, true).is_ok());
    assert!(entry.permitted(&target, true, false).is_err());
    assert!(entry.permitted(&target, false, true).is_err());
    assert!(entry.permitted(&entry.id, true, true).is_err());
    assert!(entry.transition(REVIEW, VISIBLE).is_err());
    for (from, to) in [(REVIEW, READING), (READING, READY), (READY, VISIBLE)] {
        entry.transition(from, to).unwrap();
        assert!(entry.transition(from, to).is_err());
        assert!(entry.permitted(&target, true, true).is_err());
    }
    entry.until = Instant::now();
    assert!(!entry.live());
    entry = ticket();
    entry.started -= TTL.as_millis() as i64;
    assert!(!entry.live());
    entry = ticket();
    entry.started += 5000;
    assert!(!entry.live());
    let m = Manager::default();
    let current = Arc::new(prepared(&profile, &path));
    m.register(current.clone()).unwrap();
    let get = |s: &str, c: &str, id: &str, e, w| m.get(s, c, id, e, w).is_ok();
    assert!(get("sub", &current.context, &current.id, 3, 7));
    assert!(!get("other", &current.context, &current.id, 3, 7));
    assert!(!get("sub", &fresh(), &current.id, 3, 7));
    assert!(!get("sub", &current.context, &fresh(), 3, 7));
    assert!(!get("sub", &current.context, &current.id, 4, 7));
    assert!(!get("sub", &current.context, &current.id, 3, 8));
}

#[test]
fn r691_stop_replacement_and_vault_lock_discard_unclaimed_cells_without_retiring_a_new_choice() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let m = &owner.local_workbook;
    let old = Arc::new(ticket());
    m.clear("sub", &old.context, None, Format::Workbook);
    assert!(m.register(old).is_err());
    let pending = || {
        let t = Arc::new(ticket());
        *t.output.lock().unwrap() = Some(vec![viewer::Cell {
            address: "A1".into(),
            kind: viewer::Kind::Text,
            value: "sample".into(),
        }]);
        m.register(t.clone()).unwrap();
        t
    };
    let first = pending();
    let second = pending();
    assert!(!first.live() && first.output.lock().unwrap().is_none());
    m.clear("sub", &first.context, Some(&first.id), Format::Workbook);
    m.clear("sub", &second.context, Some(&first.id), Format::Workbook);
    m.clear("other", &second.context, None, Format::Workbook);
    assert!(second.live());
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(!second.live() && second.output.lock().unwrap().is_none());
    assert!(owner.capture_request_epoch(COMMAND).is_err());
}

#[test]
fn r691_read_audit_has_no_file_or_cell_data_and_is_invalid_after_a_duplicate_changed_or_missing_decision()
 {
    let (_temp, profile, path) = sample();
    let current = prepared(&profile, &path);
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    assert!(access::save(&store, &current).is_err());
    current.transition(REVIEW, READING).unwrap();
    store.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    let at = access::save(&store, &current).unwrap();
    assert!(access::save(&store, &current).is_err());
    store.conn.execute_batch("COMMIT").unwrap();
    access::audit(&store, &current, at).unwrap();
    let saved: String = store
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE operation_id=?1",
            [&current.operation],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        saved,
        json!({"action":"viewer.read_xlsx","desktopOnly":true,"egress":"no_llm_body"}).to_string()
    );
    assert!(store.events_since("g", 0, 20).unwrap().is_empty());
    assert!(access::audit(&store, &current, at - 1).is_err());
    store.conn.execute("INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1",[&current.operation]).unwrap();
    assert!(access::audit(&store, &current, at).is_err());
    store
        .conn
        .execute(
            "DELETE FROM audit_log WHERE id=(SELECT MAX(id) FROM audit_log)",
            [],
        )
        .unwrap();
    store
        .conn
        .execute(
            "UPDATE audit_log SET decision='withdrawn' WHERE operation_id=?1",
            [&current.operation],
        )
        .unwrap();
    assert!(access::audit(&store, &current, at).is_err());
    store
        .conn
        .execute(
            "DELETE FROM audit_log WHERE operation_id=?1",
            [&current.operation],
        )
        .unwrap();
    assert!(access::audit(&store, &current, at).is_err());
}

#[test]
fn r691_only_the_exact_main_owner_gets_the_new_viewer_permission_and_earlier_routes_stay_separate()
{
    let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let mut grant = GrantScope {
        actions: [access::ACTION.into()].into_iter().collect(),
        permitted_destinations: ["local:desktop".into()].into_iter().collect(),
        permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
        worktree_root: None,
        vault_epoch: 1,
        expires_at_ms: now_ms() + 10_000,
    };
    let public = |who: &AuthenticatedPrincipal, scope: &GrantScope| {
        dispatch_has_public_code_egress(&store, who, scope).unwrap()
    };
    assert!(!public(&actor, &grant));
    assert!(public(
        &AuthenticatedPrincipal::desktop_human("other", now_ms()),
        &grant
    ));
    assert!(public(
        &AuthenticatedPrincipal {
            role: PrincipalRole::Worker,
            ..actor.clone()
        },
        &grant
    ));
    assert!(public(
        &AuthenticatedPrincipal {
            dispatch_id: Some(fresh()),
            ..actor.clone()
        },
        &grant
    ));
    grant.actions.insert("viewer.read_docx".into());
    assert!(public(&actor, &grant));
    grant.actions.remove("viewer.read_docx");
    grant.permitted_destinations.insert("local".into());
    assert!(public(&actor, &grant));
    let registered = include_str!("../../commands/orchestration.rs");
    for command in [
        COMMAND,
        "orchestration_local_voice",
        "orchestration_local_ocr",
        "orchestration_note_session",
    ] {
        assert_eq!(registered.matches(&format!("| \"{command}\"")).count(), 1);
        assert_eq!(registered.matches(&format!("::{command},")).count(), 1);
    }
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    for label in ["main", "other"] {
        let sub = owner.subscribe(label).unwrap();
        assert_eq!(sub.settings["ownerWorkbook"], json!(false));
        assert!(!sub.capabilities.iter().any(|c| c == "viewer.ownerWorkbook"));
    }
}
