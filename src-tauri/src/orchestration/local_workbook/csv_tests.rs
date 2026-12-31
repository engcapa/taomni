//! No dialogs or external data. Construct only throwaway UTF-8 tables.
use super::*;
use crate::orchestration::{
    contract::{AuthenticatedPrincipal, PrincipalRole},
    domain_auth::dispatch_has_public_code_egress,
    policy::{GrantScope, SensitivityLabel},
    store::OrchestrationStore,
};
use std::{fs, io::Write};

const CSV: Format = Format::Csv;
const SAMPLE: &str = concat!(
    "\u{feff}Region,Plan,Count,Flag\r\n",
    "North,\"Red, blue\r\nPlum\",07,\r\n",
    "South,\"Say \"\"Hi\"\"\",南方,OK\r\n",
    "West,Orchard,43,Beta\r\n"
);

fn create(path: &Path, data: &[u8]) {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    file.write_all(data).unwrap();
    file.persist_noclobber(path).unwrap();
}

fn paths() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let profile = root.join("profile");
    let folder = root.join("agent-owner-csv");
    fs::create_dir(&profile).unwrap();
    fs::create_dir(&folder).unwrap();
    let path = folder.join("orchard.csv");
    create(&path, SAMPLE.as_bytes());
    (temp, profile, path)
}

fn select_csv(profile: &Path, path: &Path) -> source::Source {
    source::Source::choose_kind(profile, Selection::Native(path.into()), 3, &|| true, CSV).unwrap()
}

fn ticket(profile: &Path, path: &Path) -> Ticket {
    let t = Ticket::new(7, "owner".into(), fresh(), 3, Weak::new(), CSV);
    let chosen = select_csv(profile, path);
    let selected = chosen.owner_range(1, "B2:D3".into()).unwrap();
    assert!(t.source.set(chosen).is_ok());
    t.transition(PICKER, CHOICE).unwrap();
    assert!(t.decision.set(selected).is_ok());
    t.transition(CHOICE, REVIEW).unwrap();
    t
}

#[test]
fn r1426_csv_requires_own_protocol_and_never_accepts_paths_sheet_or_table_ids() {
    let review = fresh();
    let accepts = |kind: &str, command: Value| {
        let mut payload =
            json!({"generation":"g","context":fresh(),"subscriptionId":"owner","command":command});
        if !kind.is_empty() {
            payload["kind"] = json!(kind);
        }
        serde_json::from_value::<Request>(payload).is_ok_and(|r| r.kind.accepts(&r.command).is_ok())
    };
    let valid = json!({"type":"reviewCsv","review":review,"range":"B2:D3"});
    assert!(accepts("csv", valid.clone()));
    for kind in ["", "CSV", "workbook", "wordTable", "publicCsv"] {
        assert!(!accepts(kind, valid.clone()));
    }
    for extra in [
        "sheet",
        "table",
        "header",
        "column",
        "delimiter",
        "path",
        "dispatchId",
        "cells",
        "uri",
    ] {
        let mut forged = valid.clone();
        forged[extra] = json!(1);
        assert!(!accepts("csv", forged));
    }
    assert!(!accepts(
        "csv",
        json!({"type":"review","review":review,"sheet":1,"range":"B2:D3"})
    ));
    assert!(!accepts(
        "csv",
        json!({"type":"reviewTable","review":review,"table":1,"range":"B2:D3"})
    ));
    assert_eq!(
        CSV.mark(json!({"cancelled":true})),
        json!({"kind":"csv","cancelled":true})
    );
    assert!(!accepts(
        "csv",
        json!({"type":"choose","file":"sample.csv"})
    ));
}

#[test]
fn r1426_csv_specific_fixture_is_qa_only_and_neither_public_projection_can_open_it() {
    for (active, id) in [
        (false, crate::QA_APP_ID),
        (true, "com.taomni.app"),
        (true, "other"),
    ] {
        assert!(qa_sample(CSV, active, id, || panic!("must not probe")).is_none());
    }
    let (_tmp, profile, path) = paths();
    let pick = || {
        qa_sample(CSV, true, crate::QA_APP_ID, || {
            Some(profile.parent().unwrap().to_owned())
        })
        .unwrap()
    };
    let src = source::Source::choose_kind(&profile, pick(), 3, &|| true, CSV).unwrap();
    assert_eq!((src.size(), src.digest.as_str()), CSV.sample());
    assert!(src.tables.is_empty() && src.sheets.is_empty());
    assert!(src.range(1, "A1".into()).is_err());
    assert!(src.owner_range(2, "A1".into()).is_err());
    assert!(src.owner_range(1, "A1:E2".into()).is_err());
    assert!(public_projection::PublicFile::new(&profile, path.clone(), 3, &|| true).is_err());
    assert!(
        public_projection::PublicFile::word_table(&profile, path.clone(), 3, &|| true).is_err()
    );
    fs::write(&path, SAMPLE.replace("West", "East")).unwrap();
    assert!(source::Source::choose_kind(&profile, pick(), 3, &|| true, CSV).is_err());
    assert!(src.read(&profile, &|| true).is_err());
}

