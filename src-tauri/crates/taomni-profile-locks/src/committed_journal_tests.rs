//! Logical journal and intent fixtures only. No paths are opened.
use super::*;
use serde_json::{Value, json};

const ID: &str = "7b1df879-a736-4c8f-b50f-6533c68960c8";
const EPOCH: &str = "31b4436f-441e-4627-a98d-302579666d19";
const ROOT: &str = "/original/profile";

struct Fixture {
    state: Value,
    intent: Value,
    journal: Value,
}
impl Fixture {
    fn new() -> Self {
        let base = Path::new(ROOT);
        let folder = format!("restore-{ID}");
        let mut entries = vec![];
        let mut files = vec![];
        for family in [NOTES, MEMBERS, SESSION] {
            let main = family[0];
            files.push(
                json!({"path":format!("databases/{main}"),"sizeBytes":12,"sha256":"0".repeat(64)}),
            );
            // Lexical destination order differs from the SQLite role order.
            for index in [0, 3, 2, 1] {
                let n = entries.len();
                let existing = index == 0 || main == MEMBERS[0] && index == 1;
                let mut row = json!({"path":base.join(family[index]),
                    "saved":base.join("backups").join(&folder).join(n.to_string()),"existed":existing});
                if existing {
                    row["saved_sha256"] = json!("2".repeat(64));
                }
                entries.push(row);
            }
        }
        Self {
            state: json!({"formatVersion":1,"generation":EPOCH}),
            intent: json!({"staged_at":120,"manifest":{"appName":"Taomni","appVersion":"unit",
                "createdAt":100,"backupScope":"custom","formatVersion":1,"encrypted":true,"files":files,
                "provenance":{"snapshotId":ID,"deviceId":EPOCH,"deviceName":"unit",
                "sourceKind":"taomni","sourceSchemaVersion":1}}}),
            journal: json!({"agent_copies":{"directory":folder,"previous":["3".repeat(64),null,null,null]},
                "entries":entries,"committed":true,"plugin_owners":[],"profile_generation":EPOCH}),
        }
    }
    fn plan(&self) -> Option<Plan> {
        parse(
            Path::new(ROOT),
            self.state.to_string().as_bytes(),
            self.intent.to_string().as_bytes(),
            self.journal.to_string().as_bytes(),
        )
    }
}

#[test]
fn r566_sparse_numbers_come_from_the_complete_sorted_journal_not_role_positions() {
    let mut f = Fixture::new();
    let plan = f.plan().unwrap();
    assert_eq!(plan.id, ID);
    assert_eq!(plan.stage.len(), 3);
    assert_eq!(plan.numbered.len(), 4);
    assert_eq!(plan.numbered[&0].name, NOTES[0]);
    assert_eq!(plan.numbered[&4].name, MEMBERS[0]);
    assert_eq!(plan.numbered[&7].name, MEMBERS[1]);
    assert_eq!(plan.numbered[&7].sha256, "2".repeat(64));
    assert_eq!(plan.numbered[&8].name, SESSION[0]);
    assert!(plan.numbered.get(&5).is_none());
    assert_eq!(plan.previous[0], Some("3".repeat(64)));
    f.journal["agent_copies"]["previous"] = json!([null, null, null, null]);
    f.intent["manifest"]
        .as_object_mut()
        .unwrap()
        .remove("provenance");
    assert!(f.plan().is_some());
}

