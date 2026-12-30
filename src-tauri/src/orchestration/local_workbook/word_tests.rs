//! Only synthetic in-memory stores and a repository-owned document.
use super::*;
use crate::orchestration::{
    contract::{AuthenticatedPrincipal, PrincipalRole},
    domain_auth::dispatch_has_public_code_egress,
    policy::{GrantScope, SensitivityLabel},
    store::OrchestrationStore,
};
use std::{fs, io::Write};

const SAMPLE: &[u8] =
    include_bytes!("../../../../qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx");
const DOC: Format = Format::WordTable;
const XLS: Format = Format::Workbook;

fn copy(path: &Path) {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    file.write_all(SAMPLE).unwrap();
    file.persist_noclobber(path).unwrap();
}

fn document() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let profile = root.join("profile");
    let cache = root.join("agent-owner-word-table");
    fs::create_dir(&profile).unwrap();
    fs::create_dir(&cache).unwrap();
    let path = cache.join("planning-notes.docx");
    copy(&path);
    (temp, profile, path)
}

fn selected_source(profile: &Path, path: &Path) -> source::Source {
    source::Source::choose_kind(
        profile,
        Selection::Native(path.to_owned()),
        3,
        &|| true,
        DOC,
    )
    .unwrap()
}
fn ticket(kind: Format) -> Ticket {
    Ticket::new(7, "sub".into(), fresh(), 3, Weak::new(), kind)
}
fn choice(profile: &Path, path: &Path) -> Ticket {
    let t = ticket(DOC);
    assert!(t.source.set(selected_source(profile, path)).is_ok());
    t.transition(PICKER, CHOICE).unwrap();
    let target = t.file().unwrap().owner_range(1, "A2:B2".into()).unwrap();
    assert!(t.decision.set(target).is_ok());
    t.transition(CHOICE, REVIEW).unwrap();
    t
}

#[test]
fn r936_docx_requires_explicit_document_kind_without_a_path_sheet_or_worker() {
    let request = |kind: &str, command: Value| {
        let mut payload =
            json!({"generation":"g","subscriptionId":"sub","context":fresh(),"command":command});
        if !kind.is_empty() {
            payload["kind"] = json!(kind);
        }
        serde_json::from_value::<Request>(payload).is_ok_and(|r| r.kind.accepts(&r.command).is_ok())
    };
    let chosen = json!({"type":"reviewTable","review":fresh(),"range":"A2:B2","table":1});
    let old = json!({"type":"review","review":fresh(),"range":"A2:B2","sheet":1});
    assert!(request("wordTable", chosen.clone()));
    assert!(!request("wordTable", old.clone()));
    assert!(request("", old));
    for kind in ["", "WordTable", "worker", "workbook"] {
        assert!(!request(kind, chosen.clone()));
    }
    for field in [
        "cells",
        "tableId",
        "path",
        "sheet",
        "dispatchId",
        "owner",
        "uri",
        "target",
        "content",
    ] {
        let mut wrong = chosen.clone();
        wrong[field] = json!("extra");
        assert!(!request("wordTable", wrong));
    }
    let read = json!({"type":"read","review":fresh(),"decision":fresh(),"privateOnly":true,"confirmed":true});
    assert!(request("wordTable", read.clone()));
    for field in ["review", "decision", "confirmed", "privateOnly"] {
        let mut wrong = read.clone();
        wrong.as_object_mut().unwrap().remove(field);
        assert!(!request("wordTable", wrong));
    }
    assert!(XLS.mark(json!({})).get("kind").is_none());
    assert_eq!(DOC.mark(json!({}))["kind"], "wordTable");
}

#[test]
fn r936_docx_pinned_qa_sample_does_not_widen_the_xlsx_picker_or_worker_permissions() {
    for (qa, id) in [
        (false, crate::QA_APP_ID),
        (true, "com.taomni.app"),
        (true, "com.taomni.app.qa-test"),
    ] {
        assert!(qa_sample(DOC, qa, id, || panic!("must not probe cache")).is_none());
    }
    let (_tmp, profile, path) = document();
    let cache = || Some(profile.parent().unwrap().to_owned());
    assert!(qa_sample(XLS, true, crate::QA_APP_ID, cache).is_none());
    let pick = || qa_sample(DOC, true, crate::QA_APP_ID, cache).unwrap();
    assert!(source::Source::choose(&profile, pick(), 3, &|| true).is_err());
    assert!(public_projection::PublicFile::new(&profile, path.clone(), 3, &|| true).is_err());
    let src = source::Source::choose_kind(&profile, pick(), 3, &|| true, DOC).unwrap();
    assert_eq!((src.size(), src.digest.as_str()), DOC.sample());
    assert!(src.sheets.is_empty());
    assert!(src.range(1, "A1".into()).is_err());
    assert!(src.owner_range(2, "A1".into()).is_err());
    assert!(src.owner_range(1, "A1:C2".into()).is_err());
    let mut data = SAMPLE.to_vec();
    let central = data.windows(4).position(|v| v == b"PK\x01\x02").unwrap();
    data[10] ^= 1;
    data[central + 12] ^= 1;
    fs::write(&path, data).unwrap();
    assert!(viewer::word::inspect(&fs::read(&path).unwrap(), &|| true).is_ok());
    assert!(source::Source::choose_kind(&profile, pick(), 3, &|| true, DOC).is_err());
    assert!(src.read(&profile, &|| true).is_err());
}

