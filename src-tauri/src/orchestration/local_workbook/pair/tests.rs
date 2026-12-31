//! Only disposable metadata on test-owned paths. No dialog, Worker or live account.
use super::*;
use crate::orchestration::{
    contract::{AuthenticatedPrincipal, PrincipalRole},
    domain_auth::dispatch_has_public_code_egress,
    policy::{GrantScope, SensitivityLabel},
    store::OrchestrationStore,
};
use std::{fs, time::UNIX_EPOCH};

const PAIR: Format = Format::FilePair;

fn make(path: &Path, size: u64, stamp: u64) {
    let temp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    temp.as_file().set_len(size).unwrap();
    temp.as_file()
        .set_modified(UNIX_EPOCH + Duration::from_millis(stamp))
        .unwrap();
    temp.persist_noclobber(path).unwrap();
}

struct Case {
    _tmp: tempfile::TempDir,
    profile: PathBuf,
    paths: [PathBuf; 2],
}
impl Case {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let profile = root.join("profile");
        let folder = root.join("agent-owner-file-pair");
        fs::create_dir(&profile).unwrap();
        fs::create_dir(&folder).unwrap();
        let paths = SAMPLE.map(|name| folder.join(name));
        make(&paths[0], 11, 1704067200000);
        make(&paths[1], 20, 1704153600000);
        Self {
            _tmp: temp,
            profile,
            paths,
        }
    }
    fn select(&self) -> Selection {
        let mut input = self.paths.clone();
        input.reverse();
        Selection::choose(&self.profile, Input::Picker(input), 3).unwrap()
    }
    fn ticket(&self) -> Ticket {
        let t = Ticket::new(7, "owner".into(), fresh(), 3, Weak::new(), PAIR);
        assert!(t.pair.set(self.select()).is_ok());
        t.transition(PICKER, CHOICE).unwrap();
        t
    }
}

fn approved(t: &Ticket) -> String {
    let decision = t.prepare_pair().unwrap()["decision"]
        .as_str()
        .unwrap()
        .to_owned();
    t.approve_pair(&decision, true, true).unwrap();
    decision
}

fn ready(t: &Ticket) -> String {
    let decision = approved(t);
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    store.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    let stamp = access::save(&store, t).unwrap();
    store.conn.execute_batch("COMMIT").unwrap();
    t.authorized.set(stamp).unwrap();
    access::audit(&store, t, stamp).unwrap();
    t.transition(READING, READY).unwrap();
    decision
}

fn command(input: Value) -> Command {
    serde_json::from_value(input).unwrap()
}

#[test]
fn r1496_pair_requires_an_explicit_kind_and_exclusive_typed_commands() {
    for data in [
        json!({"type":"choosePair"}),
        json!({"type":"reviewPair","review":fresh()}),
        json!({"type":"comparePair","review":fresh(),"decision":fresh(),"confirmed":true,"privateOnly":true}),
        json!({"type":"revealPair","review":fresh(),"decision":fresh()}),
        json!({"type":"checkPair","review":fresh(),"decision":null,"visible":false}),
    ] {
        let cmd = command(data);
        assert!(PAIR.accepts(&cmd).is_ok());
        for kind in [Format::default(), Format::Csv, Format::WordTable] {
            assert!(kind.accepts(&cmd).is_err());
        }
    }
    for cmd in [
        json!({"type":"choose"}),
        json!({"type":"read","review":fresh(),"decision":fresh(),"confirmed":true,"privateOnly":true}),
        json!({"type":"reviewCsv","review":fresh(),"range":"A1"}),
        json!({"type":"check","review":fresh()}),
        json!({"type":"reveal","review":fresh(),"decision":fresh()}),
    ] {
        assert!(PAIR.accepts(&command(cmd)).is_err());
    }
    assert!(
        PAIR.accepts(&command(json!({"type":"clear","review":null})))
            .is_ok()
    );
    assert_eq!(PAIR.mark(json!({})), json!({"kind":"filePair"}));
    let request: Request =
        serde_json::from_value(json!({"generation":"g","subscriptionId":"owner",
        "context":fresh(),"command":{"type":"choosePair"}}))
        .unwrap();
    assert!(request.kind.accepts(&request.command).is_err());
}

#[test]
fn r1496_pair_rejects_caller_supplied_paths_content_and_forged_flags() {
    for cmd in [
        json!({"type":"choosePair","files":["x","y"]}),
        json!({"type":"reviewPair","review":fresh(),"name":"x"}),
        json!({"type":"comparePair","decision":fresh(),"review":fresh(),"confirmed":true}),
        json!({"type":"comparePair","decision":fresh(),"review":fresh(),"privateOnly":true,"confirmed":1}),
        json!({"type":"revealPair","review":fresh(),"decision":fresh(),"worker":"w"}),
        json!({"type":"checkPair","review":fresh(),"decision":null,"visible":false,"sizeBytes":"4"}),
    ] {
        assert!(serde_json::from_value::<Command>(cmd).is_err());
    }
}

