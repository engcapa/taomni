//! One-shot, same-target undo. A browser/worker never supplies a backup
//! pathname. Keep only ownership and immutable identity in the local DB.
use super::contract::{ErrorCode, OrchestrationError};
use super::store::OrchestrationStore;
use crate::viewer::paths::ScopedRoot;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use uuid::Uuid;

type Result<T> = std::result::Result<T, OrchestrationError>;

fn stale() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
}

fn unknown() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::EffectUnknown,
        false,
        "orch.error.documentUndoUnknown",
    )
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Identity {
    file: String,
    digest: String,
    mode: u32,
}

fn identity(dir: &ScopedRoot, leaf: &str) -> Result<Identity> {
    let before = dir
        .stat_regular_leaf_exact_unix(leaf)
        .map_err(|_| stale())?;
    let file = dir.open(leaf).map_err(|_| stale())?;
    let meta = file.metadata().map_err(|_| stale())?;
    let id = super::local_document::file_identity(&file)?;
    let bytes = super::local_document::read_bounded(&file, &meta)?;
    if before
        != dir
            .stat_regular_leaf_exact_unix(leaf)
            .map_err(|_| stale())?
        || !dir.is_current_exact_unix().unwrap_or(false)
    {
        return Err(stale());
    }
    Ok(Identity {
        file: id,
        mode: meta.mode() & 0o777,
        digest: hex::encode(Sha256::digest(bytes)),
    })
}

struct Target {
    parent: ScopedRoot,
    vault: ScopedRoot,
    leaf: String,
    scope: String,
}

fn target(profile: &Path, args: &Value, binding: &str) -> Result<Target> {
    let root = Path::new(args["worktreeRoot"].as_str().ok_or_else(stale)?);
    let rel = args["path"].as_str().ok_or_else(stale)?;
    let tree = ScopedRoot::new_exact_unix(root).map_err(|_| stale())?;
    let (parent, leaf) = tree.pin_parent_exact_unix(rel).map_err(|_| stale())?;
    let folder = profile.join("document-undo");
    if folder.starts_with(root) || root.starts_with(&folder) {
        return Err(stale());
    }
    super::provider_private::private_directory(&folder)?;
    let vault = ScopedRoot::new_exact_unix(&folder).map_err(|_| stale())?;
    let mut ids = Vec::new();
    for dir in [&tree, &parent, &vault] {
        let meta = dir.path.symlink_metadata().map_err(|_| stale())?;
        if !dir.is_current_exact_unix().unwrap_or(false) {
            return Err(stale());
        }
        ids.push((meta.dev(), meta.ino()));
    }
    let scope = hex::encode(Sha256::digest(json!([binding, root, rel, ids]).to_string()));
    Ok(Target {
        parent,
        vault,
        leaf,
        scope,
    })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history: Option<history::Location>,
    scope: String,
    name: String,
    saved: Identity,
    written: Identity,
    completed: bool,
}

fn valid_name(name: &str) -> bool {
    name.strip_prefix(".taomni-undo-").is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix.len() <= 64
            && suffix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

pub(super) fn register(
    store: &OrchestrationStore,
    profile: &Path,
    args: &Value,
    binding: &str,
    receipt: &mut Value,
    dispatch: Option<&str>,
    now: i64,
) -> Result<()> {
    let Some(path) = receipt["undoBackupPath"].as_str() else {
        return Ok(());
    };
    let target = target(profile, args, binding).map_err(|_| unknown())?;
    let name = Path::new(path)
        .file_name()
        .and_then(|v| v.to_str())
        .filter(|v| valid_name(v))
        .ok_or_else(unknown)?;
    if target.vault.path.join(name) != Path::new(path) {
        return Err(unknown());
    }
    let saved = identity(&target.vault, name).map_err(|_| unknown())?;
    let written = identity(&target.parent, &target.leaf).map_err(|_| unknown())?;
    if args["expectedSha256"] != saved.digest || receipt["sha256"] != written.digest {
        return Err(unknown());
    }
    let ticket = Ticket {
        history: dispatch.map(|id| history::Location {
            dispatch: id.into(),
            generation: store.generation().into(),
            relative: args["path"].as_str().unwrap_or_default().into(),
            binding: binding.into(),
            created: now,
        }),
        scope: target.scope,
        name: name.into(),
        saved,
        written,
        completed: false,
    };
    let id = Uuid::new_v4().to_string();
    store
        .conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
            params![
                format!("document.undo.v1.{id}"),
                json!(ticket).to_string(),
                now
            ],
        )
        .map_err(|_| unknown())?;
    receipt["undoId"] = json!(id);
    receipt["restoreSha256"] = json!(ticket.saved.digest);
    receipt
        .as_object_mut()
        .ok_or_else(unknown)?
        .remove("undoBackupPath");
    Ok(())
}