#[test]
fn r1426_csv_decision_binds_original_rectangle_layout_and_private_consent() {
    let (_tmp, profile, path) = paths();
    let mut t = ticket(&profile, &path);
    let id = t.decision.get().unwrap().id.clone();
    t.confirm_format(CSV).unwrap();
    assert!(t.confirm_format(Format::Workbook).is_err());
    assert!(t.confirm_format(Format::WordTable).is_err());
    for (yes, private) in [(false, false), (true, false), (false, true)] {
        assert!(t.permitted(&id, yes, private).is_err());
    }
    assert!(t.permitted(&fresh(), true, true).is_err());
    let approved = t.permitted(&id, true, true).unwrap();
    assert_eq!(
        approved.describe(json!({})),
        json!({"layout":{"rows":4,"columns":4,"bom":true,"endings":"crlf","maxLines":2}})
    );
    let bytes = t.file().unwrap().read(&profile, &|| true).unwrap();
    let cells = approved.project(&bytes, &|| true).unwrap();
    CSV.check_output(&cells, 3).unwrap();
    assert_eq!(
        cells
            .iter()
            .map(|c| (c.address.as_str(), c.value.as_str()))
            .collect::<Vec<_>>(),
        [
            ("B2", "Red, blue\nPlum"),
            ("C2", "07"),
            ("D2", ""),
            ("B3", "Say \"Hi\""),
            ("C3", "南方"),
            ("D3", "OK")
        ]
    );
    assert!(approved.project(&bytes, &|| false).is_err());
    t.decision.get_mut().unwrap().reference = "A1".into();
    assert!(t.permitted(&id, true, true).is_err());
    let mut t = ticket(&profile, &path);
    let id = t.decision.get().unwrap().id.clone();
    t.source.get_mut().unwrap().layout = Some(viewer::csv::inspect(b"A,B\nC,D", &|| true).unwrap());
    assert!(t.permitted(&id, true, true).is_err());
}

#[test]
fn r1426_csv_missing_lease_worker_and_mixed_grants_do_not_enable_owner_reads() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    for label in ["main", "other"] {
        let sub = service.subscribe(label).unwrap();
        assert_eq!(sub.settings["ownerCsvRange"], false);
        assert!(!sub.capabilities.iter().any(|v| v == "viewer.ownerCsvRange"));
    }
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let mut grant = GrantScope {
        actions: [access::CSV.into()].into_iter().collect(),
        permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
        permitted_destinations: ["local:desktop".into()].into_iter().collect(),
        worktree_root: None,
        expires_at_ms: now_ms() + 10000,
        vault_epoch: 3,
    };
    let blocked = |principal: &AuthenticatedPrincipal, g: &GrantScope| {
        dispatch_has_public_code_egress(&store, principal, g).unwrap()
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
    for other in [access::ACTION, access::WORD, "viewer.read", "model.request"] {
        grant.actions.insert(other.into());
        assert!(blocked(&owner, &grant));
        grant.actions.remove(other);
    }
    grant.permitted_destinations.insert("local".into());
    assert!(blocked(&owner, &grant));
}

