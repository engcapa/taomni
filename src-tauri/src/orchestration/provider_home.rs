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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    login_slot: Option<String>,
    #[serde(default)]
    billing: Option<super::billing_identity::Identity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    broker_witness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protocol_pin: Option<String>,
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

pub(super) fn credential_target(provider: &str) -> Option<(&'static str, &'static str)> {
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
    slot: Option<&str>,
) -> Result<Option<(PathBuf, FileIdentity)>, OrchestrationError> {
    if super::provider_label::owner_agent(provider).is_some() {
        // This provider accepts only signed gateway manifests. It never
        // reads a legacy seed or writes an API key to a worker home.
        if !super::model_gateway::reserved_slot(slot) {
            return if slot.is_none() {
                Ok(None)
            } else {
                Err(unavailable())
            };
        }
    } else if credential_target(provider).is_none() {
        return Ok(None);
    }
    let root = profile.join("provider-login");
    let mut dir = root.join(provider);
    if let Some(slot) = slot {
        if !super::provider_accounts::valid_slot(slot) {
            return Err(unavailable());
        }
        private_directory(&root)?;
        private_directory(&dir)?;
        let accounts = dir.join("accounts");
        private_directory(&accounts)?;
        dir = accounts.join(slot);
        private_directory(&dir)?;
    }
    let seed = dir.join("credential.json");
    // An absent seed is not permission to read personal credentials. Some
    // providers (and isolated test fixtures) can initialize without one.
    match seed.symlink_metadata() {
        Err(e) if slot.is_none() && e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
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

fn read_seed(
    path: &Path,
    identity: &FileIdentity,
) -> Result<Zeroizing<Vec<u8>>, OrchestrationError> {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| unavailable())?;
    let m = file.metadata().map_err(|_| unavailable())?;
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != unsafe { libc::geteuid() }
        || m.mode() & 0o077 != 0
        || m.dev() != identity.dev
        || m.ino() != identity.ino
    {
        return Err(unavailable());
    }
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(MAX_CREDENTIAL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unavailable())?;
    if bytes.len() as u64 != identity.bytes || file_identity(path)? != *identity {
        return Err(unavailable());
    }
    Ok(bytes)
}

pub(super) struct SignedLogin {
    pub login: super::billing_admission::Login,
    pub expires: i64,
    pub scope: Option<String>,
}

pub(super) fn login_identity(
    profile: &Path,
    provider: &str,
    slot: Option<&str>,
    now: i64,
) -> Result<Option<SignedLogin>, OrchestrationError> {
    let Some((path, revision)) = login_seed(profile, provider, slot)? else {
        return Ok(None);
    };
    let bytes = read_seed(&path, &revision)?;
    let Some((identity, witness, expires)) =
        super::billing_identity::verify_seed_window(&path, provider, &bytes, now)?
    else {
        return Ok(None);
    };
    signed_login(provider, slot, &bytes, identity, witness, expires).map(Some)
}

/// For the dedicated succession review only. This must never be used by
/// an active-login query or by dispatch admission.
pub(super) fn future_login(
    profile: &Path,
    provider: &str,
    slot: &str,
    now: i64,
    deadline: i64,
) -> Result<(i64, SignedLogin), OrchestrationError> {
    let (path, revision) = login_seed(profile, provider, Some(slot))?.ok_or_else(unavailable)?;
    let bytes = read_seed(&path, &revision)?;
    let (identity, witness, start, expires) =
        super::billing_identity::future_seed_window(&path, provider, &bytes, now, deadline)?;
    Ok((
        start,
        signed_login(provider, Some(slot), &bytes, identity, witness, expires)?,
    ))
}

fn signed_login(
    provider: &str,
    slot: Option<&str>,
    bytes: &[u8],
    identity: super::billing_identity::Identity,
    witness: String,
    expires: i64,
) -> Result<SignedLogin, OrchestrationError> {
    let (ceiling, scope) = if super::model_gateway::reserved_slot(slot) {
        let manifest = super::model_gateway::Manifest::parse(provider, bytes)?;
        (
            manifest.ceiling(&identity)?,
            Some(manifest.rotation_scope()),
        )
    } else {
        (None, None)
    };
    Ok(SignedLogin {
        login: super::billing_admission::Login {
            identity,
            witness,
            slot: slot.map(str::to_owned),
            ceiling,
        },
        expires,
        scope,
    })
}

pub(super) fn manifest(
    profile: &Path,
    provider: &str,
    slot: &str,
    dispatch: &str,
) -> Result<super::model_gateway::Manifest, OrchestrationError> {
    let (path, revision) = login_seed(profile, provider, Some(slot))?.ok_or_else(unavailable)?;
    let bytes = read_seed(&path, &revision)?;
    let (identity, proof) = super::billing_identity::verify_seed_proof(
        &path,
        provider,
        &bytes,
        super::store::now_ms(),
    )?
    .ok_or_else(unavailable)?;
    super::billing_admission::verify_launch(dispatch, Some(&identity))?;
    super::billing_admission::verify_proof(dispatch, Some(&proof))?;
    super::model_gateway::Manifest::parse(provider, &bytes)
}

// Recheck the actual per-dispatch credential used by the actor, not just
// the operator's seed. An independently refreshed HOME cannot inherit the
// original billing identity without a new verified launch.
fn verify_home_credential(
    home: &Path,
    provider: &str,
    expected: &[u8],
) -> Result<(), OrchestrationError> {
    let (dir, name) = credential_target(provider).ok_or_else(missing_context)?;
    let parent = home.join(dir);
    private_directory(home)?;
    private_directory(&parent)?;
    let path = parent.join(name);
    private_file(&path)?;
    let bytes = read_seed(&path, &file_identity(&path)?)?;
    if bytes.as_slice() != expected {
        return Err(missing_context());
    }
    Ok(())
}

pub(super) fn current_billing_identity(
    profile: &Path,
    dispatch: &str,
    provider: &str,
    generation: &str,
    now: i64,
) -> Result<Option<super::billing_identity::Identity>, OrchestrationError> {
    if !valid_dispatch_id(dispatch) {
        return Err(unavailable());
    }
    let dir = profile.join("provider-bindings");
    let path = dir.join(format!("{dispatch}.json"));
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(_) => {}
        Err(_) => return Err(unavailable()),
    }
    private_directory(&dir)?;
    private_file(&path)?;
    let active: HomeBinding =
        serde_json::from_slice(&std::fs::read(path).map_err(|_| unavailable())?)
            .map_err(|_| unavailable())?;
    if active.billing.is_none() {
        return Ok(None);
    }
    if active.provider != provider || active.generation != generation {
        return Err(missing_context());
    }
    let (path, revision) =
        login_seed(profile, provider, active.login_slot.as_deref())?.ok_or_else(missing_context)?;
    if Some(&revision) != active.login_revision.as_ref() {
        return Err(missing_context());
    }
    let bytes = read_seed(&path, &revision)?;
    if super::billing_identity::verify_seed(&path, provider, &bytes, now)? != active.billing {
        return Err(missing_context());
    }
    let homes = profile.join("provider-homes");
    private_directory(&homes)?;
    if super::model_gateway::reserved_slot(active.login_slot.as_deref()) {
        let (_, witness) =
            super::billing_identity::verify_seed_proof(&path, provider, &bytes, now)?
                .ok_or_else(missing_context)?;
        if active.broker_witness.as_ref() != Some(&witness) {
            return Err(missing_context());
        }
        private_directory(&homes.join(dispatch))?;
    } else {
        verify_home_credential(&homes.join(dispatch), provider, &bytes)?;
    }
    Ok(active.billing)
}

