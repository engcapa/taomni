//! The global proxy belongs to the application profile. Its editor is usable
//! without loading an online identity, creating a Browser service or opening
//! any tabs. A live consumer may veto a proposed write, but cannot grant it.
use super::{AppProxyConfig, Area, Book, BookOwner, Edit, Endpoint, Owner, View, safe_host};
use crate::{
    proxy::application_change,
    state::AppState,
    vault::{Vault, VaultStateKind},
};
use rusqlite::Connection;
use std::path::PathBuf;

#[cfg(test)]
mod tests;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lifecycle {
    #[default]
    Ready,
    Locked,
    Retired,
}

impl BookOwner {
    /// Lock vetoes the editor even when another participant subsequently
    /// rejects the Vault transition. Unlock never restores old edit tokens.
    pub(crate) fn lock_application(&self) {
        let mut book = self.lock();
        if book.application != Lifecycle::Retired {
            book.application = Lifecycle::Locked;
        }
        book.clear();
    }

    pub(crate) fn unlock_application(&self) {
        let mut book = self.lock();
        if book.application == Lifecycle::Locked {
            book.application = Lifecycle::Ready;
        }
    }

    pub(crate) fn retire_application(&self) {
        let mut book = self.lock();
        book.application = Lifecycle::Retired;
        book.clear();
    }
}

pub(crate) struct Application<'a> {
    pub(crate) path: PathBuf,
    pub(crate) generation: &'a str,
    book: &'a BookOwner,
    db: &'a Connection,
    vault: &'a Vault,
}

/// The planned config stays in Core. A consumer's approval applies to this
/// exact transition, including any newly staged credential reference.
pub(crate) struct Proposal {
    base: AppProxyConfig,
    pub(crate) next: AppProxyConfig,
}

pub(crate) struct Committed {
    pub(crate) view: View,
    pub(crate) changed: bool,
}

impl<'a> Application<'a> {
    pub(crate) fn from_state(state: &'a AppState, db: &'a Connection) -> Self {
        let core = &state.core;
        Self {
            path: core.paths.config.join("taomni/proxy.json"),
            generation: core._profile.generation.as_str(),
            book: &core.proxy_editor,
            db,
            vault: &core.vault,
        }
    }

    /// The native shell verifies origin and physical window registration.
    /// The optional legacy adapter may further restrict a main-window read.
    pub(crate) fn project(&self, caller: &str, eligible: bool) -> Result<View, String> {
        if caller != "main" {
            return Err("proxy-editor-owner".into());
        }
        let mut book = self.book.lock();
        let writable = self.editable(&mut book, caller)? && eligible;
        let current = AppProxyConfig::load_strict(&self.path)?;
        let view = if writable {
            book.view(self.owner(), &current, true)
        } else {
            View::of(Area::Application, &current, None)
        };
        Ok(self.with_endpoint(view, &current))
    }

    /// Existing authenticated consumer windows may inspect the endpoint
    /// without ever receiving a Core editor or touching its live drafts.
    pub(crate) fn readonly(&self) -> Result<View, String> {
        let current = AppProxyConfig::load_strict(&self.path)?;
        Ok(self.with_endpoint(View::of(Area::Application, &current, None), &current))
    }

    fn editable(&self, book: &mut Book, caller: &str) -> Result<bool, String> {
        if book.application == Lifecycle::Retired || self.generation.is_empty() {
            return Err("proxy-editor-owner".into());
        }
        if book.application == Lifecycle::Locked {
            return Ok(false);
        }
        if !self
            .vault
            .status()
            .is_ok_and(|v| v.state != VaultStateKind::Locked)
        {
            // Also invalidate an outstanding capability on locked startup or
            // if a credential change invalidated the key in another process.
            book.clear();
            return Ok(false);
        }
        Ok(caller == "main")
    }

    fn owner(&self) -> Owner {
        Owner {
            area: Area::Application,
            identity: "application".into(),
            generation: self.generation.to_owned(),
            window: "main".into(),
        }
    }

    pub(crate) fn edit<T>(
        &self,
        caller: &str,
        apply: impl FnOnce(&mut Book, Owner, &AppProxyConfig) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut book = self.book.lock();
        if !self.editable(&mut book, caller)? {
            return Err("proxy-editor-owner".into());
        }
        let base = AppProxyConfig::load_strict(&self.path)?;
        apply(&mut book, self.owner(), &base)
    }

    pub(crate) fn propose(&self, caller: &str, edit: &Edit) -> Result<Proposal, String> {
        self.edit(caller, |book, owner, base| {
            let plan = book.plan(&owner, base, edit)?;
            Ok(Proposal {
                base: base.clone(),
                next: plan.config,
            })
        })
    }

    /// The caller holds any active consumer's review guard. Reopen the
    /// original edit and baseline under the Core book lock before staging a
    /// Vault row. Never release this lock between authorization and rotation.
    pub(crate) fn commit(
        &self,
        caller: &str,
        edit: &Edit,
        proposal: &Proposal,
    ) -> Result<Committed, String> {
        self.edit(caller, |book, owner, current| {
            let plan = book.plan(&owner, current, edit)?;
            if proposal.base != *current || proposal.next != plan.config {
                return Err("proxy-preflight-stale".into());
            }
            let changed = if current == &plan.config {
                false
            } else {
                application_change::commit_planned(self.vault, plan, |config| {
                    if &AppProxyConfig::load_strict(&self.path)? != current {
                        return Err("proxy-editor-stale".into());
                    }
                    config.save(&self.path).map_err(|_| "proxy-config-write")?;
                    Ok(true)
                })?
            };
            let view = book.view(owner, &proposal.next, true);
            Ok(Committed {
                view: self.with_endpoint(view, &proposal.next),
                changed,
            })
        })
    }

    /// Device-side prompting needs only a safe endpoint and a password
    /// indicator. No saved username, Vault reference or row key leaves Core.
    fn with_endpoint(&self, mut view: View, config: &AppProxyConfig) -> View {
        if !config.enabled {
            return view;
        }
        let selected = match config.mode.as_str() {
            "manual" => Some((
                config.host.clone(),
                config.port,
                config.kind.clone(),
                !config.password_ref.is_empty(),
            )),
            "session" => self
                .db
                .query_row(
                    "SELECT host,port,COALESCE(json_extract(options_json,'$.proxyKind'),'http'),
                 length(COALESCE(json_extract(options_json,'$.passwordRef'),''))>0
                 FROM sessions WHERE session_type='Proxy' AND id=? AND json_valid(options_json)",
                    [&config.session_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .ok(),
            _ => None,
        };
        view.active_endpoint = selected.and_then(|(host, port, kind, needs_password)| {
            Some(Endpoint {
                host: safe_host(&host).filter(|host| !host.is_empty())?,
                port: (port > 0).then_some(port)?,
                kind: matches!(kind.as_str(), "http" | "socks5").then_some(kind)?,
                needs_password,
            })
        });
        view
    }
}