fn bound_ticket(
    store: &OrchestrationStore,
    profile: &Path,
    args: &Value,
    binding: &str,
) -> Result<(Uuid, String, Ticket, Target)> {
    if args.get("content").is_some() || args.get("undoBackupPath").is_some() {
        return Err(stale());
    }
    let id = Uuid::parse_str(args["undoId"].as_str().ok_or_else(stale)?).map_err(|_| stale())?;
    let key = format!("document.undo.v1.{id}");
    let raw: String = store
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key=?1",
            [&key],
            |r| r.get(0),
        )
        .map_err(|_| stale())?;
    let ticket: Ticket = serde_json::from_str(&raw).map_err(|_| stale())?;
    let t = target(profile, args, binding)?;
    if !valid_name(&ticket.name)
        || ticket.scope != t.scope
        || args["expectedSha256"] != ticket.written.digest
        || args["restoreSha256"] != ticket.saved.digest
    {
        return Err(stale());
    }
    Ok((id, key, ticket, t))
}

fn verify(
    store: &OrchestrationStore,
    profile: &Path,
    args: &Value,
    binding: &str,
) -> Result<(Uuid, String, Ticket, Target)> {
    let (id, key, ticket, t) = bound_ticket(store, profile, args, binding)?;
    if ticket.completed
        || args.get("undoStatus").is_some()
        || identity(&t.vault, &ticket.name)? != ticket.saved
        || identity(&t.parent, &t.leaf)? != ticket.written
        || !t
            .vault
            .absent_leaf_exact_unix(&format!(".taomni-recover-{id}"))
            .unwrap_or(false)
    {
        return Err(stale());
    }
    Ok((id, key, ticket, t))
}

// Observe only. The names, file identities and digests come from the original
// record. A stage without publication must never be mistaken for a restored file.
pub(super) fn status(
    store: &OrchestrationStore,
    profile: &Path,
    args: &Value,
    binding: &str,
) -> Result<Value> {
    if args["undoStatus"] != true
        || args.as_object().is_none_or(|o| {
            o.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "action"
                        | "path"
                        | "worktreeRoot"
                        | "undoId"
                        | "expectedSha256"
                        | "restoreSha256"
                        | "undoStatus"
                )
            })
        })
    {
        return Err(stale());
    }
    let (id, _, ticket, t) = bound_ticket(store, profile, args, binding)?;
    let recovery = format!(".taomni-recover-{id}");
    let read = |dir: &ScopedRoot, leaf: &str| -> Result<Option<Identity>> {
        if dir.absent_leaf_exact_unix(leaf).map_err(|_| unknown())? {
            Ok(None)
        } else {
            identity(dir, leaf).map(Some)
        }
    };
    let observe = || -> Result<_> {
        let result = (
            read(&t.parent, &t.leaf)?,
            read(&t.vault, &ticket.name)?,
            read(&t.vault, &recovery)?,
        );
        if !t.parent.is_current_exact_unix().unwrap_or(false)
            || !t.vault.is_current_exact_unix().unwrap_or(false)
        {
            return Err(unknown());
        }
        Ok(result)
    };
    let evidence = observe()?;
    if evidence != observe()? {
        return Err(unknown());
    }
    let state = match evidence {
        (Some(live), Some(saved), None)
            if !ticket.completed && live == ticket.written && saved == ticket.saved =>
        {
            "ready"
        }
        (None, Some(saved), Some(held))
            if !ticket.completed && saved == ticket.saved && held == ticket.written =>
        {
            "staged"
        }
        (Some(live), None, Some(held))
            if live.file == ticket.saved.file
                && live.digest == ticket.saved.digest
                && held == ticket.written
                && live.mode == ticket.written.mode =>
        {
            if ticket.completed {
                "restored"
            } else {
                "published_unrecorded"
            }
        }
        _ => "unknown",
    };
    Ok(json!({"undoStatus":state,"readOnly":true}))
}

