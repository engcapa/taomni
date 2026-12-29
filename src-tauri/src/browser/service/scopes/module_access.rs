//! Read, revoke and purge the old Browser identity ledger. The previous
//! writer is retained only to exercise legacy compatibility in unit tests.
//! New Mail approvals live exclusively under the offline Core owner.
use super::*;
use crate::browser::crypto;
#[cfg(test)]
use crate::browser::{
    local::grant::{self, LocalSource},
    model::BrowserLocalGrant,
};
use serde::{Deserialize, Serialize};
use std::io::Read;
#[cfg(test)]
use taomni_browser_routing::module_grants::{Admission, Duration, Extent, Request};
use taomni_browser_routing::module_grants::{Grant, Key, Ledger};
pub(crate) const MAIL_CAP: &str = "mail.attachment-preview";
pub(crate) const MAIL_MODULE: &str = "taomni-plugin-mail";
const FILE: &str = "module-grants-v1.sealed";
const AAD: &str = "browser-module-grants:v1";
const LIMIT: u64 = 8 * 1024 * 1024;
fn denied(s: &str) -> BrowserError {
    BrowserError::policy_denied(s)
}
fn disk_error() -> BrowserError {
    BrowserError::storage("module-grants-storage")
}
// Authority metadata is never mixed into either legacy browser data or
// portable identity backups. This directory belongs to the application profile.
fn independent(paths: &ProfilePaths) -> ProfilePaths {
    let mut p = paths.clone();
    p.browser_partition = Some(p.data.join("browser/module-authority"));
    p
}
fn read_disk(paths: &ProfilePaths) -> Result<Ledger, BrowserError> {
    let scoped = independent(paths);
    let paths = &scoped;
    let dir = crate::browser::paths::private_dir(paths);
    if !crate::browser::paths::ensure_beneath(&paths.data, &dir, false)? {
        return Ok(Ledger::default());
    }
    let path = dir.join(FILE);
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Ledger::default()),
        Err(_) => return Err(disk_error()),
        Ok(m) if m.len() > LIMIT => return Err(disk_error()),
        _ => {}
    }
    let f = crate::plugin::data_contract::open_regular(&path).map_err(|_| disk_error())?;
    let mut buf = Vec::new();
    f.take(LIMIT + 1)
        .read_to_end(&mut buf)
        .map_err(|_| disk_error())?;
    if buf.len() as u64 > LIMIT {
        return Err(disk_error());
    }
    let ledger: Ledger =
        serde_json::from_slice(&crypto::open_bytes(paths, AAD, &buf)?).map_err(|_| disk_error())?;
    ledger.validate().map_err(denied)?;
    Ok(ledger)
}
fn save_disk(paths: &ProfilePaths, disk: &Ledger) -> Result<(), BrowserError> {
    let scoped = independent(paths);
    let paths = &scoped;
    disk.validate().map_err(denied)?;
    let encoded = serde_json::to_vec(disk).map_err(|_| disk_error())?;
    if encoded.len() as u64 > LIMIT {
        return Err(disk_error());
    }
    let sealed = crypto::seal_bytes(paths, AAD, &encoded)?;
    if sealed.len() as u64 > LIMIT {
        return Err(disk_error());
    }
    let dir = crate::browser::paths::ensure_private_dir(paths, None)?;
    crate::browser::download::write_private_atomic(&dir, FILE, &sealed)
}
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct MailActor {
    pub version: String,
}
#[cfg(test)]
pub(crate) fn mail_actor(
    label: &str,
    registered: Option<&crate::plugin::PluginRecord>,
) -> Result<MailActor, BrowserError> {
    // A signed main-realm caller is trusted according to the explicit module
    // contract. Only the registered Mail window may use its owned-file bridge.
    if label != MAIN_WINDOW && label != "plugin-mail" && !is_detached_label(label) {
        return Err(denied("module-caller"));
    }
    let r = registered
        .filter(|r| {
            r.state == crate::plugin::LifecycleState::Enabled
                && r.manifest.id == MAIL_MODULE
                && r.manifest.slug == "mail"
                && r.manifest.permissions.contains("fs.dataDir")
                && r.manifest.commands.contains("mail/attachment-cache")
        })
        .ok_or_else(|| denied("module-registration"))?;
    Ok(MailActor {
        version: r.manifest.version.clone(),
    })
}
#[cfg(test)]
pub(crate) struct Review {
    pub token: String,
    pub needed: bool,
    pub identity_name: String,
    pub existing: usize,
    pub request: Request,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModuleRow {
    pub grant: Grant,
    pub scope: String,
}
#[cfg(test)]
impl BrowserRuntime {
    fn module_request(
        &self,
        caller: &str,
        actor: &MailActor,
        path: &str,
        id: &str,
    ) -> Result<(Arc<BrowserService>, Request, Vec<String>, String), BrowserError> {
        let s = self.service_for(caller)?;
        let directory = s.identity_list()?;
        let identity = s
            .scoped_id()
            .filter(|_| !s.paths.private_browser())
            .ok_or_else(|| denied("module-regular-only"))?;
        let active = directory
            .identities
            .iter()
            .filter(|i| i.state == IdentityState::Active)
            .collect::<Vec<_>>();
        let name = active
            .iter()
            .find(|i| i.id == identity)
            .ok_or_else(|| denied("module-regular-only"))?
            .name
            .clone();
        let object = grant::validate_entry(path, LocalSource::MailAttachment)?;
        if !crate::viewer::delivered_attachment(&object.canonical_path, &object.identity) {
            return Err(denied("attachment-delivery-required"));
        }
        // This memory-only fingerprint never contains attachment contents and
        // never appears in the authority ledger, UI or diagnostic output.
        let resource = object.module_fingerprint();
        let q = Request {
            key: Key {
                module: MAIL_MODULE.into(),
                capability: MAIL_CAP.into(),
                identity: identity.into(),
            },
            version: actor.version.clone(),
            generation: self.current_generation(),
            caller: caller.into(),
            request_id: id.into(),
            resource,
        };
        let ids = active.into_iter().map(|i| i.id.clone()).collect();
        Ok((s, q, ids, name))
    }
    pub(crate) fn begin_mail(
        &self,
        caller: &str,
        actor: &MailActor,
        path: &str,
        id: &str,
    ) -> Result<Review, BrowserError> {
        let _guard = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let (_, q, active, name) = self.module_request(caller, actor, path, id)?;
        let disk = read_disk(&self.paths)?;
        let now = crate::browser::store::now_ms();
        let mut r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        let (token, needed) = match r
            .module_access
            .begin(
                &disk,
                q.clone(),
                &active,
                uuid::Uuid::new_v4().to_string(),
                now,
            )
            .map_err(denied)?
        {
            Admission::Review(t) => (t, true),
            Admission::Ready(t) => (t, false),
            Admission::Pending => return Err(BrowserError::unavailable("module-approval-pending")),
            Admission::Consumed => {
                return Err(BrowserError::stale_owner("module-request-consumed"));
            }
        };
        Ok(Review {
            token,
            needed,
            identity_name: name,
            existing: active.len(),
            request: q,
        })
    }
    pub(crate) fn cancel_mail(&self, token: &str) {
        self.registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .module_access
            .deny(token, crate::browser::store::now_ms());
    }
    pub(crate) fn deliver_mail(
        &self,
        caller: &str,
        actor: &MailActor,
        path: &str,
        id: &str,
        review: &Review,
        choice: Option<(Duration, Extent)>,
    ) -> Result<BrowserLocalGrant, BrowserError> {
        let _guard = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let (s, q, active, _) = self.module_request(caller, actor, path, id)?;
        if q != review.request {
            return Err(BrowserError::stale_owner("module-grant-changed"));
        }
        let now = crate::browser::store::now_ms();
        let mut reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        let mut book = reg.module_access.clone();
        let mut ledger = read_disk(&self.paths)?;
        if review.needed {
            let (d, e) = choice.ok_or_else(|| denied("module-grant-denied"))?;
            book.approve(&mut ledger, &review.token, d, e, &active, now)
                .map_err(denied)?;
            if d == Duration::Persistent {
                save_disk(&self.paths, &ledger)?;
            }
        }
        book.take(&review.token, &q, &active, now).map_err(denied)?;
        let output = s.local_service().grant_if(
            path,
            "mail-attachment",
            Some("mail-attachment"),
            caller,
            &q.generation,
            Some(id),
            Some(&q.resource),
        )?;
        reg.module_access = book;
        Ok(output)
    }
}

impl BrowserRuntime {
    /// Called under the runtime transition lock, including on cleanup retry.
    pub(super) fn purge_identity_grants(&self, id: &str) -> Result<(), BrowserError> {
        let mut ledger = read_disk(&self.paths)?;
        let before = ledger.grants.len();
        ledger.grants.retain(|grant| grant.key.identity != id);
        if before != ledger.grants.len() {
            save_disk(&self.paths, &ledger)?;
        }
        Ok(())
    }