#[test]
fn r566_missing_commit_identity_owner_or_original_rotation_is_not_a_review() {
    for replacement in [
        json!({"committed":false}),
        json!({"agent_copies":null}),
        json!({"agent_copies":{}}),
        json!({"plugin_owners":["notes"]}),
        json!({"profile_generation":ID}),
        json!({"profile_generation":null}),
        json!({"anyExtra":true}),
        json!({"entries":[]}),
    ] {
        let mut f = Fixture::new();
        f.journal
            .as_object_mut()
            .unwrap()
            .extend(replacement.as_object().unwrap().clone());
        assert!(f.plan().is_none(), "{replacement}");
    }
    for raw in [
        json!({"generation":EPOCH}),
        json!({"formatVersion":0,"generation":EPOCH}),
        json!({"formatVersion":1,"generation":ID}),
        json!({"formatVersion":1,"generation":EPOCH,"extra":1}),
    ] {
        let mut f = Fixture::new();
        f.state = raw;
        assert!(f.plan().is_none());
    }
    for name in [
        format!("restore-{}", ID.to_uppercase()),
        format!("restore-{ID}/other"),
        "restore-latest".into(),
        ID.into(),
        format!("other-{ID}"),
    ] {
        let mut f = Fixture::new();
        f.journal["agent_copies"]["directory"] = json!(name);
        assert!(f.plan().is_none(), "{name}");
    }
    for old in [
        json!([null, "b".repeat(64), null, null]),
        json!(["F".repeat(64), null, null, null]),
        json!(["0", null, null, null]),
        json!([null, null, null]),
        json!([null, null, null, null, null]),
    ] {
        let mut f = Fixture::new();
        f.journal["agent_copies"]["previous"] = old;
        assert!(f.plan().is_none());
    }
}

#[test]
fn r566_unsupported_intents_ambiguous_manifests_and_hidden_dependencies_stay_blocked() {
    for (key, value) in [
        ("formatVersion", json!(2)),
        ("pluginDatasets", json!([])),
        ("appName", json!("Other")),
        ("createdAt", json!(121)),
        ("provenance", json!({"sourceKind":"other"})),
        ("files", json!([])),
        ("backupScope", json!("untrusted")),
        ("source", json!({})),
    ] {
        let mut f = Fixture::new();
        f.intent["manifest"][key] = value;
        assert!(f.plan().is_none(), "{key}");
    }
    for name in [
        "databases/taomni.db",
        "databases/vault.db",
        "databases/orchestration.db-wal",
        "databases/ORCHESTRATION.DB",
        "databases/../orchestration.db",
        "databases/orchestration.db:stream",
        "plugins/a/data/private",
        "configs/tunnels.json",
        "mail-cache/m.db",
    ] {
        let mut f = Fixture::new();
        f.intent["manifest"]["files"][1]["path"] = json!(name);
        assert!(f.plan().is_none(), "{name}");
    }
    for bytes in [0, LIMIT, LIMIT + 1, u64::MAX] {
        let mut f = Fixture::new();
        f.intent["manifest"]["files"][1]["sizeBytes"] = json!(bytes);
        assert!(f.plan().is_none());
    }
    let mut f = Fixture::new();
    f.intent["resumed_staging"] = json!("d".repeat(64));
    assert!(f.plan().is_none());
}

#[test]
fn r566_never_follows_a_reordered_or_noncanonical_saved_path() {
    let known = Path::new(r"C:\profile\backups\restore");
    assert!(same(r"\\?\C:\profile\backups\restore", known));
    assert!(!same(r"\\?\C:/profile/backups/restore", known));
    assert!(!same(r"\\?\C:\profile\.\backups\restore", known));
    for name in ["04", "5", "4.", "4 ", "4:metadata", "x/../4", "../4", "4/a"] {
        let mut f = Fixture::new();
        f.journal["entries"][4]["saved"] = json!(format!("{ROOT}/backups/restore-{ID}/{name}"));
        assert!(f.plan().is_none(), "{name}");
    }
    for name in [
        "ORCHESTRATION.DB",
        "orchestration.db:metadata",
        "taomni.db",
        "orchestration.db-wal",
        "dir/../orchestration.db",
    ] {
        let mut f = Fixture::new();
        f.journal["entries"][4]["path"] = json!(format!("{ROOT}/{name}"));
        assert!(f.plan().is_none(), "{name}");
    }
    let mut f = Fixture::new();
    f.journal["entries"].as_array_mut().unwrap().swap(4, 7);
    assert!(f.plan().is_none());
    let mut f = Fixture::new();
    f.journal["entries"].as_array_mut().unwrap().pop();
    assert!(f.plan().is_none());
    let f = Fixture::new();
    assert!(
        parse(
            Path::new("/other"),
            f.state.to_string().as_bytes(),
            f.intent.to_string().as_bytes(),
            f.journal.to_string().as_bytes()
        )
        .is_none()
    );
}

