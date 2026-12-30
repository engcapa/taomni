//! A shared DACL on the original object and a shared replacement with
//! identical bytes must have different outcomes. Disposable hosted NTFS only.
use super::*;
use crate::windows_private_files::{
    pending_agent_restore::{self as remaining, Review},
    review_closed_agent_member,
};

type Pair = ([u8; 32], [u8; 32]);
const STAGE: &str = ".pending_restore/databases";

fn share(path: &Path, grant: &str) {
    let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    let result = std::process::Command::new(exe)
        .arg(path)
        .args(["/grant:r", grant])
        .output()
        .unwrap();
    assert!(result.status.success());
}

fn refuse_remaining(root: &Path, pair: Pair) {
    assert!(remaining::review(root, pair.0, pair.1, None, |_, _| panic!("unverified")).is_err());
}

fn established(root: &Path) -> (PathBuf, remaining::Prepared, Vec<u8>, Vec<u8>) {
    let saved = prepare(root);
    let intent = fs::read(root.join(INTENT)).unwrap();
    let control = fs::read(root.join(CONTROL)).unwrap();
    assert!(remaining::prepare(root, &intent).is_err());
    // Set up the producer's pre-journal state. The real core restore
    // exercises this boundary in the separate restart scenario.
    fs::remove_file(root.join(CONTROL)).unwrap();
    assert!(remaining::prepare(root, b"{}").is_err());
    let prepared = remaining::prepare(root, &intent).unwrap();
    let second = remaining::prepare(root, &intent).unwrap();
    for n in ["0", "3"] {
        let path = saved.join(n);
        let bytes = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        write(&saved, n, &bytes);
    }
    let rolling = root.join(PRIOR);
    fs::rename(rolling.join(MAIN), saved.join("previous-agent").join(MAIN)).unwrap();
    write(&rolling, MAIN, b"primary");
    write(&rolling, WAL, b"pending");
    write(&rolling, OTHER, b"desktop");
    write(root, CONTROL, &control);
    assert!(second.finish(root, b"{}").is_err());
    (saved, prepared, control, intent)
}

fn start(root: &Path) -> (PathBuf, Pair) {
    let (saved, prepared, control, intent) = established(root);
    let (id, stage) = prepared.finish(root, &control).unwrap();
    assert_eq!(id, ID);
    let pair = (Sha256::digest(&control).into(), stage);
    refuse_remaining(root, pair);
    fs::remove_file(root.join(INTENT)).unwrap();
    assert!(remaining::prepare(root, &intent).is_err());
    (saved, pair)
}

fn inspect_pending(root: &Path, pair: Pair) -> (Review, Vec<u8>) {
    let mut output = None;
    let result = remaining::review(root, pair.0, pair.1, None, |row, proof| {
        assert_eq!(row.id, ID);
        assert_eq!(row.bytes, 6);
        assert_eq!(row.staged_files, 2);
        assert_eq!(row.numbered_files, 3);
        assert_eq!(row.previous_files, 1);
        output = Some((row.clone(), proof.to_vec()));
        false
    })
    .unwrap();
    assert_eq!(result, None);
    output.unwrap()
}

