//! Desktop-only, separately reviewed effects. The SQLite claim is durable before I/O.
//! An uncertain effect can only be reconciled by observing the destination.
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
};
use super::dispatch_cmd::req_str;
use super::service::OrchestrationService;
use super::store::now_ms;
use super::worktree_mgr::WorktreeManager as Git;
use rusqlite::params;
use serde_json::{Value, json};
use std::path::Path;

type Result<T> = std::result::Result<T, OrchestrationError>;
fn stale() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.deliveryChanged")
}
fn unknown() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::EffectUnknown,
        false,
        "orch.error.deliveryUnconfirmed",
    )
}
fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.deliveryUnavailable",
    )
}

fn branch(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 180
        && !name.starts_with(['-', '/'])
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
}
fn oid(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn snapshot(root: &Path, base: &str, step: &str, title: &str, repo: &str) -> Result<Value> {
    if !branch(base)
        || title.trim().is_empty()
        || title.trim() != title
        || title.len() > 240
        || title.contains(['\n', '\r'])
        || !matches!(step, "commit" | "push" | "create_pr")
    {
        return Err(stale());
    }
    let git = |args: &[&str]| Git::run_safe_git(root, args);
    let name = git(&["symbolic-ref", "--short", "HEAD"])?;
    if !branch(&name) || name == base || matches!(name.as_str(), "main" | "master") {
        return Err(stale());
    }
    let head = git(&["rev-parse", "--verify", "HEAD"])?;
    let tree = git(&["write-tree"])?;
    let base_oid = git(&[
        "rev-parse",
        "--verify",
        &format!("refs/heads/{base}^{{commit}}"),
    ])?;
    if !oid(&head) || !oid(&tree) || !oid(&base_oid) {
        return Err(stale());
    }
    let (from, to) = if step == "commit" {
        (&head, &tree)
    } else {
        if !super::pr_poll::valid_repo(repo)
            || git(&["remote", "get-url", "--push", "origin"])?
                != format!("https://github.com/{repo}.git")
            || tree != git(&["rev-parse", "HEAD^{tree}"])?
        {
            return Err(stale());
        }
        git(&["merge-base", "--is-ancestor", &base_oid, &head])?;
        (&base_oid, &head)
    };
    let raw = Git::run_safe_git_raw(
        root,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--name-only",
            "-z",
            from,
            to,
            "--",
        ],
    )?;
    let files: Vec<_> = raw.split_terminator('\0').collect();
    if files.is_empty()
        || files.len() > 200
        || raw.len() > 16384
        || files.iter().any(|s| s.chars().any(char::is_control))
    {
        return Err(stale());
    }
    Ok(
        json!({"step":step,"title":title,"repoId":repo,"root":root,"base":base,"baseOid":base_oid,"branch":name,
        "head":head,"tree":tree,"files":files}),
    )
}

