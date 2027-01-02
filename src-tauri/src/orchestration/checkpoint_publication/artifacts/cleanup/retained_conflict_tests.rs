//! Synthetic index and object images with the actual owner call,
//! durable private evidence and disposable Agent SQLite profile.
use super::recovery::{boundary, create, object_path, oid, private, wrap};
use super::*;

const BASE: &[u8] = b"original";
const OURS: &[u8] = b"sensitive local version";
const THEIRS: &[u8] = b"sensitive remote version";

fn stages(format: u8) -> Vec<u8> {
    stages_with(format, [BASE, OURS, THEIRS])
}

fn stages_with(format: u8, [base, ours, theirs]: [&[u8]; 3]) -> Vec<u8> {
    let mut data = b"DIRC\0\0\0\0\0\0\0\0".to_vec();
    data[7] = format;
    let mut prior = String::new();
    for (key, side, bytes, executable) in [
        ("added", 2u16, ours, false),
        ("added", 3, theirs, false),
        ("guide.txt", 1, base, false),
        ("guide.txt", 2, base, true),
        ("guide.txt", 3, theirs, false),
        ("missing", 1, base, false),
        ("missing", 2, ours, false),
        ("removed", 1, base, false),
        ("removed", 3, theirs, false),
        ("tracked", 0, base, false),
    ] {
        data[11] += 1;
        let row = index_bytes(bytes, executable);
        data.extend_from_slice(&row[12..72]);
        let skip = side == 0 && format == 3;
        let bits = (side << 12) | (key.len() as u16) | if skip { 0x4000 } else { 0 };
        data.extend_from_slice(&bits.to_be_bytes());
        if skip {
            data.extend_from_slice(&[0x40, 0]);
        }
        if format == 4 && key == prior {
            data.extend_from_slice(&[0, 0]);
        } else {
            if format == 4 {
                data.push(prior.len() as u8);
            }
            data.extend_from_slice(key.as_bytes());
            data.push(0);
            if format != 4 {
                while !(data.len() - 12).is_multiple_of(8) {
                    data.push(0);
                }
            }
        }
        prior = key.to_owned();
    }
    let sum = Sha1::digest(&data);
    data.extend_from_slice(&sum);
    data
}
fn unsealed(format: u8, bad_object: bool) -> Fixture {
    let f = original();
    let base = f._temp.path().canonicalize().unwrap();
    private_root(&base, &f.origin.repo.common);
    private(&f.origin.checkout, 0o700);
    private(&f.origin.checkout.join("guide.txt"), 0o600);
    put(&f, &stages(format));
    for raw in [BASE, OURS, THEIRS] {
        let leaf = object_path(&f, raw);
        assert!(leaf.starts_with(&base));
        let parent = leaf.parent().unwrap();
        fs::create_dir_all(parent).unwrap();
        private(parent, 0o700);
        private(parent.parent().unwrap(), 0o700);
        create(
            &leaf,
            &wrap(if bad_object && raw == OURS {
                THEIRS
            } else {
                raw
            }),
            0o400,
        );
    }
    f
}
fn bind(f: &Fixture) {
    let (mut before, _) = boundary(f, false);
    let (after, publication) = boundary(f, true);
    assert!(before.conflicted());
    assert!(before.pair(&after, publication));
    assert!(before.recovery_slot().is_none());
    let encoded = json!({"proof":before,"seal":"a".repeat(64)}).to_string();
    assert!(encoded.len() <= 512, "{}", encoded.len());
    f.owner
        .commit(|s| ledger::publish(s, &Entry::retained(s, ID)?, &before))
        .unwrap();
}
fn unresolved(f: &mut Fixture) {
    let mut value = f.state();
    value["stageHold"] = json!("unresolved");
    f.raw = value.to_string();
    f.owner
        .commit(|s| {
            Origin::forget(s, ID)?;
            s.conn
                .execute(
                    "UPDATE settings SET value_json=?1 WHERE key=?2",
                    params![f.raw, MARKER],
                )
                .unwrap();
            s.conn
                .execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
            SELECT json_extract(value_json,'$.id'),'core:worktree','worktree.staging.hold.v1',
            'quarantined','unresolved',updated_at FROM settings WHERE key=?1",
                    [MARKER],
                )
                .unwrap();
            f.origin.record(s, ID, &f.raw, false)
        })
        .unwrap();
}
fn ready(format: u8) -> Fixture {
    let mut f = unsealed(format, false);
    bind(&f);
    unresolved(&mut f);
    f
}
fn subscriber(f: &Fixture) -> String {
    f.owner.subscribe("main").unwrap().subscription_id
}
fn op(sub: &str, action: Value) -> Value {
    json!({"type":"retainedConflicts","subscriptionId":sub,"action":action})
}
fn run(f: &Fixture, sub: &str, action: Value) -> Result<Value> {
    f.call("main", op(sub, action))
}
fn begin(f: &Fixture, sub: &str) -> Value {
    run(f, sub, json!({"type":"inspect","worktreeId":ID})).unwrap()
}
fn report(f: &Fixture, sub: &str) -> Value {
    let view = begin(f, sub);
    assert_eq!(view["status"], "inspection", "{view}");
    assert_eq!(view.as_object().unwrap().len(), 22);
    assert_eq!(view["subscriptionId"], sub);
    let request = confirm("compare", &view);
    let value = run(f, sub, request.clone()).unwrap();
    assert_eq!(value["status"], "conflictsReport", "{value}");
    assert_eq!(value.as_object().unwrap().len(), 19);
    assert_eq!(value["indexScope"], view["indexScope"]);
    assert_eq!(value["inspection"], view["review"]);
    assert_eq!(value["quarantined"], true);
    assert_eq!(value["gitStatusChecked"], false);
    assert!(value["review"].is_null());
    assert!(run(f, sub, request).is_err());
    for hidden in [
        "guide.txt",
        "MERGE_HEAD",
        "sensitive local",
        "sensitive remote",
        "private reason",
        TREE,
        REFERENCE,
        "worktree_path",
        "checkout",
        "index.lock",
        &hex::encode(oid(OURS)),
    ] {
        assert!(!value.to_string().contains(hidden), "{hidden}");
    }
    value
}