#[test]
#[ignore = "Hosted Windows only with independent original records and real NTFS access changes"]
fn native_pending_stage_only_the_original_file_can_be_narrowed_after_direct_commit() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let (saved, pair) = start(root);
    let stage = root.join(STAGE).join(MAIN);
    assert!(!inspect_pending(root, pair).0.change);
    assert!(review_closed_agent_member(root, pair.0, None, |_, _, _, _| panic!()).is_err());
    refuse(root);
    assert!(review_published_agent_member(root, None, |_, _, _, _| panic!()).is_err());
    assert!(review_rotating_agent_member(root, None, |_, _, _| panic!()).is_err());
    share(&stage, "*S-1-1-0:R");
    assert!(read_private(&stage, 32).is_err());
    let original = fs::read(root.join(CONTROL)).unwrap();
    let checksum = || {
        [
            saved.join("0"),
            saved.join("3"),
            saved.join("4"),
            saved.join("previous-agent").join(MAIN),
            root.join(PRIOR).join(MAIN),
            root.join(PRIOR).join(WAL),
            root.join(PRIOR).join(OTHER),
            root.join(STAGE).join(OTHER),
            stage.clone(),
            root.join(MAIN),
            root.join(OTHER),
            root.join(STATE),
        ]
        .map(|p| hash(&fs::read(p).unwrap()))
    };
    let before = checksum();
    for other in [
        (pair.1, pair.0),
        (pair.0, pair.0),
        ([0; 32], pair.1),
        (pair.0, [3; 32]),
    ] {
        refuse_remaining(root, other);
    }
    let (row, proof) = inspect_pending(root, pair);
    assert!(row.change);
    assert!(remaining::review(root, pair.0, pair.1, None, |_, _| true).is_err());
    assert!(
        remaining::review(root, pair.0, pair.1, Some(&row), |_, _| false)
            .unwrap()
            .is_none()
    );
    for issue in 0..6 {
        let mut stale = row.clone();
        match issue {
            0 => stale.id = EPOCH.into(),
            1 => stale.bytes += 1,
            2 => stale.staged_files = 1,
            3 => stale.numbered_files = 2,
            4 => stale.previous_files = 0,
            _ => stale.change = false,
        }
        assert!(
            remaining::review(root, pair.0, pair.1, Some(&stale), |_, _| panic!())
                .unwrap()
                .is_none()
        );
    }
    let lock = fs::File::open(root.join(LOCK)).unwrap();
    refuse_remaining(root, pair);
    drop(lock);
    // Even another read-only grant invalidates this preview.
    share(&stage, "*S-1-5-32-545:R");
    assert!(
        remaining::review(root, pair.0, pair.1, Some(&row), |_, p| p == proof)
            .unwrap()
            .is_none()
    );
    assert!(read_private(&stage, 32).is_err());
    let (next, token) = inspect_pending(root, pair);
    assert_eq!(next, row);
    assert_ne!(token, proof);
    let after = remaining::review(root, pair.0, pair.1, Some(&next), |_, p| p == token)
        .unwrap()
        .unwrap();
    assert!(!after.change);
    assert_eq!(read_private(&stage, 32).unwrap(), b"staged");
    assert_eq!(checksum(), before);
    assert_eq!(fs::read(root.join(CONTROL)).unwrap(), original);
    assert!(!root.join(INTENT).exists());
    assert_eq!(inspect_pending(root, pair).0, after);
    assert!(
        remaining::review(root, pair.0, pair.1, Some(&row), |_, _| panic!())
            .unwrap()
            .is_none()
    );
}

#[test]
#[ignore = "Hosted Windows only with new handles, identity substitution and invalid control sets"]
fn native_pending_stage_rejects_missing_extra_shared_writable_replaced_or_stale_evidence() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for issue in 0..18 {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        let (saved, pair) = start(root);
        let folder = root.join(STAGE);
        let target = folder.join(MAIN);
        share(&target, "*S-1-1-0:R");
        let (row, proof) = inspect_pending(root, pair);
        let replace = |path: PathBuf| {
            let bytes = fs::read(&path).unwrap();
            fs::rename(&path, temp.path().join("held")).unwrap();
            write_private_atomic(&path, &bytes, false).unwrap();
        };
        match issue {
            0 => share(&target, "*S-1-1-0:M"),
            1 => {
                replace(target.clone());
                share(&target, "*S-1-1-0:R");
            }
            2 => replace(folder.join(OTHER)),
            3 => replace(root.join(MAIN)),
            4 => replace(root.join(OTHER)),
            5 => replace(root.join(STATE)),
            6 => replace(root.join(CONTROL)),
            7 => replace(saved.join("0")),
            8 => replace(saved.join("previous-agent").join(MAIN)),
            9 => replace(root.join(PRIOR).join(OTHER)),
            10 => share(&saved.join("3"), "*S-1-1-0:R"),
            11 => fs::remove_file(folder.join(OTHER)).unwrap(),
            12 => write(&folder, "notes.db", b"extra"),
            13 => write(root, INTENT, b"{}"),
            14 => write(root, WAL, b"new sidecar"),
            15 => fs::hard_link(&target, temp.path().join("alias")).unwrap(),
            16 => write(&root.join(".pending_restore"), "unknown", b"extra"),
            _ => fs::write(&target, b"forged").unwrap(),
        }
        refuse_remaining(root, pair);
        assert!(remaining::review(root, pair.0, pair.1, Some(&row), |_, p| p == proof).is_err());
        assert!(read_private(&target, 64).is_err(), "{issue}");
        assert!(root.join(CONTROL).exists());
        assert_eq!(root.join(INTENT).exists(), issue == 13);
    }
}

#[path = "windows_pending_companion_tests.rs"]
mod companion;

#[path = "windows_pending_tail_tests.rs"]
mod tail;

#[path = "windows_pending_group_tests.rs"]
mod group;
#[path = "windows_pending_ordinal_tests.rs"]
mod ordinal_tests;

#[path = "windows_pending_copy_tests.rs"]
mod copies;

#[path = "windows_cleaned_copy_tests.rs"]
mod cleaned;
