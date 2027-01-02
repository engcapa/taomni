//! Disposable host paths and the actual sealed image builder. No subprocess,
//! namespace, provider, credential, tool or lease is opened by these tests.
use super::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    fs::{self, File, Permissions},
    io::{Read, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{PermissionsExt, symlink},
    },
};
use tokio::process::Command;

fn sample(path: &Path, bytes: &[u8]) -> String {
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, Permissions::from_mode(0o700)).unwrap();
    hex::encode(Sha256::digest(bytes))
}

struct Fixture {
    _temp: tempfile::TempDir,
    cli: PathBuf,
    worker: PathBuf,
    pin: Pin,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let cli = dir.join("fixture-cli");
        let worker = dir.join("fixture-worker");
        let pin = Pin::parse(
            &json!({
                "name":"fixture","version":"v2",
                "workerSha256":sample(&worker, b"worker"),
                "cliSha256":sample(&cli,b"cli")
            })
            .to_string(),
        )
        .unwrap();
        Self {
            _temp: temp,
            cli,
            worker,
            pin,
        }
    }

    fn capture(&self) -> Result<Mount<'_>> {
        Mount::capture(self.pin.clone(), &self.worker, &self.cli, &|| true)
    }
}

fn immutable(mut file: &File, expected: &[u8]) {
    assert!(file.write_all(b"bad").is_err());
    assert!(file.set_len(0).is_err());
    let mut actual = Vec::new();
    file.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn r2932_managed_acp_mounts_both_exact_sealed_images_and_keeps_the_tool_cli_path() {
    let f = Fixture::new();
    let mount = f.capture().unwrap();
    let images = mount.images.as_ref().unwrap();
    let cli = images.checker.contents().as_raw_fd();
    let worker = images.worker.contents().as_raw_fd();
    assert!(cli >= 3 && worker >= 3 && cli != worker);
    for fd in [cli, worker] {
        assert_ne!(
            unsafe { libc::fcntl(fd, libc::F_GETFD) } & libc::FD_CLOEXEC,
            0
        );
        let expected =
            libc::F_SEAL_WRITE | libc::F_SEAL_SEAL | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW;
        assert_eq!(
            unsafe { libc::fcntl(fd, libc::F_GET_SEALS) } & expected,
            expected
        );
    }
    let mut command = Command::new("/never-start-bwrap");
    command.args(["--unshare-all", "--disable-userns", "--die-with-parent"]);
    let sources = mount.attach(&mut command).unwrap();
    let args: Vec<_> = command
        .as_std()
        .get_args()
        .map(|a| a.to_str().unwrap())
        .collect();
    assert_eq!(args.iter().filter(|&&a| a == "--ro-bind-data").count(), 2);
    assert!(!args.contains(&f.worker.to_str().unwrap()));
    assert!(!args.contains(&"--ro-bind"));
    for (fd, target) in [(cli, f.cli.to_str().unwrap()), (worker, WORKER)] {
        assert!(
            args.windows(5)
                .any(|args| args == ["--perms", "0500", "--ro-bind-data", &fd.to_string(), target])
        );
    }
    assert!(args.ends_with(&[
        "--",
        f.cli.to_str().unwrap(),
        "--taomni-verified-worker-v1",
        "acp-v2",
        &f.pin.worker_sha256
    ]));
    assert!(sources.current_for(&f.pin, &f.worker, &f.cli));
    let mut changed = f.pin.clone();
    changed.version.push_str(".changed");
    assert!(!sources.current_for(&changed, &f.worker, &f.cli));
    assert!(!sources.current_for(&f.pin, &f.cli, &f.cli));
    let other_cli = f.cli.with_extension("other");
    sample(&other_cli, b"cli");
    assert!(!sources.current_for(&f.pin, &f.worker, &other_cli));
    drop(command); // both inherited descriptors remain private until spawn
}

#[test]
fn r2933_managed_acp_original_bytes_cannot_be_changed_and_same_byte_replacement_is_not_original() {
    for replace_cli in [false, true] {
        let f = Fixture::new();
        let prepared = f.capture().unwrap();
        let images = prepared.images.as_ref().unwrap();
        let path = if replace_cli { &f.cli } else { &f.worker };
        let bytes = fs::read(path).unwrap();
        fs::rename(path, path.with_extension("original")).unwrap();
        sample(path, &bytes); // identical digest, different inode
        immutable(images.checker.contents(), b"cli");
        immutable(images.worker.contents(), b"worker");
        let mut command = Command::new("/never-start-bwrap");
        assert!(prepared.attach(&mut command).is_err());
        assert_eq!(command.as_std().get_args().count(), 0);
        // Even a replacement *after* constructing a sealed launch plan
        // invalidates the original source guard that is retained for resume.
        let prepared = f.capture().unwrap();
        let sources = prepared.attach(&mut command).unwrap();
        assert!(sources.current_for(&f.pin, &f.worker, &f.cli));
        fs::write(path, b"new bytes").unwrap();
        assert!(!sources.current_for(&f.pin, &f.worker, &f.cli));
        assert!(f.capture().is_err());
    }
}

#[test]
fn r2934_managed_acp_capture_denies_symlink_alias_wrong_pin_and_revocation_during_either_read() {
    for cli in [false, true] {
        let f = Fixture::new();
        let path = if cli { &f.cli } else { &f.worker };
        let alias = path.with_extension("other");
        fs::hard_link(path, &alias).unwrap();
        assert!(f.capture().is_err());
        fs::remove_file(&alias).unwrap();
        fs::rename(path, &alias).unwrap();
        symlink(&alias, path).unwrap();
        assert!(f.capture().is_err());
    }
    let f = Fixture::new();
    let checks = Cell::new(0);
    let prepared = Mount::capture(f.pin.clone(), &f.worker, &f.cli, &|| {
        checks.set(checks.get() + 1);
        true
    })
    .unwrap();
    drop(prepared);
    for limit in 0..checks.get() {
        let seen = Cell::new(0);
        assert!(
            Mount::capture(f.pin.clone(), &f.worker, &f.cli, &|| {
                seen.set(seen.get() + 1);
                seen.get() <= limit
            })
            .is_err(),
            "{limit}"
        );
    }
    let mut pin = f.pin.clone();
    pin.worker_sha256 = "0".repeat(64);
    assert!(Mount::capture(pin, &f.worker, &f.cli, &|| true).is_err());
    let verify_only = Mount {
        pin: f.pin.clone(),
        program: &f.worker,
        cli: &f.cli,
        images: None,
    };
    let mut command = Command::new("/never-start-bwrap");
    assert!(verify_only.attach(&mut command).is_err()); // verification-only is never a spawn plan
}