#[test]
fn r866_bound_multifile_conflicts_are_read_only_by_stage_and_never_issue_a_second_approval() {
    for format in [2, 3, 4] {
        let f = ready(format);
        let sub = subscriber(&f);
        let raw = f.state();
        let before = fs::read(path(&f)).unwrap();
        let value = report(&f, &sub);
        assert_eq!(
            value["indexScope"],
            json!({"recorded":true,"hold":"unresolved","limitBytes":131072,
             "conflicts":{"format":format,"records":10,"groups":4,"blobs":3,"mode":"index"}})
        );
        assert_eq!(
            value["entries"],
            json!([
                {"position":1,"role":"unmerged","base":"absent","ours":"indexOnly","theirs":"indexOnly"},
                {"position":2,"role":"unmerged","base":"unchanged","ours":"modeOnly","theirs":"contentOnly"},
                {"position":3,"role":"unmerged","base":"indexOnly","ours":"indexOnly","theirs":"absent"},
                {"position":4,"role":"unmerged","base":"indexOnly","ours":"absent","theirs":"indexOnly"},
                {"position":5,"role":if format==3{"skipped"}else{"ordinary"},"state":"indexOnly"},
            ])
        );
        let inspect = begin(&f, &sub);
        assert!(run(&f, &sub, confirm("keep", &inspect)).is_err());
        assert_eq!(start(&f)["status"], "protected");
        for route in ["retainedIndexV3", "retainedIndexV4"] {
            let mut request = op(&sub, json!({"type":"inspect","worktreeId":ID}));
            request["type"] = json!(route);
            assert_eq!(f.call("main", request).unwrap()["status"], "protected");
        }
        assert!(f.item().is_err());
        assert_eq!(f.state(), raw);
        assert_eq!(fs::read(path(&f)).unwrap(), before);
        assert!(saved(&f).is_none());
        assert_eq!(fs::read(f.origin.checkout.join("guide.txt")).unwrap(), BASE);
        active(&f);
    }
}

