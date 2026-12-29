//! Reopen the same archive following a read-sharing refusal. Offline
//! maintenance cannot publish a fresh intent, and cannot rewrite an old one.
use super::*;
use crate::backup::restore::apply_pending_restore;
use taomni_profile_locks::{
    ProfileRestoreLease, ProfileRoot,
    windows_private_files::{review_staged_archive_acl, write_private_atomic},
};

fn share(path: &Path) {
    let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    let status = std::process::Command::new(exe)
        .arg(path)
        .args(["/grant", "*S-1-1-0:R"])
        .output()
        .unwrap();
    assert!(status.status.success());
}

fn repair(f: &Interrupted, staged: bool) {
    let mut evidence = Vec::new();
    assert!(
        !review_staged_archive_acl(&f.root, |report, proof| {
            assert_eq!(report.staged_intent, staged);
            assert_eq!(report.change_files, [DATABASE]);
            assert!(report.change_staging_directory && report.change_databases_directory);
            evidence = proof.to_vec();
            false
        })
        .unwrap()
    );
    assert!(review_staged_archive_acl(&f.root, |_, proof| proof == evidence).unwrap());
}

fn expose(f: &Interrupted) {
    let path = f.source();
    let folder = path.parent().unwrap();
    for node in [path.as_path(), folder, folder.parent().unwrap()] {
        share(node);
    }
}

#[test]
#[ignore = "Windows isolated ACL, interrupted Agent archive, restart apply and private reopen"]
fn native_agent_staging_requires_private_reapproval_before_resuming_an_archive() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let f = Interrupted::new();
    let lease = ProfileRoot::prepare(&f.root).unwrap();
    let _generation = crate::runtime::generation::current(&f.root).unwrap();
    drop(ProfileRestoreLease::try_acquire(&lease).unwrap());
    for name in ["taomni.db", "notes.db", "vault.db"] {
        write_private_atomic(&f.root.join(name), b"offline marker", false).unwrap();
    }
    let intent = f.root.join(RESTORE_INTENT_FILE);
    let journal = f.root.join(JOURNAL_FILE);
    let original = fs::read(f.source()).unwrap();
    let prior = f.pair();
    expose(&f);
    assert_eq!(
        f.view().err().unwrap(),
        "AGENT_STAGING_PRIVACY_REVIEW_REQUIRED"
    );
    assert!(f.resume(&prior).is_err());
    assert!(!intent.exists() && !journal.exists());
    {
        let _active = ProfileRestoreLease::try_acquire(&lease).unwrap();
        assert!(review_staged_archive_acl(&f.root, |_, _| panic!("active profile")).is_err());
    }
    repair(&f, false);
    assert!(!intent.exists() && !journal.exists());
    assert_eq!(fs::read(f.source()).unwrap(), original);
    // A same-length modification cannot pass the verified archive check.
    let mut changed = original.clone();
    changed[12] ^= 1;
    fs::write(f.source(), changed).unwrap();
    assert_eq!(f.view().err().unwrap(), "AGENT_STAGING_UNVERIFIED");
    fs::write(f.source(), &original).unwrap();
    let pair = f.pair();
    assert_ne!(pair.0, prior.0);
    assert_ne!(pair.1, prior.1);
    assert!(f.resume(&pair).unwrap().restart_required);
    let written = fs::read(&intent).unwrap();
    expose(&f);
    {
        let _restart = ProfileRestoreLease::try_acquire(&lease).unwrap();
        assert_eq!(
            apply_pending_restore(&f.root).unwrap_err(),
            "AGENT_STAGING_PRIVACY_REVIEW_REQUIRED"
        );
    }
    assert!(!journal.exists() && !f.root.join(DATABASE).exists());
    assert!(!f.root.join("backups").exists());
    repair(&f, true);
    assert_eq!(fs::read(&intent).unwrap(), written);
    assert_eq!(fs::read(f.source()).unwrap(), original);
    let _restart = ProfileRestoreLease::try_acquire(&lease).unwrap();
    apply_pending_restore(&f.root).unwrap();
    no_publication(&f.root);
    assert_eq!(
        OrchestrationStore::open(&f.root.join(DATABASE), "restored")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
}