impl OrchestrationService {
    pub(super) fn delivery(
        &self,
        actor: &AuthenticatedPrincipal,
        req: &OrchestrationRequest,
        epoch: u64,
    ) -> Result<(u64, Value)> {
        if actor.channel != "desktop:main" || !super::domain_auth::is_desktop_human(actor) {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.roleDenied",
            ));
        }
        let p = &req.params;
        let run = req_str(p, "runId")?;
        let unlocked =
            || !self.is_frozen() && !self.is_vault_locked() && self.vault_epoch() == epoch;
        if !unlocked() {
            return Err(unavailable());
        }
        let (path,base):(String,String)=self.store_guard()?.conn.query_row(
            "SELECT pinned_repo_root,base_ref FROM runs WHERE id=?1 AND state!='archived' AND pinned_repo_root IS NOT NULL",
            [&run],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|stale())?;
        let root = Path::new(&path);
        if root.canonicalize().ok().as_deref() != Some(root) {
            return Err(stale());
        }
        let mode = req_str(p, "mode")?;
        let now = now_ms();
        if mode == "preview" {
            let mut binding = snapshot(
                root,
                &base,
                &req_str(p, "step")?,
                &req_str(p, "title")?,
                p["repoId"].as_str().unwrap_or(""),
            )?;
            binding["runId"] = json!(run);
            binding["vaultEpoch"] = json!(epoch);
            binding["instance"] = json!(self.instance_id());
            let id = uuid::Uuid::new_v4().to_string();
            return self.commit(|s| {
                if !unlocked() {
                    return Err(stale());
                }
                s.conn
                    .execute(
                        "DELETE FROM pr_delivery WHERE phase='preview' AND expires<=?1",
                        [now],
                    )
                    .map_err(|_| stale())?;
                s.conn
                    .execute(
                        "INSERT INTO pr_delivery VALUES(?1,?2,?3,?4,'preview',NULL,?5)",
                        params![
                            id,
                            s.generation(),
                            actor.subject,
                            binding.to_string(),
                            now + 120_000
                        ],
                    )
                    .map_err(|_| stale())?;
                Ok((
                    s.watermark_seq().unwrap_or(0),
                    json!({"id":id,"preview":binding}),
                ))
            });
        }
        // The UI can recover an operation after restart without trusting a cached preview.
        let id = if mode == "reconcile" && p.get("id").is_none() {
            self.store_guard()?
                .conn
                .query_row(
                    "SELECT id FROM pr_delivery WHERE phase='pending' AND generation=?1
                 AND actor=?2 AND json_extract(binding,'$.runId')=?3 ORDER BY rowid LIMIT 1",
                    params![self.generation(), actor.subject, run],
                    |row| row.get::<_, String>(0),
                )
                .map_err(|_| stale())?
        } else {
            req_str(p, "id")?
        };
        let (raw,phase,saved,expires):(String,String,Option<String>,i64)=self.store_guard()?.conn.query_row(
            "SELECT binding,phase,result,expires FROM pr_delivery WHERE id=?1 AND generation=?2 AND actor=?3",
            params![id,self.generation(),actor.subject],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(|_|stale())?;
        let b: Value = serde_json::from_str(&raw).map_err(|_| stale())?;
        if b["runId"] != run || b["root"] != path || b["base"] != base {
            return Err(stale());
        }
        if let Some(saved) = saved {
            return Ok((
                self.store_guard()?.watermark_seq().unwrap_or(0),
                serde_json::from_str(&saved).map_err(|_| stale())?,
            ));
        }
        let reconcile = mode == "reconcile" && phase == "pending";
        if !reconcile {
            if phase == "pending" {
                return Err(unknown());
            }
            if phase != "preview"
                || mode != "approve"
                || b != p["preview"]
                || b["vaultEpoch"] != epoch
                || b["instance"] != self.instance_id()
                || now >= expires
            {
                return Err(stale());
            }
            let current = snapshot(
                root,
                &base,
                &req_str(&b, "step")?,
                &req_str(&b, "title")?,
                b["repoId"].as_str().ok_or_else(stale)?,
            )?;
            if current.as_object().unwrap().iter().any(|(k, v)| b[k] != *v) {
                return Err(stale());
            }
        }
        let step = req_str(&b, "step")?;
        let client = if step != "commit" {
            Some(super::pr_poll::github_client(self).map_err(|_| unavailable())?)
        } else {
            None
        };
        let token = if client.is_some() {
            let reference =
                std::env::var("TAOMNI_GITHUB_DELIVERY_REF").map_err(|_| unavailable())?;
            if !reference.starts_with("vault:") {
                return Err(unavailable());
            }
            Some(
                self.live_reads
                    .as_ref()
                    .and_then(|h| h.vault.upgrade())
                    .ok_or_else(unavailable)?
                    .resolve_for_kind(&reference, "github-pr-delivery")
                    .ok()
                    .flatten()
                    .filter(|v| !v.is_empty())
                    .ok_or_else(unavailable)?,
            )
        } else {
            None
        };
        if !reconcile {
            self.commit(|s| {
                if !unlocked() {
                    return Err(stale());
                }
                let reserve = "UPDATE pr_delivery SET phase='pending'
                    WHERE id=?1 AND phase='preview' AND expires>?2
                    AND NOT EXISTS(SELECT 1 FROM pr_delivery WHERE phase='pending'
                      AND generation=?3 AND json_extract(binding,'$.root')=?4
                      AND json_extract(binding,'$.step')=?5)";
                let n = s
                    .conn
                    .execute(reserve, params![id, now_ms(), s.generation(), path, step])
                    .map_err(|_| stale())?;
                if n != 1 {
                    return Err(unknown());
                }
                s.append_event(
                    Some(&run),
                    &id,
                    1,
                    "pr.delivery.approved",
                    &json!({"step":step}),
                    now,
                )
                .map_err(|_| stale())
            })?;
        }
        let outcome = if !unlocked() {
            Err(unavailable())
        } else if let (Some(client), Some(token)) = (client, token) {
            let data = b.clone();
            let vault = self.vault_epoch.clone();
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let job = tauri::async_runtime::spawn(async move {
                let _ = tx.send(remote::apply(client, &token, &data, reconcile, &vault).await);
            });
            rx.recv_timeout(std::time::Duration::from_secs(55))
                .map_err(|_| {
                    job.abort();
                    unknown()
                })?
        } else {
            local(root, &b, reconcile)
        };
        // Only verified preflight errors can release the claim. Transport ambiguity stays pending.
        let result = match outcome {
            Ok(receipt) => receipt,
            Err(e)
                if !reconcile
                    && matches!(e.code, ErrorCode::PreviewStale | ErrorCode::ToolUnavailable) =>
            {
                self.commit(|s| {
                    s.conn.execute("UPDATE pr_delivery SET phase='rejected' WHERE id=?1 AND phase='pending'",[&id])
                        .map_err(|_|unknown())?;
                    Ok(())
                })?;
                return Err(e);
            }
            Err(_) => return Err(unknown()),
        };
        self.commit(|s|{
            let n=s.conn.execute("UPDATE pr_delivery SET phase='confirmed',result=?2 WHERE id=?1 AND phase='pending'",
                params![id,result.to_string()]).map_err(|_|unknown())?;
            if n!=1{return Err(unknown());}
            let seq=s.append_event(Some(&run),&id,2,"pr.delivery.confirmed",&result,now_ms()).map_err(|_|unknown())?;
            Ok((seq,result))
        })
    }
}

fn local(root: &Path, b: &Value, reconcile: bool) -> Result<Value> {
    let head = req_str(b, "head")?;
    let name = format!("refs/heads/{}", req_str(b, "branch")?);
    let tree = req_str(b, "tree")?;
    let title = req_str(b, "title")?;
    let git = |args: &[&str]| Git::run_safe_git(root, args).map_err(|_| unknown());
    if !reconcile {
        // No branch has moved if Git cannot construct the commit (e.g. missing identity).
        let commit = Git::run_safe_git(root, &["commit-tree", &tree, "-p", &head, "-m", &title])
            .map_err(|_| unavailable())?;
        git(&["update-ref", &name, &commit, &head])?;
    }
    let observed = git(&["rev-parse", &name])?;
    if git(&["show", "-s", "--format=%P%n%T%n%s", &observed])? != format!("{head}\n{tree}\n{title}")
    {
        return Err(unknown());
    }
    Ok(json!({"step":"commit","head":observed}))
}

#[path = "pr_remote.rs"]
mod remote;