#[test]
fn r866_neither_an_unverified_hold_nor_a_paired_stage_zero_witness_can_replace_the_conflict_origin()
{
    let mut absent = unsealed(2, false);
    unresolved(&mut absent);
    let mut zero = sample(BASE);
    remember_index(&zero);
    unresolved(&mut zero);
    let mut overlap = unsealed(4, false);
    bind(&overlap);
    held(&mut overlap);
    for f in [absent, zero, overlap] {
        assert_eq!(begin(&f, &subscriber(&f))["status"], "protected");
        active(&f);
    }
    let f = ready(2);
    f.set("UPDATE audit_log SET result='wrong' WHERE policy='worktree.preserved.index.v1'");
    assert_eq!(begin(&f, &subscriber(&f))["status"], "protected");
    active(&f);
}

#[test]
fn r866_prior_v2_conflicts_block_cleanup_after_an_apparent_rewrite_to_a_clean_index() {
    let f = unsealed(2, false);
    bind(&f);
    f.set("UPDATE worktrees SET quarantined=0");
    fs::write(path(&f), index_bytes(BASE, false)).unwrap();
    assert!(f.owner.commit(|s| ledger::requires_hold(s, ID)).unwrap());
    f.set("DELETE FROM settings WHERE key='artifact.retire.v1.index.wt-d-1'");
    assert!(f.owner.commit(|s| ledger::requires_hold(s, ID)).is_err());
}

#[test]
fn r866_an_invalid_or_changed_loose_object_never_returns_partial_positions() {
    for defect in [
        "wrong",
        "missing",
        "replace",
        "unsafe",
        "alias",
        "alternate",
        "worktree",
        "index",
        "lock",
    ] {
        let mut f = unsealed(4, defect == "wrong");
        bind(&f);
        unresolved(&mut f);
        let sub = subscriber(&f);
        let loose = object_path(&f, OURS);
        let file = f.origin.checkout.join("guide.txt");
        match defect {
            "wrong" => (),
            "missing" => fs::remove_file(&loose).unwrap(),
            "replace" => {
                fs::rename(&loose, f._temp.path().join("prior")).unwrap();
                create(&loose, &wrap(OURS), 0o400);
            }
            "unsafe" => private(&loose, 0o600),
            "alias" => fs::hard_link(&loose, f._temp.path().join("second")).unwrap(),
            "alternate" => {
                let folder = f.origin.repo.common.join("objects/info");
                fs::create_dir(&folder).unwrap();
                private(&folder, 0o700);
                create(&folder.join("alternates"), b"outside\n", 0o600);
            }
            "worktree" => {
                fs::rename(&file, f._temp.path().join("old")).unwrap();
                create(&file, BASE, 0o600);
            }
            "index" => {
                fs::rename(path(&f), f._temp.path().join("previous")).unwrap();
                put(&f, &stages(4));
            }
            _ => create(&path(&f).with_file_name("index.lock"), b"", 0o600),
        }
        let view = begin(&f, &sub);
        if view["status"] == "inspection" {
            let command = confirm("compare", &view);
            let response = run(&f, &sub, command.clone()).unwrap();
            assert_eq!(response["status"], "protected", "{defect}");
            assert!(response.get("entries").is_none());
            assert!(run(&f, &sub, command).is_err());
        } else {
            assert_eq!(view["status"], "protected", "{defect}");
        }
        active(&f);
    }
}

