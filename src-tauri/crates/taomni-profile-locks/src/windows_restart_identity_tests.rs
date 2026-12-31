//! Windows-hosted, local disposable NTFS profile only.
use super::*;
use pending_agent_restore::restart_identity;

#[test]
#[ignore = "Hosted Windows private control and numbered member handle identities and DACL checks"]
fn native_restart_identity_requires_the_same_exact_private_name_object_and_parent() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("profile");
    let folder = prepare(&root);
    let member = folder.join("4");
    let path = root.join(CONTROL);
    let original = fs::read(&member).unwrap();
    let raw = fs::read(&path).unwrap();
    let key = |path: &Path| restart_identity(path, &File::open(path).unwrap());
    let pin = key(&path).unwrap();
    let source = key(&member).unwrap();
    assert_ne!(pin, source);
    assert!(restart_identity(&member, &File::open(&path).unwrap()).is_err());
    assert!(key(&folder.join("0")).is_err());
    assert!(key(&folder.join("3")).is_err());
    assert_eq!(key(&member).unwrap(), source);
    let parked = folder.join("parked");
    let held = File::open(&member).unwrap();
    fs::rename(&member, &parked).unwrap();
    write(&folder, "4", &original);
    assert!(restart_identity(&member, &held).is_err());
    assert_ne!(key(&member).unwrap(), source);
    let alias = folder.join("second");
    fs::hard_link(&member, &alias).unwrap();
    assert!(key(&member).is_err());
    assert!(key(&alias).is_err());
    assert_eq!(key(&path).unwrap(), pin);
    assert_eq!(fs::read(&member).unwrap(), original);
    assert_eq!(fs::read(&parked).unwrap(), original);
    assert_eq!(fs::read(path).unwrap(), raw);
}
