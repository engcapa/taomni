//! Single-claim disclosure from an owned worktree. The directory selector
//! and the include graph have separate plans, authorities, inputs and outputs.
//! They share the review lifetime, live binding, and receipt state machine.
use super::{
    Access, Failure, Operation, OrchestrationService, OrchestrationStore, Projection, Resource,
    Result, Review, SELECTED_LIST, Scope, denied, now_ms, workspace,
};
use crate::orchestration::local_workbook::public_archive::permitted_projection as permitted;
use crate::orchestration::{
    file_stat,
    git_branch_read::{Target, selected_directory_head},
};
use crate::viewer::ScopedRoot;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroize;

mod delivery;
mod owner;
pub(super) use owner::{GraphRequest, Request};

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Kind {
    RegularFile,
    Directory,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Folder {
    relative: String,
    kind: Kind,
    maximum: u8,
}

impl Drop for Folder {
    fn drop(&mut self) {
        self.relative.zeroize();
    }
}

#[derive(PartialEq, Eq)]
struct Image {
    head: [u8; 32],
    revision: [u8; 32],
    names: Vec<String>,
}

impl Drop for Image {
    fn drop(&mut self) {
        self.names.zeroize();
    }
}

// A deliberately smaller alphabet than fs.list. The common Unix scanner
// independently excludes aliases, private names and non-ordinary entries.
fn public_name(name: &str) -> bool {
    name.len() <= 96
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && !name.ends_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        && {
            let lower = name.to_ascii_lowercase();
            ![
                "secret",
                "key",
                "token",
                "password",
                "passphrase",
                "passwd",
                "credential",
                "private",
                "accesscode",
                "auth",
                "vault",
                "cookie",
                "session",
                "apikey",
                "ssh",
                "wallet",
                "netrc",
                "kubeconfig",
                "shadow",
                "id_rsa",
                "id_ecdsa",
                "id_ed25519",
                "ghp_",
                "github_pat_",
                "sk-",
                "bearer",
                "xoxb",
                "aiza",
                ".p12",
                ".pfx",
                ".env",
                ".jks",
                ".kdbx",
                ".pem",
            ]
            .iter()
            .any(|part| lower.contains(*part))
        }
}

// Apply the existing ZIP disclosure exclusions to each name and both
// joined representations, without dropping any item from the reviewed set.
fn public_series<'a>(names: impl Iterator<Item = &'a str>) -> bool {
    let mut full = zeroize::Zeroizing::new(String::new());
    let mut stems = zeroize::Zeroizing::new(String::new());
    for name in names {
        let lower = name.to_ascii_lowercase();
        if !permitted(&lower) {
            return false;
        }
        let stem = lower.rsplit_once('.').map_or(lower.as_str(), |v| v.0);
        full.extend(lower.chars().filter(char::is_ascii_alphanumeric));
        stems.extend(stem.chars().filter(char::is_ascii_alphanumeric));
    }
    permitted(&full) && permitted(&stems)
}

impl Folder {
    fn capture(&self, target: &Target, vault: u64) -> Result<Image> {
        // Root or one direct child only. The existing descriptor walk
        // pins both ends and includes non-disclosed types in the revision.
        if !(1..=32).contains(&self.maximum)
            || !(self.relative == "." || public_name(&self.relative))
        {
            return Err(denied());
        }
        let head = selected_directory_head(target)?;
        let (revision, entries) =
            file_stat::selected_image(&target.worktree, &self.relative, vault)?;
        let names: Vec<_> = entries
            .into_iter()
            .filter(|(name, directory)| {
                *directory == (self.kind == Kind::Directory) && public_name(name)
            })
            .map(|(name, _)| name)
            .collect();
        if names.len() > usize::from(self.maximum)
            || !public_series(names.iter().map(String::as_str))
            || names.windows(2).any(|pair| pair[0] >= pair[1])
            || selected_directory_head(target)? != head
        {
            return Err(denied());
        }
        Ok(Image {
            head,
            revision,
            names,
        })
    }
}

