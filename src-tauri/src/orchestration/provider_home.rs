//! Linux provider identity lifecycle. Login seeds are provisioned by a trusted
//! local operator, never from the user's ordinary HOME. Only the known provider
//! credential file is copied; configs, plugins, caches and histories are not.
use super::contract::{ErrorCode, OrchestrationError};
use super::provider_private::{
    ensure_private_directory, private_directory, private_file, unavailable, valid_dispatch_id,
    write_private_file,
};
use serde::{Deserialize, Serialize};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const MAX_CREDENTIAL_BYTES: u64 = 1024 * 1024;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FileIdentity {
    dev: u64,
    ino: u64,
    bytes: u64,
    mtime: i64,
    mtime_nsec: i64,
}

fn file_identity(path: &Path) -> Result<FileIdentity, OrchestrationError> {
    let m = path.symlink_metadata().map_err(|_| unavailable())?;
    if !m.is_file() {
        return Err(unavailable());
    }
    Ok(FileIdentity {
        dev: m.dev(),
        ino: m.ino(),
        bytes: m.len(),
        mtime: m.mtime(),
        mtime_nsec: m.mtime_nsec(),
    })
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct HomeBinding {
    generation: String,
    provider: String,
    program: PathBuf,
    executable: FileIdentity,
    worktree: PathBuf,
    worktree_device: u64,
    worktree_inode: u64,
    read_only: bool,
    network: bool,
    login_revision: Option<FileIdentity>,
}

pub(super) struct HomeContext<'a> {
    pub profile: &'a Path,
    pub dispatch: &'a str,
    pub generation: &'a str,
    pub provider: &'a str,
    pub program: &'a Path,
    pub worktree: &'a Path,
    pub read_only: bool,
    pub network: bool,
    pub resume: bool,
}

fn missing_context() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.resumeContextMissing",
    )
}

fn credential_target(provider: &str) -> Option<(&'static str, &'static str)> {
    match provider {
        "claude-code" => Some((".claude", ".credentials.json")),
        "codex" => Some((".codex", "auth.json")),
        // ACP agents do not have a common credential-file contract.
        _ => None,
    }
}

fn login_seed(
    profile: &Path,
    provider: &str,
) -> Result<Option<(PathBuf, FileIdentity)>, OrchestrationError> {
    if credential_target(provider).is_none() {
        return Ok(None);
    }
    let root = profile.join("provider-login");
    let dir = root.join(provider);
    let seed = dir.join("credential.json");
    // An absent seed is not permission to read personal credentials. Some
    // providers (and isolated test fixtures) can initialize without one.
    match seed.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(unavailable()),
        Ok(_) => {}
    }
    private_directory(&root)?;
    private_directory(&dir)?;
    private_file(&seed)?;
    let identity = file_identity(&seed)?;
    if identity.bytes == 0 || identity.bytes > MAX_CREDENTIAL_BYTES {
        return Err(unavailable());
    }
    Ok(Some((seed, identity)))
}