#[test]
fn r866_unstable_capture_forbids_any_reissued_receipt_or_later_current_approval() {
    let f = unsealed(2, false);
    let (mut first, _) = boundary(&f, false);
    let loose = object_path(&f, THEIRS);
    fs::rename(&loose, f._temp.path().join("witness")).unwrap();
    create(&loose, &wrap(THEIRS), 0o400);
    let (next, publication) = boundary(&f, true);
    assert!(!first.pair(&next, publication));
    assert!(
        IndexWitness::capture_for(
            &f.origin.repo.root,
            &f.origin.checkout,
            BRANCH,
            &mut || false,
            None
        )
        .is_err()
    );
    let f = ready(3);
    let sub = subscriber(&f);
    let pending = begin(&f, &sub);
    fs::write(
        f.origin.repo.common.join(REFERENCE),
        format!("{}\n", "a".repeat(40)),
    )
    .unwrap();
    assert!(run(&f, &sub, confirm("compare", &pending)).is_err());
    active(&f);
}

#[test]
fn r866_merge_markers_require_an_exact_complete_single_head_and_no_in_progress_lock_or_interrupted_operation()
 {
    for (key, content) in [
        ("MERGE_HEAD", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n"),
        ("MERGE_HEAD", "not-an-object\n"),
        ("merge_head", ""),
        ("AUTO_MERGE", ""),
        ("MERGE_RR", ""),
        ("ORIG_HEAD.lock", ""),
        ("REBASE_HEAD", ""),
        ("CHERRY_PICK_HEAD", ""),
        ("sequencer", ""),
        ("index.lock", ""),
    ] {
        let f = unsealed(2, false);
        create(&path(&f).with_file_name(key), content.as_bytes(), 0o600);
        assert!(
            IndexWitness::capture_for(
                &f.origin.repo.root,
                &f.origin.checkout,
                BRANCH,
                &mut || true,
                None
            )
            .is_err(),
            "{key}"
        );
    }
}

#[test]
fn r866_only_an_active_primary_owner_may_confirm_and_receipts_do_not_survive_restart_or_backup() {
    let mut f = ready(4);
    let sub = subscriber(&f);
    let pending = begin(&f, &sub);
    let command = confirm("compare", &pending);
    assert!(f.call("detached", op(&sub, command.clone())).is_err());
    assert!(stage(&f, command.clone()).is_err());
    assert!(run(&f, "wrong", command.clone()).is_err());
    let mut forged = op(&sub, command.clone());
    forged["reviewedEntries"] = json!([]);
    assert!(f.call("main", forged).is_err());
    let mut withheld = command.clone();
    withheld["confirmed"] = json!(false);
    assert!(run(&f, &sub, withheld).is_err());
    assert!(run(&f, &sub, command).is_err());
    let pending = begin(&f, &sub);
    let dismiss = json!({"type":"dismiss","review":pending["review"]});
    assert_eq!(
        run(&f, &sub, dismiss.clone()).unwrap()["status"],
        "dismissed"
    );
    assert!(run(&f, &sub, dismiss).is_err());
    assert!(run(&f, &sub, confirm("compare", &pending)).is_err());
    let expiry = begin(&f, &sub);
    f.set("UPDATE settings SET value_json=json_set(value_json,'$.created',1) WHERE key='artifact.retire.v1.reconcile'");
    assert!(run(&f, &sub, confirm("compare", &expiry)).is_err());
    let stale = begin(&f, &sub);
    assert!(f.owner.unsubscribe(&sub));
    let newer = subscriber(&f);
    assert!(run(&f, &newer, confirm("compare", &stale)).is_err());
    let pending = begin(&f, &newer);
    let file = f._temp.path().join("redacted.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&file)
        .unwrap();
    let db = rusqlite::Connection::open(file).unwrap();
    let (count, detached): (i64, bool) = db
        .query_row(
            "SELECT (SELECT COUNT(*) FROM settings WHERE key LIKE 'artifact.retire.v1.%'),
         json_extract(value_json,'$.detached') FROM settings WHERE key=?1",
            [MARKER],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((count, detached), (0, true));
    drop(db);
    let profile = f._temp.path().canonicalize().unwrap().join("profile");
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let current = subscriber(&f);
    assert!(run(&f, &current, confirm("compare", &pending)).is_err());
    report(&f, &current);
    let blocked = begin(&f, &current);
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(run(&f, &current, confirm("compare", &blocked)).is_err());
    active(&f);
}

#[path = "conflict_copy_tests.rs"]
mod copies;

#[path = "retained_multi_head_tests.rs"]
mod multi_head;

#[path = "retained_replay_tests.rs"]
mod replay;

#[path = "retained_conflict_hosted.rs"]
mod hosted;

fn add_marker_object(f: &Fixture, kind: &str, body: &[u8]) -> String {
    use flate2::{Compression, write::ZlibEncoder};
    let mut raw = format!("{kind} {}\0", body.len()).into_bytes();
    raw.extend_from_slice(body);
    let id = hex::encode(Sha1::digest(&raw));
    let fan = f.origin.repo.common.join("objects").join(&id[..2]);
    fs::create_dir_all(&fan).unwrap();
    private(&fan, 0o700);
    let mut sink = ZlibEncoder::new(Vec::new(), Compression::fast());
    sink.write_all(&raw).unwrap();
    create(&fan.join(&id[2..]), &sink.finish().unwrap(), 0o400);
    id
}

#[test]
fn r866_a_single_original_merge_and_auto_tree_require_consistent_heads_and_marker_identities() {
    for auto in [false, true] {
        let mut f = unsealed(4, false);
        let source = format!(
            "tree {TREE}\nauthor A <a@invalid> 0 +0000\ncommitter A <a@invalid> 0 +0000\n\n"
        );
        let left = add_marker_object(&f, "commit", format!("{source}original side\n").as_bytes());
        let right = add_marker_object(&f, "commit", format!("{source}other side\n").as_bytes());
        f.origin.head = left.clone();
        fs::write(
            f.origin.repo.common.join("refs/heads").join(BRANCH),
            format!("{left}\n"),
        )
        .unwrap();
        let at = |key: &str| path(&f).with_file_name(key);
        create(&at("ORIG_HEAD"), format!("{left}\n").as_bytes(), 0o600);
        create(&at("MERGE_HEAD"), format!("{right}\n").as_bytes(), 0o600);
        create(&at("MERGE_MODE"), b"no-ff", 0o600);
        create(&at("MERGE_MSG"), b"private reason", 0o600);
        if auto {
            let mut tree = b"100644 guide.txt\0".to_vec();
            tree.extend_from_slice(&oid(BASE));
            let digest = add_marker_object(&f, "tree", &tree);
            assert_eq!(digest, TREE);
            create(&at("AUTO_MERGE"), format!("{digest}\n").as_bytes(), 0o600);
        }
        bind(&f);
        unresolved(&mut f);
        let sub = subscriber(&f);
        let view = report(&f, &sub);
        assert_eq!(
            view["indexScope"]["conflicts"]["mode"],
            if auto { "autoMerge" } else { "merge" }
        );
        let file = path(&f).with_file_name("MERGE_HEAD");
        fs::rename(&file, f._temp.path().join("prior-head")).unwrap();
        create(&file, format!("{right}\n").as_bytes(), 0o600);
        let proposal = begin(&f, &sub);
        let rejected = run(&f, &sub, confirm("compare", &proposal)).unwrap();
        assert_eq!(rejected["status"], "protected");
        assert!(rejected.get("entries").is_none());
        active(&f);
    }
}

#[path = "retained_packed_tests.rs"]
mod packed;

#[path = "retained_ofs_tests.rs"]
mod ofs;