#[cfg(test)]
pub(super) fn prepare(ctx: &HomeContext<'_>) -> Result<PathBuf, OrchestrationError> {
    prepare_bound(ctx, None)
}

pub(super) fn prepare_bound(
    ctx: &HomeContext<'_>,
    protocol_pin: Option<String>,
) -> Result<PathBuf, OrchestrationError> {
    if !valid_dispatch_id(ctx.dispatch)
        || !matches!(
            ctx.provider,
            "claude-code" | "codex" | "acp" | "google-gemini" | "deepseek"
        )
    {
        return Err(unavailable());
    }
    let homes = ctx.profile.join("provider-homes");
    let bindings = ctx.profile.join("provider-bindings");
    let home = homes.join(ctx.dispatch);
    let binding = bindings.join(format!("{}.json", ctx.dispatch));
    if ctx.network {
        return Err(unavailable());
    }
    let login_slot = super::billing_admission::launch_slot(ctx.dispatch)?;
    if super::provider_label::owner_agent(ctx.provider).is_some()
        && (!ctx.read_only
            || ctx.resume
            || !super::model_gateway::reserved_slot(login_slot.as_deref())
            || !super::billing_admission::attested_launch(ctx.dispatch))
    {
        return Err(unavailable());
    }
    let seed = login_seed(ctx.profile, ctx.provider, login_slot.as_deref())?;
    let credential = seed
        .as_ref()
        .map(|(path, revision)| read_seed(path, revision))
        .transpose()?;
    let verified = match (&seed, &credential) {
        (Some((path, _)), Some(bytes)) => super::billing_identity::verify_seed_proof(
            path,
            ctx.provider,
            bytes,
            super::store::now_ms(),
        )?,
        _ => None,
    };
    super::billing_admission::verify_proof(
        ctx.dispatch,
        verified.as_ref().map(|(_, digest)| digest.as_str()),
    )?;
    let broker = super::model_gateway::reserved_slot(login_slot.as_deref());
    let broker_witness = if broker {
        super::model_gateway::Manifest::parse(
            ctx.provider,
            credential.as_ref().ok_or_else(unavailable)?,
        )?;
        Some(verified.as_ref().ok_or_else(unavailable)?.1.clone())
    } else {
        None
    };
    let billing = verified.map(|(identity, _)| identity);
    super::billing_admission::verify_launch(ctx.dispatch, billing.as_ref())?;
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
        login_slot,
        billing,
        broker_witness,
        protocol_pin,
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
        if broker && ctx.provider == "codex" {
            private_directory(&home.join(".codex")).map_err(|_| missing_context())?;
        }
        if !broker && expected.billing.is_some() {
            verify_home_credential(
                &home,
                ctx.provider,
                credential.as_ref().ok_or_else(missing_context)?,
            )?;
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
        if broker && ctx.provider == "codex" {
            // CODEX_HOME must already exist. Never seed auth.json for the broker.
            ensure_private_directory(&home.join(".codex"))?;
        }
        if let Some(bytes) = credential.filter(|_| !broker) {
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
) -> Result<Vec<PathBuf>, OrchestrationError> {
    let mut archived = Vec::new();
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
        // Only the provider-specific transcript directories are retained for
        // opt-in usage reconciliation. Never keep the writable HOME as a
        // resumable context, or copy the known credential/config directories.
        if binding.symlink_metadata().is_ok() {
            private_directory(&bindings)?;
            private_file(&binding)?;
            let owner: HomeBinding =
                serde_json::from_slice(&std::fs::read(&binding).map_err(|_| unavailable())?)
                    .map_err(|_| unavailable())?;
            // Do not let a transcript collision or an unavailable archive
            // keep the known credential copy around. Never follow a replaced
            // credential parent outside this dispatch.
            if let Some((dir, name)) = credential_target(&owner.provider) {
                let parent = home.join(dir);
                match parent.symlink_metadata() {
                    Ok(meta)
                        if meta.is_dir()
                            && parent.canonicalize().map_err(|_| unavailable())? == parent =>
                    {
                        match std::fs::remove_file(parent.join(name)) {
                            Ok(()) => {}
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                            Err(_) => return Err(unavailable()),
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    _ => return Err(unavailable()),
                }
            }
            let paths: &[(&str, &str)] = match owner.provider.as_str() {
                "claude-code" => &[(".claude/projects", "projects")],
                "codex" => &[
                    (".codex/sessions", "sessions"),
                    (".codex/archived_sessions", "archived_sessions"),
                ],
                _ => &[],
            };
            for (relative, name) in paths {
                let source = home.join(relative);
                match source.symlink_metadata() {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Ok(m)
                        if m.is_dir()
                            && source.canonicalize().map_err(|_| unavailable())? == source => {}
                    _ => return Err(unavailable()),
                }
                let archive_root = profile.join("provider-history");
                ensure_private_directory(&archive_root)?;
                let archive = archive_root.join(dispatch);
                ensure_private_directory(&archive)?;
                let target = archive.join(name);
                if target.symlink_metadata().is_ok() {
                    return Err(unavailable());
                }
                // Rename preserves file identity and thus existing scan cursors.
                std::fs::rename(source, &target).map_err(|_| unavailable())?;
                archived.push(target);
            }
        }
        std::fs::remove_dir_all(&home).map_err(|_| unavailable())?;
    }
    if binding.symlink_metadata().is_ok() {
        private_directory(&bindings)?;
        private_file(&binding)?;
        std::fs::remove_file(&binding).map_err(|_| unavailable())?;
    }
    Ok(archived)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r117_restore_requires_the_original_acp_peer_binding() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path();
        let program = profile.join("executable");
        std::fs::write(&program, b"fixture").unwrap();
        let mut ctx = HomeContext {
            profile,
            dispatch: "d1",
            generation: "g",
            provider: "acp",
            program: &program,
            worktree: profile,
            read_only: true,
            network: false,
            resume: false,
        };
        let bound = Some("a".repeat(64));
        let home = prepare_bound(&ctx, bound.clone()).unwrap();
        ctx.resume = true;
        assert!(prepare(&ctx).is_err());
        assert!(prepare_bound(&ctx, Some("b".repeat(64))).is_err());
        assert_eq!(prepare_bound(&ctx, bound).unwrap(), home);
    }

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
        ctx.network = true;
        assert!(prepare(&ctx).is_err());
        ctx.network = false;
        ctx.generation = "g2";
        assert!(prepare(&ctx).is_err());
        ctx.generation = "g1";
        ctx.dispatch = "d2";
        assert!(prepare(&ctx).is_err());
        ctx.resume = false;
        let other = prepare(&ctx).unwrap();
        let log_dir = home.join(".codex/sessions");
        std::fs::create_dir(&log_dir).unwrap();
        std::fs::write(log_dir.join("usage.jsonl"), b"fixture\n").unwrap();
        remove_terminal_home(profile, "d1").unwrap();
        assert!(!home.exists());
        assert_eq!(
            std::fs::read(profile.join("provider-history/d1/sessions/usage.jsonl")).unwrap(),
            b"fixture\n"
        );
        assert!(!profile.join("provider-history/d1/auth.json").exists());
        assert!(other.exists());
        std::fs::create_dir(other.join(".codex/sessions")).unwrap();
        let second = profile.join("provider-history/d2");
        ensure_private_directory(&second).unwrap();
        std::fs::create_dir(second.join("sessions")).unwrap();
        assert!(remove_terminal_home(profile, "d2").is_err());
        assert!(!other.join(".codex/auth.json").exists());
        assert!(other.join(".codex/sessions").is_dir());
        assert!(seed.join("credential.json").exists());
    }
}