    pub(crate) fn module_grants(
        &self,
        caller: &str,
        revoke: Option<&Key>,
    ) -> Result<Vec<ModuleRow>, BrowserError> {
        if caller != MAIN_WINDOW {
            return Err(denied("main-only"));
        }
        let _guard = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let mut disk = read_disk(&self.paths)?;
        let mut reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = revoke {
            let mut next = reg.module_access.clone();
            next.revoke(&mut disk, key).map_err(denied)?;
            save_disk(&self.paths, &disk)?;
            reg.module_access = next;
            if key.module == MAIL_MODULE
                && key.capability == MAIL_CAP
                && let Some(s) = reg.services.get(&key.identity)
                && let Some(local) = s.lock().local.clone()
            {
                local.revoke_mail();
            }
        }
        Ok(disk
            .grants
            .into_iter()
            .map(|grant| ModuleRow {
                grant,
                scope: "persistent".into(),
            })
            .chain(
                reg.module_access
                    .session_rows(crate::browser::store::now_ms())
                    .into_iter()
                    .map(|grant| ModuleRow {
                        grant,
                        scope: "session".into(),
                    }),
            )
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::tests::harness::Harness;
    #[test]
    fn a_generic_owned_html_file_is_not_a_mail_delivery() {
        let h = Harness::new();
        let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
        rt.open_window(None, &h.db, &h.vault, "main", "mount", None, None, None)
            .unwrap();
        let actor = MailActor {
            version: "1".into(),
        };
        let temp = crate::viewer::create_temp("remote.htm", b"<h1>Other provider</h1>").unwrap();
        let result = rt.begin_mail("main", &actor, &temp.path, "unrelated");
        crate::viewer::release_temp(&temp.path).unwrap();
        assert!(result.is_err());
        assert!(rt.module_grants("main", None).unwrap().is_empty());
    }

    #[test]
    fn actual_registered_attachment_entry_denies_data_until_approval_and_revokes_issued_tokens() {
        let h = Harness::new();
        let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
        rt.open_window(None, &h.db, &h.vault, "main", "mount", None, None, None)
            .unwrap();
        let actor = MailActor {
            version: "1".into(),
        };
        let file = crate::viewer::MailDelivery::reserve("attachment.html").unwrap();
        let path = std::path::Path::new(&file.path);
        let delivery = crate::viewer::MailDelivery::begin(path).unwrap().unwrap();
        let bytes = b"<p>controlled</p>";
        std::fs::write(path, bytes).unwrap();
        delivery.finish(path, bytes.len()).unwrap();
        let q = rt
            .begin_mail("plugin-mail", &actor, &file.path, "first")
            .unwrap();
        assert!(q.needed);
        assert!(
            rt.begin_mail("plugin-mail", &actor, &file.path, "first")
                .is_err()
        );
        assert!(
            rt.deliver_mail("plugin-mail", &actor, &file.path, "first", &q, None)
                .is_err()
        );
        rt.cancel_mail(&q.token);
        assert!(rt.module_grants("main", None).unwrap().is_empty());
        let q = rt
            .begin_mail("plugin-mail", &actor, &file.path, "second")
            .unwrap();
        let issued = rt
            .deliver_mail(
                "plugin-mail",
                &actor,
                &file.path,
                "second",
                &q,
                Some((Duration::Persistent, Extent::Existing)),
            )
            .unwrap();
        assert_eq!(issued.read_only_reason.as_deref(), Some("mail-attachment"));
        let rows = rt.module_grants("main", None).unwrap();
        assert_eq!(rows.len(), 1);
        let upgraded = MailActor {
            version: "2".into(),
        };
        let inflight = rt
            .begin_mail("plugin-mail", &upgraded, &file.path, "pending")
            .unwrap();
        assert!(!inflight.needed);
        assert!(
            rt.module_grants("plugin-mail", Some(&rows[0].grant.key))
                .is_err()
        );
        assert!(
            rt.module_grants("main", Some(&rows[0].grant.key))
                .unwrap()
                .is_empty()
        );
        assert!(
            rt.deliver_mail(
                "plugin-mail",
                &upgraded,
                &file.path,
                "pending",
                &inflight,
                None
            )
            .is_err()
        );
        let service = rt.service_for("main").unwrap();
        assert!(
            service
                .local_service()
                .peek_grant(&issued.grant_id, "plugin-mail")
                .is_err()
        );
        let (w, _) = rt.reserve_private("main").unwrap();
        assert!(
            rt.begin_mail(&format!("browser-{w}"), &actor, &file.path, "private")
                .is_err()
        );
        assert!(
            rt.begin_mail(
                "plugin-mail",
                &actor,
                h.paths.data.join("not-registered.html").to_str().unwrap(),
                "unknown"
            )
            .is_err()
        );
        assert!(mail_actor("plugin-other", None).is_err());
        crate::viewer::release_temp(&file.path).unwrap();
    }

    #[test]
    fn deletion_revokes_only_target_grants_and_retries_ledger_failure() {
        use crate::browser::identity::IdentityAction;
        for interrupt in [false, true] {
            let h = Harness::new();
            let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
            rt.open_window(None, &h.db, &h.vault, "main", "mount", None, None, None)
                .unwrap();
            let dir = rt.service_for("main").unwrap().identity_list().unwrap();
            let created = rt
                .apply_directory(
                    None,
                    "main",
                    "new",
                    dir.revision,
                    IdentityAction::Create {
                        name: "Retire".into(),
                        avatar_ref: None,
                        color: None,
                    },
                )
                .unwrap();
            let id = created
                .directory
                .identities
                .iter()
                .find(|i| i.name == "Retire")
                .unwrap()
                .id
                .clone();
            let grant = |identity: String| Grant {
                key: Key {
                    module: MAIL_MODULE.into(),
                    capability: MAIL_CAP.into(),
                    identity,
                },
                version_at_grant: "1".into(),
                granted_at: 1,
            };
            let keep = grant(dir.identities[0].id.clone());
            let ledger = Ledger {
                grants: vec![keep.clone(), grant(id.clone())],
            };
            save_disk(&h.paths, &ledger).unwrap();
            let ticket = rt.impact("main", &id, "disable").unwrap();
            let disabled = rt
                .apply_authorized(
                    None,
                    "main",
                    "disable",
                    created.directory.revision,
                    IdentityAction::Disable {
                        identity_id: id.clone(),
                    },
                    Some(&ticket.token),
                )
                .unwrap();
            assert_eq!(read_disk(&h.paths).unwrap(), ledger);
            let enabled = rt
                .apply_directory(
                    None,
                    "main",
                    "enable",
                    disabled.directory.revision,
                    IdentityAction::Enable {
                        identity_id: id.clone(),
                    },
                )
                .unwrap();
            let file = crate::browser::paths::private_dir(&independent(&h.paths)).join(FILE);
            let sealed = std::fs::read(&file).unwrap();
            let ticket = rt.impact("main", &id, "delete").unwrap();
            if interrupt {
                std::fs::write(&file, b"unreadable").unwrap();
            }
            let deleted = rt
                .apply_authorized(
                    None,
                    "main",
                    "delete",
                    enabled.directory.revision,
                    IdentityAction::Delete {
                        identity_id: id.clone(),
                        replacement_default_id: None,
                    },
                    Some(&ticket.token),
                )
                .unwrap();
            assert!(deleted.accepted);
            assert_eq!(deleted.directory.cleanup_pending.contains(&id), interrupt);
            if interrupt {
                assert!(rt.retry_cleanup(None, "main", &id).is_err());
                std::fs::write(&file, sealed).unwrap();
                let cleaned = rt.retry_cleanup(None, "main", &id).unwrap();
                assert!(!cleaned.cleanup_pending.contains(&id));
            }
            assert_eq!(read_disk(&h.paths).unwrap().grants, vec![keep]);
        }
    }
}