pub(super) fn prepare(ctx: &HomeContext<'_>) -> Result<PathBuf, OrchestrationError> {
    if !valid_dispatch_id(ctx.dispatch) || !matches!(ctx.provider, "claude-code" | "codex" | "acp")
    {
        return Err(unavailable());
    }
    let homes = ctx.profile.join("provider-homes");
    let bindings = ctx.profile.join("provider-bindings");
    let home = homes.join(ctx.dispatch);
    let binding = bindings.join(format!("{}.json", ctx.dispatch));
    let seed = login_seed(ctx.profile, ctx.provider)?;
    let tree = ctx.worktree.symlink_metadata().map_err(|_| unavailable())?;
    let expected = HomeBinding {
        generation: ctx.generation.into(),
        provider: ctx.provider.into(),
        program: ctx.program.into(),
        executable: file_identity(ctx.program)?,
        worktree: ctx.worktree.into(),
        worktree_device: tree.dev(),
        worktree_inode: tree.ino(),
        read_only: ctx.read_only,
        network: ctx.network,
        login_revision: seed.as_ref().map(|(_, identity)| FileIdentity {
            dev: identity.dev,
            ino: identity.ino,
            bytes: identity.bytes,
            mtime: identity.mtime,
            mtime_nsec: identity.mtime_nsec,
        }),
    };
    if ctx.resume {
        // Context missing is distinct from a fresh launch. A lost HOME or a
        // changed executable, login identity, worktree or network policy must
        // never create a different session under a previous native session ID.
        for path in [&homes, &bindings, &home] {
            private_directory(path).map_err(|_| missing_context())?;
        }
        private_file(&binding).map_err(|_| missing_context())?;
        let actual: HomeBinding =
            serde_json::from_slice(&std::fs::read(&binding).map_err(|_| missing_context())?)
                .map_err(|_| missing_context())?;
        if actual != expected {
            return Err(missing_context());
        }
        return Ok(home);
    }
    ensure_private_directory(&homes)?;
    ensure_private_directory(&bindings)?;
    if binding.symlink_metadata().is_ok() {
        return Err(unavailable());
    }
    // Do not reuse a path from a previous generation, even if it is empty.
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&home)
        .map_err(|_| unavailable())?;
    let initialized = (|| {
        private_directory(&home)?;
        if let Some((path, identity)) = seed {
            let bytes = Zeroizing::new(std::fs::read(&path).map_err(|_| unavailable())?);
            if bytes.len() as u64 != identity.bytes || file_identity(&path)? != identity {
                return Err(unavailable());
            }
            let (dir, name) = credential_target(ctx.provider).ok_or_else(unavailable)?;
            let dir = home.join(dir);
            ensure_private_directory(&dir)?;
            write_private_file(&dir.join(name), bytes.as_slice())?;
        }
        write_private_file(
            &binding,
            &serde_json::to_vec(&expected).map_err(|_| unavailable())?,
        )
    })();
    if initialized.is_err() {
        // The directory was created by this invocation, before any process was
        // started. Existing identities and other attempts must remain intact.
        let _ = std::fs::remove_dir_all(&home);
        return initialized.map(|()| home);
    }
    Ok(home)
}

/// Only call after a terminal process-exit proof: a hibernated or unverified
/// actor still owns its context. No user-supplied path is accepted.
pub(super) fn remove_terminal_home(
    profile: &Path,
    dispatch: &str,
) -> Result<(), OrchestrationError> {
    if !valid_dispatch_id(dispatch) {
        return Err(unavailable());
    }
    let homes = profile.join("provider-homes");
    let bindings = profile.join("provider-bindings");
    let home = homes.join(dispatch);
    let binding = bindings.join(format!("{dispatch}.json"));
    if home.symlink_metadata().is_ok() {
        private_directory(&homes)?;
        private_directory(&home)?;
        std::fs::remove_dir_all(&home).map_err(|_| unavailable())?;
    }
    if binding.symlink_metadata().is_ok() {
        private_directory(&bindings)?;
        private_file(&binding)?;
        std::fs::remove_file(&binding).map_err(|_| unavailable())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_resume_and_terminal_cleanup_are_bound_to_the_exact_dispatch_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path();
        let root = profile.join("repo");
        std::fs::create_dir(&root).unwrap();
        let program = profile.join("provider");
        std::fs::write(&program, b"fixture").unwrap();
        let login = profile.join("provider-login");
        ensure_private_directory(&login).unwrap();
        let seed = login.join("codex");
        ensure_private_directory(&seed).unwrap();
        write_private_file(&seed.join("credential.json"), b"synthetic-auth").unwrap();
        std::fs::write(seed.join("untrusted-config"), "do not copy").unwrap();
        let mut ctx = HomeContext {
            profile,
            dispatch: "d1",
            generation: "g1",
            provider: "codex",
            program: &program,
            worktree: &root,
            read_only: true,
            network: false,
            resume: false,
        };
        let home = prepare(&ctx).unwrap();
        assert_eq!(
            std::fs::read(home.join(".codex/auth.json")).unwrap(),
            b"synthetic-auth"
        );
        assert!(!home.join("untrusted-config").exists());
        assert!(prepare(&ctx).is_err());
        ctx.resume = true;
        assert_eq!(prepare(&ctx).unwrap(), home);
        ctx.read_only = false;
        assert!(prepare(&ctx).is_err());
        ctx.read_only = true;
        ctx.generation = "g2";
        assert!(prepare(&ctx).is_err());
        ctx.generation = "g1";
        ctx.dispatch = "d2";
        assert!(prepare(&ctx).is_err());
        ctx.resume = false;
        let other = prepare(&ctx).unwrap();
        remove_terminal_home(profile, "d1").unwrap();
        assert!(!home.exists());
        assert!(other.exists());
        assert!(seed.join("credential.json").exists());
    }
}
