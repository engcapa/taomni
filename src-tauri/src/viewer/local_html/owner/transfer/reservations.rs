//! An outgoing child names its versions, never a destination or file.
//! A return is all-or-nothing and bound to the registered main instance.
use super::*;

pub(super) enum Entry {
    Live(Arc<Offline>),
    Suspended(String),
}

pub(super) fn selection(
    state: &Lifecycle,
    profile: &Profile<Offline>,
    from: &Lease,
    versions: &[Version],
    whole_window: bool,
) -> Result<Vec<Entry>> {
    if versions.is_empty() || versions.len() > MAX_LOCAL_PREVIEWS {
        return Err(policy("invalid-transfer"));
    }
    let mut ids = HashSet::new();
    let mut entries = Vec::with_capacity(versions.len());
    for version in versions {
        if !ids.insert(&version.id) {
            return Err(policy("duplicate-transfer"));
        }
        if whole_window && state.vault.exact(from, version)?.is_some() {
            entries.push(Entry::Suspended(version.id.clone()));
            continue;
        }
        let doc = profile
            .sessions
            .current(&version.id, &from.label)
            .map_err(|_| stale("preview-owner"))?;
        if doc.document_generation != version.generation {
            return Err(stale("preview-generation"));
        }
        entries.push(Entry::Live(doc));
    }
    if whole_window {
        let active = profile
            .sessions
            .values()
            .filter(|doc| doc.owner_window == from.label)
            .count();
        let suspended = state
            .vault
            .documents
            .values()
            .filter(|doc| doc.owner == from.label)
            .count();
        if active + suspended != versions.len() {
            return Err(stale("transfer-incomplete"));
        }
    }
    Ok(entries)
}

impl Owner {
    pub(crate) fn prepare_detach(
        &self,
        from: &Lease,
        versions: Vec<Version>,
        active_id: String,
    ) -> Result<PendingMove<'_>> {
        if from.label != "main" {
            return Err(policy("invalid-transfer"));
        }
        self.reserve_move(from, None, versions, active_id)
    }

    pub(crate) fn prepare_return(
        &self,
        from: &Lease,
        main: &Lease,
        versions: Vec<Version>,
        active_id: String,
    ) -> Result<PendingMove<'_>> {
        if !from.label.starts_with("html-preview-") || main.label != "main" {
            return Err(policy("invalid-transfer"));
        }
        self.reserve_move(from, Some(main), versions, active_id)
    }

    fn reserve_move(
        &self,
        from: &Lease,
        recipient: Option<&Lease>,
        versions: Vec<Version>,
        active_id: String,
    ) -> Result<PendingMove<'_>> {
        let mut state = self.lifecycle();
        state.verify(from)?;
        if let Some(main) = recipient {
            state.verify(main)?;
        } else if state.windows.len() > MAX_LOCAL_PREVIEWS {
            return Err(too_large("too-many-previews"));
        }
        let label = recipient
            .map(|main| main.label.clone())
            .unwrap_or_else(|| format!("html-preview-{}", new_token()));
        let now = Instant::now();
        state
            .transfers
            .0
            .retain(|_, plan| plan.expires > now && !plan.ready.is_closed());
        if state.transfers.0.iter().any(|(target, plan)| {
            *target == label
                || *target == from.label
                || plan.from == *from
                || plan.from.label == label
        }) {
            return Err(stale("transfer-busy"));
        }
        {
            let profile = self.scope.active()?;
            selection(&state, &profile, from, &versions, recipient.is_some())?;
        }
        if !versions.iter().any(|version| version.id == active_id) {
            return Err(policy("transfer-active"));
        }
        let (ready, response) = oneshot::channel();
        let expires = now + READY_TIMEOUT;
        let notice = new_token();
        state.transfers.0.insert(
            label.clone(),
            Plan {
                from: from.clone(),
                recipient: recipient.cloned(),
                notice: notice.clone(),
                versions,
                active_id,
                expires,
                ready,
            },
        );
        Ok(PendingMove {
            owner: self,
            label,
            notice,
            expires,
            ready: response,
        })
    }
}