#[test]
fn r1496_pair_filters_extension_aliases_reserved_and_sensitive_names() {
    for name in [
        "file.TXT",
        "Draft v1.md",
        "A_1.csv",
        "A-2.pdf",
        "letter.docx",
        "book.xlsx",
        "Back up.zip",
        "icon.png",
    ] {
        assert!(safe_name(name, 3), "{name}");
    }
    for name in [
        "A",
        "a.tar.gz",
        "a..pdf",
        "=X.pdf",
        ".hidden.txt",
        "a.TXT:tag",
        "a.txt/../y.txt",
        "A\u{202e}.txt",
        "foo\tbar.csv",
        "plan.csv.exe",
        "Lpt1.txt",
        "COM9.md",
        "tokenX.md",
        "id_rsa.txt",
        "prIvate KEY.zip",
        "ab12484456.txt",
        "ccc.cookie.csv",
        "a@z.txt",
        "@a.txt",
    ] {
        assert!(!safe_name(name, 3), "{name}");
    }
}

#[test]
fn r1496_pair_requires_two_distinct_normal_files_in_one_exact_folder() {
    let c = Case::new();
    let [a, b] = c.paths.clone();
    let parent = a.parent().unwrap();
    for other in [
        a.clone(),
        parent.join("Alpha.csv"),
        c.profile.join("beta.csv"),
        PathBuf::from(format!(
            "{}{}.{}beta.csv",
            parent.display(),
            std::path::MAIN_SEPARATOR,
            std::path::MAIN_SEPARATOR
        )),
        parent.join("../beta.csv"),
        PathBuf::from("beta.csv"),
    ] {
        assert!(split([a.clone(), other], 3).is_err());
    }
    let (_, names) = split([b, a], 3).unwrap();
    assert_eq!(names, SAMPLE.map(str::to_owned));
}

#[test]
fn r1496_pair_refuses_profile_paths_missing_members_and_directories() {
    let c = Case::new();
    let file = c.profile.join("alpha.csv");
    let other = c.profile.join("beta.csv");
    make(&file, 1, 1704067200000);
    make(&other, 2, 1704067200000);
    assert!(Selection::choose(&c.profile, Input::Picker([file, other]), 3).is_err());
    let other = c.paths[0].with_file_name("absent.txt");
    let input = || Input::Picker([c.paths[0].clone(), other.clone()]);
    assert!(Selection::choose(&c.profile, input(), 3).is_err());
    fs::create_dir(&other).unwrap();
    assert!(Selection::choose(&c.profile, input(), 3).is_err());
}

#[test]
fn r1496_pair_qa_requires_its_exact_bundle_and_pinned_fixture_metadata() {
    assert!(
        sample(false, crate::QA_APP_ID, || panic!())
            .unwrap()
            .is_none()
    );
    assert!(
        sample(true, "com.taomni.app", || panic!())
            .unwrap()
            .is_none()
    );
    assert!(sample(true, crate::QA_APP_ID, || None).is_err());
    let c = Case::new();
    let input = || {
        sample(true, crate::QA_APP_ID, || {
            c.profile.parent().map(Path::to_owned)
        })
        .unwrap()
        .unwrap()
    };
    let pair = Selection::choose(&c.profile, input(), 3).unwrap();
    assert!(pair.initial.sample());
    fs::write(&c.paths[1], b"x").unwrap();
    assert!(Selection::choose(&c.profile, input(), 3).is_err());
    assert!(pair.verify(&c.profile).is_err());
}

#[test]
fn r1496_pair_cannot_load_document_bytes_or_enter_worksheet_authorization() {
    let c = Case::new();
    let t = c.ticket();
    assert!(
        source::Source::choose_kind(
            &c.profile,
            super::super::Selection::Native(c.paths[0].clone()),
            3,
            &|| panic!("must not invoke a byte reader"),
            PAIR
        )
        .is_err()
    );
    assert!(PAIR.check_output(&[], 3).is_err());
    assert!(t.file().is_err());
    for kind in [Format::Workbook, Format::Csv, Format::WordTable] {
        assert!(t.confirm_format(kind).is_err());
    }
    t.confirm_format(PAIR).unwrap();
    let review = t.prepare_pair().unwrap();
    assert!(
        t.permitted(review["decision"].as_str().unwrap(), true, true)
            .is_err()
    );
    assert!(t.decision.get().is_none());
    assert!(t.output.lock().unwrap().is_none());
}