pub(super) fn request_approval(
    store: &mut OrchestrationStore,
    principal: &super::contract::AuthenticatedPrincipal,
    profile: &Path,
    args: &Value,
    binding: &str,
    now: i64,
    grant_expires: i64,
) -> Result<Value> {
    let (_, _, ticket, _) = verify(store, profile, args, binding)?;
    if args.as_object().is_none_or(|v| {
        v.keys().any(|k| {
            !matches!(
                k.as_str(),
                "action" | "path" | "worktreeRoot" | "undoId" | "expectedSha256" | "restoreSha256"
            )
        })
    }) {
        return Err(stale());
    }
    let path = args["path"].as_str().ok_or_else(stale)?;
    let summary = format!(
        "Undo {path} · SHA-256 {} → {}",
        ticket.written.digest, ticket.saved.digest
    );
    review::request(
        store,
        principal,
        args,
        "document.undo.once",
        summary,
        now,
        grant_expires,
    )
}

#[path = "document_expiry/mod.rs"]
pub(crate) mod expiry;

#[path = "document_retirement.rs"]
pub(super) mod retirement;

#[path = "document_history.rs"]
pub(crate) mod history;

#[path = "document_review.rs"]
pub(super) mod review;

pub(super) fn restore(
    store: &OrchestrationStore,
    profile: &Path,
    args: &Value,
    binding: &str,
) -> Result<Value> {
    let (id, key, mut ticket, t) = verify(store, profile, args, binding)?;
    // Keep the snapshot private until publication. Restore the original
    // ordinary mode bits through this same open file, never a reopened path.
    let saved_file = t.vault.open(&ticket.name).map_err(|_| stale())?;
    if super::local_document::file_identity(&saved_file)? != ticket.saved.file {
        return Err(stale());
    }
    // Move the actual leaf to private recovery storage without replacement.
    // If either directory moved, or the actual leaf isn't what we approved,
    // put it back exclusively. Cross-device moves are never emulated.
    let recovery = format!(".taomni-recover-{id}");
    t.parent
        .rename_into(&t.leaf, &t.vault, &recovery)
        .map_err(|_| stale())?;
    let publish = || -> Result<()> {
        if identity(&t.vault, &recovery)? != ticket.written
            || identity(&t.vault, &ticket.name)? != ticket.saved
            || !t.parent.is_current_exact_unix().unwrap_or(false)
        {
            return Err(stale());
        }
        t.vault
            .rename_into(&ticket.name, &t.parent, &t.leaf)
            .map_err(|_| stale())
    };
    if let Err(error) = publish() {
        t.vault
            .rename_into(&recovery, &t.parent, &t.leaf)
            .map_err(|_| unknown())?;
        return Err(error);
    }
    if identity(&t.parent, &t.leaf).map_err(|_| unknown())? != ticket.saved {
        return Err(unknown());
    }
    use std::os::unix::fs::PermissionsExt;
    saved_file
        .set_permissions(std::fs::Permissions::from_mode(ticket.written.mode))
        .and_then(|_| saved_file.sync_all())
        .map_err(|_| unknown())?;
    ticket.saved.mode = ticket.written.mode;
    if identity(&t.parent, &t.leaf).map_err(|_| unknown())? != ticket.saved
        || identity(&t.vault, &recovery).map_err(|_| unknown())? != ticket.written
    {
        return Err(unknown());
    }
    ticket.completed = true;
    if store
        .conn
        .execute(
            "UPDATE settings SET value_json=?2, updated_at=?3 WHERE key=?1",
            params![key, json!(ticket).to_string(), super::store::now_ms()],
        )
        .map_err(|_| unknown())?
        != 1
    {
        return Err(unknown());
    }
    // The pre-undo version is kept outside the worktree for manual recovery.
    Ok(
        json!({"action":args["action"],"path":args["path"],"sha256":ticket.saved.digest,
        "restored":true,"undoAvailable":false}),
    )
}

