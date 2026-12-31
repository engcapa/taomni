use super::*;
use crate::orchestration::{adapters::agent_catalog, managed_pty::terminal};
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
    path::PathBuf,
    sync::Arc,
};

fn sample(path: &Path, data: &[u8]) -> String {
    fs::write(path, data).unwrap();
    fs::set_permissions(path, Permissions::from_mode(0o700)).unwrap();
    hex::encode(Sha256::digest(data))
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    profile: PathBuf,
    cli: PathBuf,
    preset: Preset,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let profile = base.join("profile");
        let root = profile.join("worktrees/read");
        fs::create_dir_all(&root).unwrap();
        let cli = base.join("original-host-cli");
        let worker = base.join("original-host-worker");
        let preset = serde_json::from_value(json!({
            "id":"aider","version":"approved","executable":worker,
            "cliSha256":sample(&cli, b"companion"),
            "workerSha256":sample(&worker, b"program"),
        }))
        .unwrap();
        Self {
            _dir: dir,
            cli,
            root,
            profile,
            preset,
        }
    }

    fn pair(&self) -> Result<Programs> {
        Programs::capture(&self.cli, &self.preset, &|| true)
    }

    fn command(
        &self,
        pair: Programs,
    ) -> (
        crate::orchestration::provider_guard::PreparedCommand,
        Sources,
    ) {
        // A regular temporary file supplies test stdio. No PTY, namespace
        // or subprocess is created by these command inspection tests.
        terminal::command(
            &self.preset,
            pair,
            &self.root,
            tempfile::tempfile().unwrap(),
        )
        .unwrap()
    }
}

#[test]
fn r1251_each_terminal_catalog_entry_supplies_two_sealed_programs_without_host_paths() {
    let mut f = Fixture::new();
    let mut total = 0;
    for row in agent_catalog()
        .into_iter()
        .filter(|item| item.transport == "pty")
    {
        f.preset.id = row.id.to_owned();
        let pair = f.pair().unwrap();
        let check = pair.check.contents().as_raw_fd();
        let worker = pair.worker.contents().as_raw_fd();
        assert!(check >= 3 && worker >= 3 && worker != check);
        let (command, sources) = f.command(pair);
        assert!(sources.current(&f.cli, &f.preset));
        let cmd = command.as_std();
        assert_eq!(cmd.get_program(), linux_sandbox::BWRAP);
        assert_eq!(cmd.get_current_dir(), Some(Path::new("/")));
        let args: Vec<_> = cmd.get_args().map(|arg| arg.to_str().unwrap()).collect();
        assert_eq!(args.iter().filter(|&&s| s == "--ro-bind-data").count(), 2);
        for (fd, target) in [(check, CHECK), (worker, WORKER)] {
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
            assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0);
            let text = fd.to_string();
            assert!(
                args.windows(5)
                    .any(|a| a == ["--perms", "0500", "--ro-bind-data", &text, target])
            );
        }
        assert!(
            args.windows(3)
                .any(|a| a == ["--ro-bind", f.root.to_str().unwrap(), "/workspace"])
        );
        for flag in [
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--disable-userns",
        ] {
            assert!(args.contains(&flag));
        }
        assert!(args.ends_with(&[
            "--",
            CHECK,
            "--taomni-verified-worker-v1",
            "pty",
            &f.preset.worker_sha256
        ]));
        assert!(!args.iter().any(|s| s.contains("original-host")
            || s.contains("TAOMNI_")
            || s.contains(".lease")
            || s.contains("model.sock")
            || *s == "--share-net"
            || *s == "--bind"));
        total += 1;
    }
    assert_eq!(total, 37);
}

fn assert_contents(mut sealed: &File, expected: &[u8]) {
    assert!(sealed.write_all(b"-").is_err());
    assert!(sealed.set_len(0).is_err());
    let mut bytes = Vec::new();
    sealed.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, expected);
}

#[test]
fn r1251_host_writes_after_capture_can_neither_edit_the_cli_nor_the_program() {
    let f = Fixture::new();
    let pair = f.pair().unwrap();
    fs::write(&f.cli, b"changed cli").unwrap();
    fs::write(&f.preset.executable, b"changed program").unwrap();
    assert!(!pair.worker.current(&f.preset.executable));
    assert!(!pair.check.current(&f.cli));
    assert_contents(pair.check.contents(), b"companion");
    assert_contents(pair.worker.contents(), b"program");
    assert!(f.pair().is_err());
}