#[test]
fn r1496_pair_main_without_the_live_vault_registry_cannot_offer_the_action() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    for label in ["main", "other"] {
        let sub = service.subscribe(label).unwrap();
        assert_eq!(sub.settings["ownerFilePair"], false);
        assert!(!sub.capabilities.iter().any(|v| v == "fs.ownerFilePair"));
    }
}

#[test]
fn r1496_pair_mixed_scopes_workers_and_secondary_windows_fail() {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let mut scope = GrantScope {
        actions: [access::PAIR.into()].into_iter().collect(),
        permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
        permitted_destinations: ["local:desktop".into()].into_iter().collect(),
        worktree_root: None,
        expires_at_ms: now_ms() + 5000,
        vault_epoch: 3,
    };
    let denied = |who: &AuthenticatedPrincipal, grant: &GrantScope| {
        dispatch_has_public_code_egress(&store, who, grant).unwrap()
    };
    assert!(!denied(&owner, &scope));
    assert!(denied(
        &AuthenticatedPrincipal::desktop_human("other", now_ms()),
        &scope
    ));
    assert!(denied(
        &AuthenticatedPrincipal {
            role: PrincipalRole::Worker,
            ..owner.clone()
        },
        &scope
    ));
    assert!(denied(
        &AuthenticatedPrincipal {
            dispatch_id: Some(fresh()),
            ..owner.clone()
        },
        &scope
    ));
    for action in ["fs.stat", "fs.list", access::CSV, "model.request"] {
        scope.actions.insert(action.to_owned());
        assert!(denied(&owner, &scope));
        scope.actions.remove(action);
    }
    scope.permitted_labels.insert(SensitivityLabel::Public);
    assert!(denied(&owner, &scope));
    scope.permitted_labels.remove(&SensitivityLabel::Public);
    scope.permitted_destinations.insert("local".into());
    assert!(denied(&owner, &scope));
}

#[test]
fn r1496_pair_binds_decision_to_original_ordered_names_and_explicit_consent() {
    let c = Case::new();
    let t = c.ticket();
    t.phase_pair(None, false).unwrap();
    let review = t.prepare_pair().unwrap();
    let id = review["decision"].as_str().unwrap();
    assert_eq!(
        review,
        json!({"review":t.id,"context":t.context,"decision":id,
        "names":["alpha.csv","beta.csv"],"expiresAtMs":t.expires()})
    );
    assert!(t.prepare_pair().is_err());
    assert!(t.phase_pair(None, false).is_err());
    t.phase_pair(Some(id), false).unwrap();
    assert!(t.phase_pair(Some(id), true).is_err());
    for (confirmed, private) in [(false, false), (false, true), (true, false)] {
        assert!(t.approve_pair(id, confirmed, private).is_err());
    }
    assert!(t.approve_pair(&fresh(), true, true).is_err());
    assert!(c.ticket().approve_pair(id, true, true).is_err());
    t.approve_pair(id, true, true).unwrap();
    assert!(t.approve_pair(id, true, true).is_err());
    assert!(t.release_pair(id).is_err());
}

#[test]
fn r1496_pair_projects_each_approved_size_and_time_exactly_once() {
    let c = Case::new();
    let t = c.ticket();
    let id = ready(&t);
    assert!(t.release_pair(&fresh()).is_err());
    let value = t.release_pair(&id).unwrap();
    assert_eq!(
        value,
        json!({"context":t.context,"review":t.id,"decision":id,
        "expiresAtMs":t.expires(),"comparison":{"files":[
            {"name":"alpha.csv","sizeBytes":"11","modifiedAtMs":1704067200000_i64},
            {"name":"beta.csv","sizeBytes":"20","modifiedAtMs":1704153600000_i64}],
            "differenceBytes":"9","larger":"second","later":"second"}})
    );
    t.phase_pair(Some(&id), true).unwrap();
    assert!(t.phase_pair(Some(&id), false).is_err());
    assert!(t.release_pair(&id).is_err());
    assert!(t.authorized.get().is_some());
}

