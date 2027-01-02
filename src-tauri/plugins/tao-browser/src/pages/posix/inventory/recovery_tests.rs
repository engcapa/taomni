//! Exercise production marker and execution locks without staging an SDK.
use super::*;
use crate::{pages::contexts::Root, runtime::Owner};

fn owner() -> Owner {
    Owner {
        host: Uuid::new_v4(),
        window: Uuid::new_v4(),
        identity: Uuid::new_v4(),
        generation: Uuid::new_v4(),
        surface: Uuid::new_v4(),
        route_revision: 1,
    }
}

fn interrupted(data: &Path) -> PathBuf {
    let page = owner();
    let root = Root::claim(data, &page).unwrap();
    let ticket = root.ticket();
    let context = root.context(&page, false).unwrap();
    let runtime = Runtime::reserve(&context, page.generation).unwrap();
    let base = runtime.base.clone();
    fs::write(data.join("cef/state"), b"private profile").unwrap();
    fs::write(base.join("engine"), b"execution copy").unwrap();
    assert!(!runtime.after_reap(true).unwrap());
    context.quarantine();
    assert!(ticket.quarantined());
    assert!(!ticket.available());
    assert!(root.context(&page, false).is_err());
    assert!(recover_with(data, |_| panic!("writer is still active")).is_err());
    drop((root, context));
    assert!(!ticket.released());
    assert!(data.join(LOCK).is_file());
    assert!(data.join(MARKER).is_file());
    assert!(Root::claim(data, &owner()).is_err());
    base
}

#[test]
fn failed_session_needs_a_new_host_and_a_fresh_census_before_recovery() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().canonicalize().unwrap();
    let base = interrupted(&data);
    let lock = File::open(data.join(LOCK)).unwrap();
    lock.try_lock().unwrap();
    assert!(recover_with(&data, |_| panic!("execution lock is busy")).is_err());
    drop(lock);
    let mut inspected = false;
    assert!(
        recover_with(&data, |path| {
            assert_eq!(path, base);
            inspected = true;
            Err(failed())
        })
        .is_err()
    );
    assert!(inspected);
    assert!(base.join("engine").is_file());
    assert!(data.join(LOCK).is_file());
    assert!(data.join(MARKER).is_file());
    // Only an independent OS census on restart can finally clear the lock.
    recover(&data).unwrap();
    assert!(!base.exists());
    assert!(!data.join(LOCK).exists());
    assert!(!data.join(MARKER).exists());
    assert_eq!(
        fs::read(data.join("cef/state")).unwrap(),
        b"private profile"
    );
    let _next = Root::claim(&data, &owner()).unwrap();
}

#[test]
fn substitutions_while_rechecking_a_failed_launch_cannot_authorize_cleanup() {
    for name in [MARKER, LOCK, "tree"] {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().canonicalize().unwrap();
        let base = interrupted(&data);
        let prior = data.join("original");
        let path = if name == "tree" {
            base.clone()
        } else {
            data.join(name)
        };
        let result = recover_with(&data, |_| {
            fs::rename(&path, &prior)?;
            if name == "tree" {
                directory(&path)?;
                fs::write(path.join("foreign"), b"do not remove")?;
            } else {
                // Identical bytes do not transfer an open file description.
                fs::copy(&prior, &path)?;
            }
            Ok(())
        });
        assert!(result.is_err(), "{name}");
        assert!(prior.exists() && path.exists());
        assert!(data.join(MARKER).exists() && data.join(LOCK).exists());
        assert!(base.exists());
        if name == "tree" {
            assert!(base.join("foreign").exists());
        }
        assert_eq!(
            fs::read(data.join("cef/state")).unwrap(),
            b"private profile"
        );
    }
}

#[test]
fn normal_removal_does_not_leave_a_recovery_record() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().canonicalize().unwrap();
    let page = owner();
    let root = Root::claim(&data, &page).unwrap();
    let context = root.context(&page, false).unwrap();
    let runtime = Runtime::reserve(&context, page.generation).unwrap();
    let base = runtime.base.clone();
    assert!(runtime.after_reap(false).unwrap());
    assert!(!base.exists() && !data.join(LOCK).exists());
    assert!(data.join(MARKER).exists());
    drop((root, context));
    assert!(!data.join(MARKER).exists());
}