#[test]
fn r1426_csv_authorization_audit_is_exact_once_and_excludes_private_content() {
    let (_tmp, profile, path) = paths();
    let t = ticket(&profile, &path);
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    t.transition(REVIEW, READING).unwrap();
    assert!(access::save(&store, &t).is_err());
    store.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    let at = access::save(&store, &t).unwrap();
    assert!(access::save(&store, &t).is_err());
    store.conn.execute_batch("COMMIT").unwrap();
    access::audit(&store, &t, at).unwrap();
    let recorded: (String, String) = store
        .conn
        .query_row(
            "SELECT policy, result FROM audit_log WHERE operation_id=?1",
            [&t.operation],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(recorded.0, "viewer.owner.csv_range.v1");
    assert_eq!(
        recorded.1,
        json!({"action":"viewer.read_csv_range","desktopOnly":true,"egress":"no_llm_body"})
            .to_string()
    );
    assert!(store.events_since("g", 0, 20).unwrap().is_empty());
    assert!(access::audit(&store, &t, at - 1).is_err());
    store
        .conn
        .execute(
            "UPDATE audit_log SET policy='viewer.owner.word_table.v1' WHERE operation_id=?1",
            [&t.operation],
        )
        .unwrap();
    assert!(access::audit(&store, &t, at).is_err());
}

#[test]
fn r1426_csv_clear_expiry_renderer_change_and_lock_revoke_one_shot_results() {
    let (_tmp, profile, path) = paths();
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let m = &service.local_workbook;
    let mut old = ticket(&profile, &path);
    old.until = Instant::now();
    assert!(m.register(Arc::new(old)).is_err());
    let old = Arc::new(ticket(&profile, &path));
    m.register(old.clone()).unwrap();
    m.clear("owner", &old.context, Some(&old.id), Format::WordTable);
    m.clear("foreign", &old.context, Some(&old.id), CSV);
    assert!(old.live());
    m.clear("owner", &old.context, Some(&old.id), CSV);
    assert!(!old.live());
    let t = Arc::new(ticket(&profile, &path));
    m.register(t.clone()).unwrap();
    let id = &t.decision.get().unwrap().id;
    let selected = t.permitted(id, true, true).unwrap();
    t.transition(REVIEW, READING).unwrap();
    *t.output.lock().unwrap() = Some(selected.project(SAMPLE.as_bytes(), &|| true).unwrap());
    t.transition(READING, READY).unwrap();
    for (sub, epoch, renderer) in [("owner", 4, 7), ("other", 3, 7), ("owner", 3, 8)] {
        assert!(m.get(sub, &t.context, &t.id, epoch, renderer).is_err());
    }
    assert!(t.permitted(id, true, true).is_err());
    assert!(t.live());
    service.on_vault_locked(now_ms()).unwrap();
    assert!(t.output.lock().unwrap().is_none());
    assert!(t.transition(READY, VISIBLE).is_err());
    assert!(t.target(id).is_err());
}

#[test]
fn r1426_csv_no_split_secrets_forged_types_or_active_payloads_pass_output_validation() {
    let cell = |v: &str| viewer::Cell {
        address: "A1".into(),
        value: v.to_owned(),
        kind: if v.is_empty() {
            viewer::Kind::Blank
        } else {
            viewer::Kind::Text
        },
    };
    for bad in [
        "=cmd",
        " +1",
        "＜script＞",
        "file:///etc",
        "www.site",
        "s e c r e t",
        "密钥",
        "A\u{2067}",
    ] {
        assert!(CSV.check_output(&[cell(bad)], 3).is_err(), "{bad}");
    }
    for bad in [
        ["cre", "den", "tial"],
        ["a", "pi", "key"],
        ["pass", "-", "word"],
        ["12", "345", "6789"],
    ] {
        let cs = bad.map(cell);
        assert!(CSV.check_output(&cs, 3).is_err());
    }
    let mut wrong_type = cell("007");
    wrong_type.kind = viewer::Kind::Number;
    assert!(CSV.check_output(&[wrong_type], 3).is_err());
    CSV.check_output(&[cell(""), cell("Fruit"), cell("青山")], 3)
        .unwrap();
}

#[test]
#[ignore = "Hosted only: native link and replacement evidence."]
fn orchestration_native_owner_csv_rejects_aliases_replacements_and_unselected_edits() {
    let (_tmp, profile, path) = paths();
    let src = select_csv(&profile, &path);
    let alias = path.with_file_name("alias.csv");
    fs::hard_link(&path, &alias).unwrap();
    assert!(src.read(&profile, &|| true).is_err());
    fs::remove_file(alias).unwrap();
    let src = select_csv(&profile, &path);
    let old = path.with_file_name("saved.csv");
    fs::rename(&path, &old).unwrap();
    create(&path, SAMPLE.as_bytes());
    assert!(src.read(&profile, &|| true).is_err());
    assert!(src.same_object().is_err());
    let src = select_csv(&profile, &path);
    let folder = path.parent().unwrap();
    let saved = folder.with_file_name("saved");
    fs::rename(folder, &saved).unwrap();
    fs::create_dir(folder).unwrap();
    create(&path, SAMPLE.as_bytes());
    assert!(src.read(&profile, &|| true).is_err());
    let src = select_csv(&profile, &path);
    fs::write(&path, SAMPLE.replace("West", "East")).unwrap();
    assert!(src.read(&profile, &|| true).is_err());
    #[cfg(unix)]
    {
        let link = folder.join("alias.csv");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(
            source::Source::choose_kind(&profile, Selection::Native(link), 3, &|| true, CSV)
                .is_err()
        );
    }
    assert_eq!(
        fs::read(saved.join("orchard.csv")).unwrap(),
        SAMPLE.as_bytes()
    );
}

#[test]
fn r1623_validate_all_lines_and_private_markers_across_the_entire_selection() {
    let text = |value: &str| viewer::Cell {
        address: "B2".to_string(),
        value: value.to_owned(),
        kind: viewer::Kind::Text,
    };
    for format in [Format::Workbook, Format::WordTable] {
        assert!(format.check_output(&[text("Blue\nPlum")], 3).is_err());
    }
    CSV.check_output(&[text("Blue\nPlum"), text("南方\n07")], 3)
        .unwrap();
    for value in [
        "Blue\r\nPlum",
        "Blue\n\nPlum",
        "A\n=1",
        "pass\nword",
        "A\n密\n钥",
        "A\n -1",
        "Blue\nPlum\nA\nB\nC",
        "Blue\nPlum\u{2028}",
    ] {
        assert!(CSV.check_output(&[text(value)], 3).is_err(), "{value:?}");
    }
    for cols in [
        ["a\np", "i", "k\ney"],
        ["12\n3", "4\n5", "678"],
        ["cr\ne", "den", "ti\nal"],
    ] {
        assert!(CSV.check_output(&cols.map(text), 3).is_err());
    }
}