#[test]
fn r1251_replace_either_identity_with_equal_bytes_after_command_preparation() {
    for worker in [true, false] {
        let f = Fixture::new();
        let (_cmd, sources) = f.command(f.pair().unwrap());
        let path = if worker { &f.preset.executable } else { &f.cli };
        let replacement = path.with_extension("new");
        sample(&replacement, &fs::read(path).unwrap());
        fs::rename(replacement, path).unwrap();
        assert!(!sources.current(&f.cli, &f.preset));
        let (_next, fresh) = f.command(f.pair().unwrap());
        assert!(fresh.current(&f.cli, &f.preset));
    }
}

#[test]
fn r1251_program_or_version_substitution_cannot_reuse_the_launch_check() {
    let mut f = Fixture::new();
    let (_cmd, sources) = f.command(f.pair().unwrap());
    f.preset.version = "other".into();
    assert!(!sources.current(&f.cli, &f.preset));
    f.preset.version = "approved".into();
    assert!(sources.current(&f.cli, &f.preset));
    let wrong_cli = f.preset.executable.clone();
    assert!(!sources.current(&wrong_cli, &f.preset));
    f.preset.cli_sha256 = f.preset.worker_sha256.clone();
    assert!(f.pair().is_err());
    assert!(Programs::capture(&wrong_cli, &f.preset, &|| true).is_err());
}

#[test]
fn r1251_replacement_while_copying_the_second_file_invalidates_the_first() {
    let mut f = Fixture::new();
    f.preset.cli_sha256 = sample(&f.cli, &vec![3; 512 * 1024]);
    let count = Cell::new(0);
    let pair = Programs::capture(&f.cli, &f.preset, &|| {
        count.set(count.get() + 1);
        if count.get() == 10 {
            let next = f.preset.executable.with_extension("next");
            sample(&next, b"program");
            fs::rename(next, &f.preset.executable).unwrap();
        }
        true
    });
    assert!(count.get() > 10);
    assert!(pair.is_err());
    assert!(f.pair().is_ok());
}

#[test]
fn r1251_early_and_late_interruptions_discard_the_pair_without_publishing_a_command() {
    let f = Fixture::new();
    let checks = Cell::new(0);
    let count = || {
        checks.set(checks.get() + 1);
        checks.get()
    };
    drop(Programs::capture(&f.cli, &f.preset, &|| count() > 0).unwrap());
    let total = checks.get();
    assert!(total > 6);
    for point in 1..=total {
        checks.set(0);
        assert!(Programs::capture(&f.cli, &f.preset, &|| count() != point).is_err());
        assert_eq!(checks.get(), point);
    }
}

#[test]
fn r1251_reject_profile_and_worktree_programs_or_linked_sources() {
    let f = Fixture::new();
    let allowed = |cli: &Path, preset: &Preset| eligible(cli, preset, &f.root, &f.profile);
    assert!(allowed(&f.cli, &f.preset));
    for dir in [&f.root, &f.profile] {
        let path = dir.join("program");
        assert!(!allowed(&path, &f.preset));
        let mut other = f.preset.clone();
        other.executable = path;
        assert!(!allowed(&f.cli, &other));
    }
    for source in [&f.cli, &f.preset.executable] {
        let alias = source.with_extension("alias");
        fs::hard_link(source, &alias).unwrap();
        assert!(f.pair().is_err());
        fs::remove_file(&alias).unwrap();
        fs::rename(source, &alias).unwrap();
        symlink(&alias, source).unwrap();
        assert!(f.pair().is_err());
        fs::remove_file(source).unwrap();
        fs::rename(&alias, source).unwrap();
        assert!(f.pair().is_ok());
    }
}

#[tokio::test]
async fn r1251_vault_lock_owner_loss_and_shutdown_before_preparation_refuse_both_images() {
    let f = Fixture::new();
    let owner = Arc::new(OrchestrationService::open_persistent(&f.profile, "launch").unwrap());
    let service = Arc::downgrade(&owner);
    let epoch = owner.vault_epoch();
    let prepare = |epoch| Programs::prepare(&f.cli, &f.preset, service.clone(), epoch);
    drop(prepare(epoch).await.unwrap());
    owner.on_vault_locked(1).unwrap();
    assert!(prepare(epoch).await.is_err());
    owner.on_vault_unlocked();
    assert!(prepare(epoch).await.is_err());
    let renewed = owner.vault_epoch();
    drop(prepare(renewed).await.unwrap());
    owner.shutdown();
    assert!(prepare(renewed).await.is_err());
    drop(owner);
    assert!(prepare(renewed).await.is_err());
}