#[test]
fn r566_each_existence_flag_digest_and_primary_must_agree() {
    for (index, key, value) in [
        (4usize, "existed", json!(false)),
        (4, "saved_sha256", Value::Null),
        (7, "saved_sha256", json!("0")),
        (8, "saved_sha256", json!("A".repeat(64))),
        (6, "saved_sha256", json!("7".repeat(64))),
        (5, "saved_sha256", Value::Null),
        (5, "existed", json!(true)),
        (5, "extra", json!("private")),
    ] {
        let mut f = Fixture::new();
        f.journal["entries"][index][key] = value;
        assert!(f.plan().is_none(), "{index} {key}");
    }
    let mut f = Fixture::new();
    f.journal["entries"][4]["existed"] = json!(false);
    f.journal["entries"][4]
        .as_object_mut()
        .unwrap()
        .remove("saved_sha256");
    assert!(f.plan().is_none());
    let f = Fixture::new();
    assert!(parse(Path::new(ROOT), &vec![0; STATE_LIMIT + 1], &[], &[]).is_none());
    let bad = f.journal.to_string().replacen(
        "\"committed\":true",
        "\"committed\":true,\"committed\":true",
        1,
    );
    assert!(
        parse(
            Path::new(ROOT),
            f.state.to_string().as_bytes(),
            f.intent.to_string().as_bytes(),
            bad.as_bytes()
        )
        .is_none()
    );
}

#[test]
fn r566_confirmation_cannot_select_a_guard_an_alias_a_private_member_or_a_duplicate() {
    let mut view = JournalReview {
        id: ID.into(),
        members: vec![
            JournalMember {
                ordinal: 4,
                name: MEMBERS[0],
                bytes: 20,
                change: true,
            },
            JournalMember {
                ordinal: 7,
                name: MEMBERS[1],
                bytes: 10,
                change: false,
            },
        ],
        guarded_files: 2,
    };
    assert_eq!(view.remaining(), 1);
    assert_eq!(view.find(ID, 4).unwrap().name, MEMBERS[0]);
    assert!(view.find(EPOCH, 4).is_none());
    for n in [0, 5, 7, 8, u32::MAX] {
        assert!(view.find(ID, n).is_none());
    }
    view.members.push(JournalMember {
        ordinal: 8,
        name: SESSION[0],
        bytes: 10,
        change: true,
    });
    assert!(view.find(ID, 8).is_none());
    view.members.push(view.members[0].clone());
    assert!(view.find(ID, 4).is_none());
}

#[path = "uncommitted_journal_tests.rs"]
mod uncommitted;

#[path = "closed_journal_tests.rs"]
mod closed;

#[path = "pending_journal_tests.rs"]
mod pending;

#[test]
fn r1818_cleanup_evidence_does_not_authorize_repairs_or_reconstruct_an_archive() {
    let mut f = Fixture::new();
    let before = f.plan().unwrap();
    let keys = ["0", "1", "2", "3", "4"].map(|v| v.repeat(64));
    f.journal["staged_objects_v1"] = json!(keys);
    let after = f.plan().unwrap();
    assert_eq!(after.stage, before.stage);
    assert_eq!(after.numbered.len(), before.numbered.len());
    let closed = parse_closed(
        Path::new(ROOT),
        f.state.to_string().as_bytes(),
        f.journal.to_string().as_bytes(),
    )
    .unwrap();
    assert!(closed.stage.is_empty());
    for invalid in [
        Value::Null,
        json!([]),
        json!(&keys[..4]),
        json!(vec![&keys[0]; 5]),
        json!(["a", "b", "c", "d", "e"]),
    ] {
        f.journal["staged_objects_v1"] = invalid;
        assert!(f.plan().is_none());
    }
    f.journal["staged_objects_v1"] = json!(keys);
    f.journal["committed"] = json!(false);
    assert!(
        parse_uncommitted(
            Path::new(ROOT),
            f.state.to_string().as_bytes(),
            f.intent.to_string().as_bytes(),
            f.journal.to_string().as_bytes()
        )
        .is_none()
    );
}