#[test]
fn r936_docx_choice_pins_full_geometry_kind_identity_and_explicit_owner_decision() {
    let (_tmp, profile, path) = document();
    let mut t = choice(&profile, &path);
    let id = t.decision.get().unwrap().id.clone();
    t.confirm_format(DOC).unwrap();
    assert!(t.confirm_format(XLS).is_err());
    for (approval, private) in [(false, false), (false, true), (true, false)] {
        assert!(t.permitted(&id, approval, private).is_err());
    }
    assert!(t.permitted(&fresh(), true, true).is_err());
    let target = t.permitted(&id, true, true).unwrap();
    assert_eq!(
        target.describe(json!({})),
        json!({"table":{"index":1,"columns":2,"rows":2}})
    );
    let bytes = t.file().unwrap().read(&profile, &|| true).unwrap();
    let cells = target.project(&bytes, &|| true).unwrap();
    DOC.check_output(&cells, 3).unwrap();
    assert_eq!(
        cells.iter().map(|c| c.value.as_str()).collect::<Vec<_>>(),
        ["Pilot", "Ready"]
    );
    assert!(target.project(&bytes, &|| false).is_err());
    t.decision.get_mut().unwrap().reference = "A1".into();
    assert!(t.permitted(&id, true, true).is_err());
    let mut fresh_ticket = choice(&profile, &path);
    let d = fresh_ticket.decision.get_mut().unwrap();
    let other = d.id.clone();
    d.grid = Grid::Worksheet(viewer::Sheet {
        index: 1,
        name: "same".into(),
    });
    assert!(fresh_ticket.permitted(&other, true, true).is_err());
    let mut changed = choice(&profile, &path);
    changed.kind = XLS;
    assert!(changed.file().is_err());
    assert!(
        selected_source(&profile, &path)
            .read(&profile, &|| false)
            .is_err()
    );
    fs::rename(&path, path.with_extension("saved")).unwrap();
    copy(&path);
    assert!(t.file().unwrap().read(&profile, &|| true).is_err());
    assert!(t.file().unwrap().same_object().is_err());
}