#[test]
fn r1496_pair_audits_one_confidential_approval_without_file_metadata_or_events() {
    let c = Case::new();
    let t = c.ticket();
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    store.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(access::save(&store, &t).is_err());
    let _id = approved(&t);
    let stamp = access::save(&store, &t).unwrap();
    assert!(access::save(&store, &t).is_err());
    store.conn.execute_batch("COMMIT").unwrap();
    let recorded: (String, String) = store
        .conn
        .query_row(
            "SELECT policy,result FROM audit_log WHERE operation_id=?1",
            [&t.operation],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(recorded.0, "fs.owner.file_pair.v1");
    assert_eq!(
        recorded.1,
        json!({"action":"fs.compare_file_metadata","desktopOnly":true,"egress":"no_llm_body"})
            .to_string()
    );
    assert!(store.events_since("g", 0, 20).unwrap().is_empty());
    access::audit(&store, &t, stamp).unwrap();
    assert!(access::audit(&store, &t, stamp - 1).is_err());
    store
        .conn
        .execute(
            "UPDATE audit_log SET policy='viewer.owner.csv_range.v1' WHERE operation_id=?1",
            [&t.operation],
        )
        .unwrap();
    assert!(access::audit(&store, &t, stamp).is_err());
}

#[test]
fn r1496_pair_wrong_subscription_epoch_or_cancelled_picker_cannot_claim() {
    let c = Case::new();
    let manager = Manager::default();
    let t = Arc::new(c.ticket());
    manager.register(t.clone()).unwrap();
    for (sub, epoch, renderer) in [("x", 3, 7), ("owner", 4, 7), ("owner", 3, 8)] {
        assert!(
            manager
                .get(sub, &t.context, &t.id, epoch, renderer)
                .is_err()
        );
    }
    manager.clear("owner", &t.context, Some(&t.id), Format::WordTable);
    manager.clear("other", &t.context, Some(&t.id), PAIR);
    assert!(t.live());
    let id = ready(&t);
    manager.clear("owner", &t.context, None, PAIR);
    assert!(t.release_pair(&id).is_err());
    let late = c.ticket();
    manager.clear("owner", &late.context, None, PAIR);
    assert!(manager.register(Arc::new(late)).is_err());
}

#[test]
fn r1496_pair_vault_lock_timeout_and_conflicting_formats_block_release() {
    let c = Case::new();
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let manager = &service.local_workbook;
    let mut expired = c.ticket();
    expired.until = Instant::now();
    assert!(manager.register(Arc::new(expired)).is_err());
    let t = Arc::new(c.ticket());
    manager.register(t.clone()).unwrap();
    let conflict = Ticket::new(7, "owner".into(), fresh(), 3, Weak::new(), Format::Csv);
    assert!(manager.register(Arc::new(conflict)).is_err());
    let id = ready(&t);
    service.on_vault_locked(now_ms()).unwrap();
    assert!(t.release_pair(&id).is_err());
    assert!(manager.get("owner", &t.context, &t.id, 3, 7).is_err());
}

#[test]
fn r1496_pair_either_file_changing_invalidates_the_entire_comparison() {
    for index in [0, 1] {
        let c = Case::new();
        let t = c.ticket();
        let pair = t.pair_target().unwrap();
        pair.verify(&c.profile).unwrap();
        fs::write(&c.paths[index], b"new").unwrap();
        assert!(pair.verify(&c.profile).is_err());
    }
}

#[test]
#[ignore = "Hosted only: test-owned local filesystem, no real user data"]
fn orchestration_native_owner_file_pair_rejects_same_stamp_replacements_aliases_and_parent_swaps() {
    for index in [0, 1] {
        let c = Case::new();
        let pair = c.select();
        fs::rename(&c.paths[index], c.paths[index].with_file_name("kept.csv")).unwrap();
        make(
            &c.paths[index],
            [11, 20][index],
            [1704067200000, 1704153600000][index],
        );
        assert!(pair.verify(&c.profile).is_err());
    }
    let c = Case::new();
    let pair = c.select();
    let parent = c.paths[0].parent().unwrap();
    fs::hard_link(&c.paths[0], parent.join("linked.csv")).unwrap();
    assert!(pair.verify(&c.profile).is_err());
    assert!(Selection::choose(&c.profile, Input::Picker(c.paths.clone()), 3).is_err());
    let c = Case::new();
    let pair = c.select();
    let parent = c.paths[0].parent().unwrap();
    fs::rename(parent, parent.with_file_name("previous")).unwrap();
    fs::create_dir(parent).unwrap();
    make(&c.paths[0], 11, 1704067200000);
    make(&c.paths[1], 20, 1704153600000);
    assert!(pair.verify(&c.profile).is_err());
    #[cfg(unix)]
    {
        let c = Case::new();
        let pair = c.select();
        let target = c.paths[0].with_file_name("moved.csv");
        fs::rename(&c.paths[0], &target).unwrap();
        std::os::unix::fs::symlink(target, &c.paths[0]).unwrap();
        assert!(pair.verify(&c.profile).is_err());
        assert!(Selection::choose(&c.profile, Input::Picker(c.paths.clone()), 3).is_err());
    }
}
