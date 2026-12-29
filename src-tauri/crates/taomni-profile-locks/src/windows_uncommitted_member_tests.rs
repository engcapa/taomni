//! Hosted Windows NTFS only. Actual DACL and object-identity operations
//! are confined to disposable synthetic profiles.
use super::*;

fn replace(root: &Path, name: &str, content: &[u8]) {
    write_private_atomic(&root.join(name), content, true).unwrap();
}

fn prepare_pending(root: &Path) -> (PathBuf, Vec<u8>) {
    let saved = prepare(root);
    let (_, prior) = review(root);
    fs::remove_dir(saved.join("previous-agent")).unwrap();
    replace(root, MAIN, b"primary");
    write(root, WAL, b"pending");
    replace(root, OTHER, b"desktop");
    let mut document: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(CONTROL)).unwrap()).unwrap();
    document["committed"] = json!(false);
    replace(root, CONTROL, document.to_string().as_bytes());
    (saved, prior)
}

fn denied(root: &Path) {
    assert!(
        review_uncommitted_agent_member(root, None, |_, _, _, _| panic!("unverified rollback"))
            .is_err()
    );
}

fn preview(root: &Path) -> (JournalReview, Vec<u8>) {
    let mut seen = None;
    let result = review_uncommitted_agent_member(root, None, |view, files, absent, proof| {
        assert_eq!((files, absent), (3, 5));
        seen = Some((view.clone(), proof.to_vec()));
        false
    })
    .unwrap();
    assert!(result.is_none());
    seen.unwrap()
}

fn approve(
    root: &Path,
    ordinal: u32,
    files: usize,
    absent: usize,
    expected: &[u8],
) -> Option<JournalReview> {
    review_uncommitted_agent_member(
        root,
        Some((ID, ordinal, files, absent)),
        |_, _, _, proof| proof == expected,
    )
    .unwrap()
    .map(|(view, files, absent)| {
        assert_eq!((files, absent), (3, 5));
        view
    })
}

#[test]
#[ignore = "Hosted Windows NTFS only, original profile, real DACL and three matching active files"]
fn native_uncommitted_member_requires_each_original_active_preimage_and_distinct_single_file_consent()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let (saved, committed) = prepare_pending(root);
    let protected = [
        root.join(MAIN),
        root.join(WAL),
        root.join(OTHER),
        root.join(INTENT),
        root.join(CONTROL),
        root.join(STATE),
        saved.join("0"),
        saved.join("3"),
        saved.join("4"),
        root.join(PRIOR).join(MAIN),
    ];
    let snapshot = || protected.each_ref().map(|p| fs::read(p).unwrap());
    let original = snapshot();
    refuse(root);
    assert!(review_rotating_agent_member(root, None, |_, _, _| panic!("rotation")).is_err());
    assert!(review_published_agent_member(root, None, |_, _, _, _| panic!("publication")).is_err());
    assert!(review_restore_parent_acl(root, ID, true, |_, _, _| panic!("parent")).is_err());
    let (view, first) = preview(root);
    assert_eq!(view.remaining(), 2);
    assert_eq!(view.guarded_files, 1);
    assert_eq!(view.members[0].ordinal, 0);
    assert_eq!(view.members[1].ordinal, 3);
    assert!(approve(root, 0, 3, 5, &committed).is_none());
    assert!(approve(root, 0, 2, 6, &first).is_none());
    assert!(approve(root, 4, 3, 5, &first).is_none());
    assert!(
        review_uncommitted_agent_member(root, Some((EPOCH, 0, 3, 5)), |_, _, _, _| true)
            .unwrap()
            .is_none()
    );
    assert_eq!(snapshot(), original);
    let open = std::fs::File::open(root.join(WAL)).unwrap();
    denied(root);
    drop(open);
    replace(root, OTHER, b"desktop");
    assert!(approve(root, 0, 3, 5, &first).is_none());
    let (_, second) = preview(root);
    assert_ne!(first, second);
    replace(root, MAIN, b"primary");
    assert!(approve(root, 0, 3, 5, &second).is_none());
    let (_, third) = preview(root);
    let updated = approve(root, 0, 3, 5, &third).unwrap();
    assert_eq!(updated.remaining(), 1);
    assert!(!updated.members[0].change);
    assert!(updated.members[1].change);
    assert_eq!(snapshot(), original);
    assert!(!saved.join("previous-agent").exists());
    assert!(approve(root, 0, 3, 5, &third).is_none());
    assert!(approve(root, 3, 3, 5, &third).is_none());
    let (_, last) = preview(root);
    assert_eq!(approve(root, 3, 3, 5, &last).unwrap().remaining(), 0);
    assert_eq!(snapshot(), original);
    assert_eq!(preview(root).0.remaining(), 0);
}

#[test]
#[ignore = "Hosted Windows NTFS only, no admission of changed live families or unsafe rollback copies"]
fn native_uncommitted_member_rejects_partial_overwrite_foreign_siblings_and_shared_controls() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for mode in [
        "primary", "role", "desktop", "sidecar", "extra", "stage", "rolling", "missing", "sharing",
        "private", "write", "hardlink", "identity", "phase", "unknown",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        let (saved, _) = prepare_pending(root);
        let witness = fs::read(saved.join("3")).unwrap();
        match mode {
            "primary" => replace(root, MAIN, b"altered"),
            "role" => replace(root, WAL, b"wrong!!"),
            "desktop" => replace(root, OTHER, b"staged"),
            "sidecar" => write(root, "taomni.db-journal", b"unexpected"),
            "extra" => create_sqlite_directory(&saved.join("previous-agent")).unwrap(),
            "stage" => replace(&root.join(".pending_restore/databases"), MAIN, b"staled"),
            "rolling" => replace(&root.join(PRIOR), MAIN, b"newer!"),
            "missing" => fs::remove_file(root.join(WAL)).unwrap(),
            "sharing" | "private" => {
                let name = if mode == "sharing" { MAIN } else { INTENT };
                let data = fs::read(root.join(name)).unwrap();
                fs::remove_file(root.join(name)).unwrap();
                broad(root, name, "(A;;GR;;;WD)", &data);
            }
            "write" => {
                fs::remove_file(saved.join("0")).unwrap();
                broad(&saved, "0", "(A;;GW;;;WD)", b"primary");
            }
            "hardlink" => fs::hard_link(root.join(OTHER), root.join("other-link")).unwrap(),
            "identity" => replace(
                root,
                STATE,
                json!({"formatVersion":1,"generation":ID})
                    .to_string()
                    .as_bytes(),
            ),
            "phase" => {
                let mut record: serde_json::Value =
                    serde_json::from_slice(&fs::read(root.join(CONTROL)).unwrap()).unwrap();
                record["committed"] = json!(true);
                replace(root, CONTROL, record.to_string().as_bytes());
            }
            "unknown" => write(&saved, "9", b"unrelated"),
            _ => unreachable!(),
        }
        denied(root);
        assert_eq!(fs::read(saved.join("3")).unwrap(), witness);
    }
}