#[test]
fn r67_document_undo_requires_same_live_path_digest_and_confirmation() {
    use super::contract::{
        AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    };
    use super::service::OrchestrationService;
    use super::store::now_ms;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let root = dir.join("tree");
    let profile = dir.join("profile");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&profile).unwrap();
    let service = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let caller = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let execute = |params: Value| {
        service.execute(
            &caller,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: Uuid::new_v4().to_string(),
                command: "domain.execute".into(),
                params,
            },
        )
    };
    let path = root.join("file.md");
    let digest = |s: &str| hex::encode(Sha256::digest(s.as_bytes()));
    std::fs::write(&path, "before").unwrap();
    let edit = execute(
        json!({"action":"document.edit","worktreeRoot":root,"path":"file.md",
        "content":"after","expectedSha256":digest("before"),"humanConfirmed":true}),
    );
    assert!(edit.ok, "{edit:?}");
    let receipt = edit.result.unwrap();
    assert!(receipt.get("undoBackupPath").is_none());
    let args = json!({"action":"document.edit","worktreeRoot":root,"path":"file.md",
        "undoId":receipt["undoId"],"restoreSha256":digest("before"),"expectedSha256":digest("after"),"humanConfirmed":true});
    for (key, value) in [
        ("humanConfirmed", json!(false)),
        ("content", json!("alternate")),
        ("path", json!("other.md")),
        ("restoreSha256", json!(digest("other"))),
        ("action", json!("notes.write")),
    ] {
        let mut changed = args.clone();
        changed[key] = value;
        assert!(!execute(changed).ok);
    }
    std::fs::write(&path, "later").unwrap();
    assert!(!execute(args.clone()).ok);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "later");
    let held = root.join("other.md");
    std::fs::rename(&path, &held).unwrap();
    std::fs::write(&path, "after").unwrap();
    assert!(!execute(args.clone()).ok);
    std::fs::rename(&held, &path).unwrap();
    std::fs::write(&path, "after").unwrap();
    let done = execute(args.clone());
    assert!(done.ok, "{done:?}");
    assert_eq!(done.result.unwrap()["restored"], true);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "before");
    assert!(!execute(args).ok);
}

#[test]
fn r72_undo_status_observes_interrupted_publication_without_changing_files() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("tree");
    let profile = base.join("profile");
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&profile).unwrap();
    let path = root.join("doc.txt");
    std::fs::write(&path, "current").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o750)).unwrap();
    let vault = profile.join("document-undo");
    super::provider_private::ensure_private_directory(&vault).unwrap();
    let backup = vault.join(".taomni-undo-abc");
    std::fs::write(&backup, "original").unwrap();
    std::fs::set_permissions(&backup, std::fs::Permissions::from_mode(0o600)).unwrap();
    let digest = |s: &str| hex::encode(Sha256::digest(s.as_bytes()));
    let mut receipt = json!({"undoBackupPath":backup,"sha256":digest("current")});
    let mut args = json!({"action":"document.edit","worktreeRoot":root,"path":"doc.txt",
        "expectedSha256":digest("original")});
    register(&store, &profile, &args, "binding", &mut receipt, None, 1).unwrap();
    args["undoId"] = receipt["undoId"].clone();
    args["restoreSha256"] = args["expectedSha256"].clone();
    args["expectedSha256"] = receipt["sha256"].clone();
    let mut query = args.clone();
    query["undoStatus"] = json!(true);
    let observe = || status(&store, &profile, &query, "binding").unwrap()["undoStatus"].clone();
    assert!(status(&store, &profile, &query, "other").is_err());
    assert_eq!(observe(), "ready");
    let held = vault.join(format!(
        ".taomni-recover-{}",
        args["undoId"].as_str().unwrap()
    ));
    std::fs::rename(&path, &held).unwrap();
    assert_eq!(observe(), "staged");
    assert!(!path.exists());
    assert!(restore(&store, &profile, &args, "binding").is_err());
    std::fs::rename(&held, &path).unwrap();
    // Simulate loss of the database commit after successful file publication.
    store.conn.execute_batch("BEGIN").unwrap();
    restore(&store, &profile, &args, "binding").unwrap();
    assert_eq!(observe(), "restored");
    assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o750);
    store.conn.execute_batch("ROLLBACK").unwrap();
    assert_eq!(observe(), "published_unrecorded");
    assert!(restore(&store, &profile, &args, "binding").is_err());
    assert_eq!(std::fs::read_to_string(held).unwrap(), "current");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
    std::fs::write(&path, "changed").unwrap();
    assert_eq!(observe(), "unknown");
}
