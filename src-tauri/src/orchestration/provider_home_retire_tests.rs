//! Deterministic substitutions at the last check/unlink boundary. All
//! directories, login bytes and bindings are disposable test fixtures.
use super::super::{HomeContext, prepare, write_private_file};
use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};

struct Fixture {
    tmp: tempfile::TempDir,
    home: PathBuf,
    foreign: PathBuf,
    dir: &'static str,
    name: &'static str,
}

impl Fixture {
    fn new(provider: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let program = root.join("program");
        fs::write(&program, b"synthetic program").unwrap();
        let login = root.join("provider-login");
        ensure_private_directory(&login).unwrap();
        ensure_private_directory(&login.join(provider)).unwrap();
        write_private_file(&login.join(provider).join("credential.json"), b"seed").unwrap();
        let home = prepare(&HomeContext {
            profile: root,
            dispatch: "original",
            generation: "g",
            provider,
            program: &program,
            worktree: root,
            read_only: true,
            network: false,
            resume: false,
        })
        .unwrap();
        let (dir, name) = credential_target(provider).unwrap();
        let foreign = root.join("foreign");
        ensure_private_directory(&foreign).unwrap();
        write_private_file(&foreign.join(name), b"foreign sentinel").unwrap();
        assert_eq!(fs::read(home.join(dir).join(name)).unwrap(), b"seed");
        Self {
            tmp,
            home,
            foreign,
            dir,
            name,
        }
    }

    fn bound(&self) -> BoundHome {
        BoundHome::load(self.tmp.path(), "original").unwrap()
    }

    fn assert_foreign_untouched(&self, parent: &Path) {
        assert_eq!(
            fs::read(parent.join(self.name)).unwrap(),
            b"foreign sentinel"
        );
    }

    fn binding_exists(&self) -> bool {
        self.tmp
            .path()
            .join("provider-bindings/original.json")
            .is_file()
    }
}

#[test]
fn r3026_symlink_parent_swap_after_the_check_cannot_unlink_a_foreign_login() {
    for provider in ["codex", "claude-code"] {
        let f = Fixture::new(provider);
        let bound = f.bound();
        let parent = f.home.join(f.dir);
        let saved = f.home.join("original-parent");
        let result = remove_credential_at(&bound, || {
            fs::rename(&parent, &saved).unwrap();
            symlink(&f.foreign, &parent).unwrap();
        });
        f.assert_foreign_untouched(&f.foreign);
        assert!(result.is_err());
        assert!(!saved.join(f.name).exists()); // only the checked object
        assert!(f.binding_exists());
        assert!(!f.tmp.path().join("provider-history").exists());
        assert!(parent.symlink_metadata().unwrap().file_type().is_symlink());
    }
}

#[test]
fn r3027_same_name_directory_replacement_cannot_redirect_the_fixed_unlink() {
    let f = Fixture::new("codex");
    let bound = f.bound();
    let parent = f.home.join(f.dir);
    let saved = f.home.join("original-parent");
    let result = remove_credential_at(&bound, || {
        fs::rename(&parent, &saved).unwrap();
        fs::rename(&f.foreign, &parent).unwrap();
    });
    f.assert_foreign_untouched(&parent);
    assert!(result.is_err());
    assert!(!saved.join(f.name).exists());
    assert!(f.binding_exists());
}

#[test]
fn r3028_home_replacement_cannot_redirect_the_already_bound_login_unlink() {
    let f = Fixture::new("claude-code");
    let bound = f.bound();
    let saved = f.tmp.path().join("original-home");
    let result = remove_credential_at(&bound, || {
        fs::rename(&f.home, &saved).unwrap();
        ensure_private_directory(&f.home).unwrap();
        fs::rename(&f.foreign, f.home.join(f.dir)).unwrap();
    });
    f.assert_foreign_untouched(&f.home.join(f.dir));
    assert!(result.is_err());
    assert!(!saved.join(f.dir).join(f.name).exists());
    assert!(f.binding_exists());
}

#[test]
fn r3029_existing_linked_parent_is_denied_but_a_leaf_link_is_only_unlinked() {
    let f = Fixture::new("codex");
    let bound = f.bound();
    let parent = f.home.join(f.dir);
    let saved = f.home.join("original-parent");
    fs::rename(&parent, &saved).unwrap();
    symlink(&f.foreign, &parent).unwrap();
    assert!(remove_credential_at(&bound, || panic!("must deny parent")).is_err());
    f.assert_foreign_untouched(&f.foreign);
    assert!(saved.join(f.name).exists());
    fs::remove_file(&parent).unwrap();
    fs::rename(&saved, &parent).unwrap();
    fs::remove_file(parent.join(f.name)).unwrap();
    symlink(f.foreign.join(f.name), parent.join(f.name)).unwrap();
    assert!(remove_credential(&bound).is_ok());
    f.assert_foreign_untouched(&f.foreign);
    assert!(parent.join(f.name).symlink_metadata().is_err());
    assert!(remove_credential(&bound).is_ok());
}

#[test]
fn r3030_legitimate_provider_directory_and_absent_login_remain_idempotent() {
    for provider in ["codex", "claude-code"] {
        let f = Fixture::new(provider);
        let bound = f.bound();
        let parent = f.home.join(f.dir);
        // Ordinary provider-created subdirectories need not be 0700
        // because the original enclosing HOME is still private.
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(parent.join("keep"), b"transcript metadata").unwrap();
        assert!(remove_credential(&bound).is_ok());
        assert!(remove_credential(&bound).is_ok());
        assert!(parent.join(f.name).symlink_metadata().is_err());
        assert_eq!(
            fs::read(parent.join("keep")).unwrap(),
            b"transcript metadata"
        );
        fs::remove_dir_all(&parent).unwrap();
        assert!(remove_credential_at(&bound, || panic!("nothing to unlink")).is_ok());
        f.assert_foreign_untouched(&f.foreign);
        assert!(f.binding_exists());
        assert!(
            remove_terminal_home(f.tmp.path(), "original")
                .unwrap()
                .is_empty()
        );
        assert!(!f.home.exists() && !f.binding_exists());
        assert!(
            remove_terminal_home(f.tmp.path(), "original")
                .unwrap()
                .is_empty()
        );
        f.assert_foreign_untouched(&f.foreign);
    }
}