// Bind the exact original plan, its authorization, and the worktree row.
// Same path, new registration or a changed project must invalidate a review.
fn registration(store: &OrchestrationStore, access: &Access) -> Result<String> {
    if !access.scope.worktree_selection() || access.generation != store.generation() {
        return Err(denied());
    }
    let tree = access.worktree.as_ref().ok_or_else(denied)?;
    let stamp:String = store.conn.query_row(
        "SELECT json_array(w.id,w.created_at,w.repo_root,w.branch,w.worktree_path,w.base_commit,
            r.project_id,r.base_ref,r.pinned_repo_root,r.pinned_base_commit,r.created_at,
            t.branch,t.created_at,t.spec_json,t.requested_scope_json,t.revision,p.value_json,p.updated_at)
         FROM tasks t JOIN runs r ON t.run_id=r.id
         JOIN settings p ON p.key='worker.session.plan.v1.'||t.id
         JOIN worktrees w ON w.owner_dispatch_id=t.active_dispatch_id AND w.task_id=t.id AND w.run_id=r.id
         WHERE r.id=?1 AND t.id=?2 AND t.active_dispatch_id=?3 AND t.revision=?4
           AND t.agent_id=?5 AND t.agent_id=r.lead_agent AND t.role='worker'
           AND t.state='running' AND r.state='active' AND r.coordinator_principal='desktop-human'
           AND json_type(t.spec_json,'$.planOnly')='false'
           AND json_extract(t.spec_json,'$.approvedBy')='desktop-human'
           AND json_extract(t.spec_json,'$.approvedAtMs')=p.updated_at
           AND json_extract(t.spec_json,'$.projectId')=r.project_id
           AND json_extract(t.spec_json,'$.baseRef')=r.base_ref
           AND json_array_length(t.requested_scope_json)=2
           AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
           AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value=?6)
           AND p.value_json=json_object('generation',?7,'run',r.id,'agent',t.agent_id,'action',?6)
           AND w.quarantined=0 AND w.worktree_path=?8 AND w.branch=?9 AND w.base_commit=?10
           AND (r.pinned_repo_root IS NULL OR r.pinned_repo_root=w.repo_root)
           AND (r.pinned_base_commit IS NULL OR r.pinned_base_commit=w.base_commit)
           AND NOT EXISTS(SELECT 1 FROM tasks other WHERE other.run_id=r.id AND other.id!=t.id)",
        params![access.run,access.task,access.dispatch,access.revision,access.agent,access.scope.action(),
            access.generation,tree.worktree.to_str().ok_or_else(denied)?,tree.branch,tree.base],
        |r|r.get(0),
    ).map_err(|_|denied())?;
    Ok(hex::encode(Sha256::digest(stamp.as_bytes())))
}

enum Snapshot {
    Directory {
        folder: Folder,
        pins: [ScopedRoot; 2],
        image: Image,
    },
    Graph(Box<workspace::include_graph::Index>),
}

#[derive(Clone, Copy)]
struct Window {
    began: i64,
    deadline: Instant,
    expires: i64,
}

impl Window {
    fn new(access: &Access, expires: i64) -> Result<Self> {
        let began = now_ms();
        let duration = expires.saturating_sub(began);
        if !(1..=60_000).contains(&duration) || expires > access.deadline {
            return Err(denied());
        }
        Ok(Self {
            began,
            deadline: Instant::now() + Duration::from_millis(duration as u64),
            expires,
        })
    }
    fn live(self) -> bool {
        (self.began..self.expires).contains(&now_ms()) && Instant::now() < self.deadline
    }
}

pub(super) struct Input {
    subscriber: String,
    snapshot: Snapshot,
    target: Target,
    vault: u64,
    invalidated: AtomicBool,
    registration: String,
    digest: String,
    window: Window,
    accepted: OnceLock<()>,
    operation: OnceLock<String>,
}

pub(super) struct Proof {
    digest: String,
    operation: String,
}

impl Input {
    fn capture(
        access: &Access,
        subscriber: String,
        registration: String,
        folder: Folder,
        expires: i64,
    ) -> Result<Self> {
        if access.scope != Scope::SelectedList {
            return Err(denied());
        }
        let window = Window::new(access, expires)?;
        let target = access.worktree.clone().ok_or_else(denied)?;
        let image = folder.capture(&target, access.vault)?;
        // Capture validates the single name and the original checkout first.
        // Keep both directory descriptors open until this review retires.
        // A deleted directory cannot reuse the inode of either live pin.
        let pins = [
            ScopedRoot::new_exact_unix(&target.worktree).map_err(|_| denied())?,
            ScopedRoot::new_exact_unix(&target.worktree.join(&folder.relative))
                .map_err(|_| denied())?,
        ];
        // A private per-review nonce prevents dictionary matching of the
        // receipt against guessed directory and member names.
        let descriptor = json!([
            "taomni.directory.selected.v1",
            Uuid::new_v4().to_string(),
            subscriber,
            registration,
            expires,
            folder,
            image.head,
            image.revision,
            image.names
        ]);
        Self::protect(
            access,
            subscriber,
            registration,
            window,
            Snapshot::Directory {
                folder,
                pins,
                image,
            },
            descriptor,
        )
    }