#[test]
fn r936_docx_authorization_is_not_a_receipt_and_cannot_be_replayed_as_a_workbook_grant() {
    let (_tmp, profile, path) = document();
    let t = choice(&profile, &path);
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    assert!(access::save(&store, &t).is_err());
    t.transition(REVIEW, READING).unwrap();
    assert!(access::save(&store, &t).is_err());
    store.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    let at = access::save(&store, &t).unwrap();
    assert!(access::save(&store, &t).is_err());
    store.conn.execute_batch("COMMIT").unwrap();
    access::audit(&store, &t, at).unwrap();
    let row: (String, String) = store
        .conn
        .query_row(
            "SELECT policy,result FROM audit_log WHERE operation_id=?1",
            [&t.operation],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(row.0, "viewer.owner.word_table.v1");
    assert_eq!(
        row.1,
        json!({"action":"viewer.read_docx_table","desktopOnly":true,"egress":"no_llm_body"})
            .to_string()
    );
    assert!(store.events_since("g", 0, 20).unwrap().is_empty());
    assert!(access::audit(&store, &t, at - 1).is_err());
    store
        .conn
        .execute(
            "UPDATE audit_log SET policy='viewer.owner.workbook.v1' WHERE operation_id=?1",
            [&t.operation],
        )
        .unwrap();
    assert!(access::audit(&store, &t, at).is_err());
    store
        .conn
        .execute(
            "UPDATE audit_log SET policy=?2,decision='withdrawn' WHERE operation_id=?1",
            rusqlite::params![t.operation, row.0],
        )
        .unwrap();
    assert!(access::audit(&store, &t, at).is_err());
    store
        .conn
        .execute(
            "DELETE FROM audit_log WHERE operation_id=?1",
            [&t.operation],
        )
        .unwrap();
    assert!(access::audit(&store, &t, at).is_err());
}

#[test]
fn r936_docx_mixed_authority_or_dispatch_and_missing_private_profile_are_denied() {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let mut grant = GrantScope {
        actions: [access::WORD.into()].into_iter().collect(),
        permitted_destinations: ["local:desktop".into()].into_iter().collect(),
        permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
        worktree_root: None,
        vault_epoch: 1,
        expires_at_ms: now_ms() + 10000,
    };
    let blocked = |p: &AuthenticatedPrincipal, g: &GrantScope| {
        dispatch_has_public_code_egress(&store, p, g).unwrap()
    };
    assert!(!blocked(&owner, &grant));
    assert!(blocked(
        &AuthenticatedPrincipal::desktop_human("other", now_ms()),
        &grant
    ));
    assert!(blocked(
        &AuthenticatedPrincipal {
            role: PrincipalRole::Worker,
            ..owner.clone()
        },
        &grant
    ));
    assert!(blocked(
        &AuthenticatedPrincipal {
            dispatch_id: Some(fresh()),
            ..owner.clone()
        },
        &grant
    ));
    for other in [
        access::ACTION,
        "viewer.read_docx",
        "viewer.read_public_xlsx",
        "model.request",
    ] {
        grant.actions.insert(other.into());
        assert!(blocked(&owner, &grant));
        grant.actions.remove(other);
    }
    grant.worktree_root = Some("untrusted".into());
    assert!(blocked(&owner, &grant));
    grant.worktree_root = None;
    grant.permitted_destinations.insert("local".into());
    assert!(blocked(&owner, &grant));
    let service = OrchestrationService::open_in_memory("g").unwrap();
    for label in ["main", "other"] {
        let subscription = service.subscribe(label).unwrap();
        assert_eq!(subscription.settings["ownerWordTable"], false);
    }
}

#[test]
fn r936_docx_only_one_active_owner_format_clear_and_vault_revoke_unclaimed_results() {
    let (_tmp, profile, path) = document();
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let m = &service.local_workbook;
    let old = Arc::new(choice(&profile, &path));
    m.register(old.clone()).unwrap();
    assert!(m.register(Arc::new(ticket(XLS))).is_err());
    m.clear("sub", &old.context, Some(&old.id), XLS);
    m.clear("other", &old.context, None, DOC);
    assert!(old.live());
    m.clear("sub", &old.context, None, DOC);
    assert!(!old.live());
    let t = Arc::new(choice(&profile, &path));
    m.register(t.clone()).unwrap();
    let id = &t.decision.get().unwrap().id;
    let approved = t.permitted(id, true, true).unwrap();
    t.transition(REVIEW, READING).unwrap();
    let cells = approved.project(SAMPLE, &|| true).unwrap();
    *t.output.lock().unwrap() = Some(cells);
    t.transition(READING, READY).unwrap();
    assert!(t.permitted(id, true, true).is_err());
    assert!(m.get("sub", &t.context, &t.id, 4, 7).is_err());
    assert!(m.get("sub", &t.context, &t.id, 3, 8).is_err());
    m.clear("sub", &old.context, None, DOC);
    assert!(t.live());
    service.on_vault_locked(now_ms()).unwrap();
    assert!(t.output.lock().unwrap().is_none());
    assert!(t.target(id).is_err());
    assert!(t.transition(READY, VISIBLE).is_err());
}

#[test]
fn r936_docx_rejects_split_secrets_controls_active_markup_and_path_like_cells() {
    let make = |value: &str| viewer::Cell {
        address: "A1".into(),
        kind: viewer::Kind::Text,
        value: value.into(),
    };
    for bad in [
        "ab\u{202e}cd",
        "<img>",
        "https://example.invalid",
        "account@example.invalid",
        "登录密码",
        "dir/file",
        "ＡＢ",
        "p a s s w o r d",
        "A\x1b[3m",
    ] {
        assert!(DOC.check_output(&[make(bad)], 3).is_err());
    }
    for (a, b) in [
        ("pass", "word"),
        ("api", "key"),
        ("1234", "5678"),
        ("se", "cret"),
    ] {
        assert!(DOC.check_output(&[make(a), make(""), make(b)], 3).is_err());
    }
    DOC.check_output(&[make("商店"), make(""), make("London")], 3)
        .unwrap();
}

#[test]
#[ignore = "Hosted desktop filesystems only. Requires real link, directory and identity evidence."]
fn orchestration_native_word_table_rejects_aliases_and_same_content_parent_replacement() {
    let (_tmp, profile, path) = document();
    let t = choice(&profile, &path);
    let src = t.file().unwrap();
    let parent = path.parent().unwrap();
    let alias = parent.join("alias.docx");
    fs::hard_link(&path, &alias).unwrap();
    assert!(src.read(&profile, &|| true).is_err());
    fs::remove_file(&alias).unwrap();
    let t = choice(&profile, &path);
    let original = t.file().unwrap();
    let target = parent.with_file_name("retained");
    fs::rename(parent, &target).unwrap();
    fs::create_dir(parent).unwrap();
    copy(&path);
    assert!(original.read(&profile, &|| true).is_err());
    assert!(original.same_object().is_err());
    #[cfg(unix)]
    {
        let held = target.join("planning-notes.docx");
        let link = parent.join("symlink.docx");
        std::os::unix::fs::symlink(&held, &link).unwrap();
        assert!(
            source::Source::choose_kind(&profile, Selection::Native(link), 3, &|| true, DOC)
                .is_err()
        );
    }
    assert_eq!(fs::read(&path).unwrap(), SAMPLE);
    assert_eq!(
        fs::read(target.join("planning-notes.docx")).unwrap(),
        SAMPLE
    );
}