    fn protect(
        access: &Access,
        subscriber: String,
        registration: String,
        window: Window,
        snapshot: Snapshot,
        descriptor: Value,
    ) -> Result<Self> {
        if !window.live() || window.expires > access.deadline {
            return Err(denied());
        }
        let digest = access.selected_binding(&descriptor);
        let input = Self {
            subscriber,
            snapshot,
            target: access.worktree.clone().ok_or_else(denied)?,
            vault: access.vault,
            invalidated: AtomicBool::new(false),
            registration,
            digest,
            window,
            accepted: OnceLock::new(),
            operation: OnceLock::new(),
        };
        if input.scope() != access.scope {
            return Err(denied());
        }
        Ok(input)
    }

    pub(super) fn scope(&self) -> Scope {
        match &self.snapshot {
            Snapshot::Directory { .. } => Scope::SelectedList,
            Snapshot::Graph(_) => Scope::IncludeGraph,
        }
    }

    pub(super) fn subscriber(&self) -> &str {
        &self.subscriber
    }
    pub(super) fn digest(&self) -> String {
        self.digest.clone()
    }

    fn live(&self) -> bool {
        !self.invalidated.load(Ordering::Acquire) && self.window.live()
    }

    fn current(&self) -> bool {
        match &self.snapshot {
            Snapshot::Directory {
                folder,
                pins,
                image,
            } => {
                let pinned = || {
                    pins.iter()
                        .all(|root| matches!(root.is_current_exact_unix(), Ok(true)))
                };
                pinned()
                    && folder
                        .capture(&self.target, self.vault)
                        .is_ok_and(|v| &v == image)
                    && pinned()
            }
            Snapshot::Graph(index) => index.check(&self.target, self.vault).is_ok(),
        }
    }

    pub(super) fn check(&self) -> Result<()> {
        if self.live() && self.current() && self.live() {
            return Ok(());
        }
        // A mismatch observed on a claim permanently spends this approval,
        // even if a later call sees the original names and HEAD again.
        self.invalidated.store(true, Ordering::Release);
        Err(denied())
    }

    pub(super) fn verify(
        &self,
        owner: &OrchestrationService,
        store: &OrchestrationStore,
        access: &Access,
    ) -> Result<()> {
        if self.scope() != access.scope
            || self.vault != access.vault
            || access.worktree.as_ref() != Some(&self.target)
            || self.registration != registration(store, access)?
            || owner.is_read_only()
            || !self.live()
        {
            return Err(denied());
        }
        owner.with_owner_subscription(&self.subscriber, || Ok(()))
    }

    pub(super) fn opened(&self, id: &str) -> Result<()> {
        if self.accepted.get().is_none()
            || id.is_empty()
            || !self.live()
            || matches!(&self.snapshot,Snapshot::Graph(index) if !index.complete())
        {
            return Err(denied());
        }
        self.operation.set(id.to_owned()).map_err(|_| denied())
    }

    pub(super) fn operation(&self, id: &str) -> Result<()> {
        if self.accepted.get().is_none()
            || self.operation.get().map(String::as_str) != Some(id)
            || !self.live()
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn response(&self, id: &str, proof: &Proof) -> Result<Value> {
        self.operation(id)?;
        if proof.operation != id || proof.digest != self.digest {
            return Err(denied());
        }
        match &self.snapshot {
            Snapshot::Directory { folder, image, .. } => Ok(
                json!({"operationId":id,"action":SELECTED_LIST,"kind":folder.kind,"names":image.names}),
            ),
            Snapshot::Graph(index) => index.result(id),
        }
    }
}

impl Review {
    pub(super) fn selected(&self) -> Result<&Input> {
        match &self.resource {
            Resource::WorktreeSelection(input) if self.access.scope == input.scope() => Ok(input),
            _ => Err(denied()),
        }
    }
}

pub(super) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Projection, Failure> {
    tokio::task::spawn_blocking(move || {
        if stop.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        review.check().map_err(|_| Failure::Revoked)?;
        let input = review.selected().map_err(|_| Failure::Revoked)?;
        let operation = input.operation.get().ok_or(Failure::Revoked)?.clone();
        input.operation(&operation).map_err(|_| Failure::Revoked)?;
        if stop.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        Ok(Projection::WorktreeSelection(Proof {
            digest: input.digest(),
            operation,
        }))
    })
    .await
    .map_err(|_| Failure::Failed)?
}
