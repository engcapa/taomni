//! Bind an HTML attachment to the completed native Mail download. Rendering
//! still needs a separate signed-module review. A path or source string from
//! the renderer cannot create this record.
use super::{OwnedTemp, registry, release_temp_token};
use crate::viewer::local_html::{FileIdentity, LocalSource, is_link_like, open_entry};
use std::{path::Path, sync::Arc};

#[cfg(test)]
mod tests;

pub(super) enum DeliveryState {
    Reserved,
    Writing,
    Ready(FileIdentity),
}

pub(crate) struct MailDelivery {
    token: String,
    file: Arc<OwnedTemp>,
    committed: bool,
}

const CHANGED: &str = "permission: Attachment destination changed during download";

impl MailDelivery {
    /// A reservation is deliberately unusable as a grant. Only the native
    /// download completion can install the file identity used for review.
    pub(crate) fn reserve(name: &str) -> Result<crate::viewer::TempFile, String> {
        if !is_html(Path::new(name)) {
            return Err("permission: Expected an HTML attachment name".into());
        }
        super::register(name, &[], 0, Some(DeliveryState::Reserved))
    }

    /// Regular save destinations and other attachment types keep their
    /// existing ownership. The registry selects the only possible TempDir.
    pub(crate) fn begin(path: &Path) -> Result<Option<Self>, String> {
        if !is_html(path) {
            return Ok(None);
        }
        let mut entries = registry().lock().unwrap_or_else(|e| e.into_inner());
        let Some((token, entry)) = entries
            .iter_mut()
            .find(|(_, entry)| entry.artifact.registered_path(path))
        else {
            return Ok(None);
        };
        if entry.viewers != 0
            || entry.release_requested
            || !matches!(entry.mail, Some(DeliveryState::Reserved))
        {
            return Err("permission: Expected an unused Mail attachment destination".into());
        }
        entry.mail = Some(DeliveryState::Writing);
        Ok(Some(Self {
            token: token.clone(),
            file: entry.artifact.clone(),
            committed: false,
        }))
    }

    pub(crate) fn finish(mut self, path: &Path, reported: usize) -> Result<(), String> {
        if !self.file.registered_path(path)
            || !std::fs::symlink_metadata(path).is_ok_and(|m| !is_link_like(&m) && m.is_file())
            || path.canonicalize().map_err(|_| CHANGED)? != self.file.canonical
        {
            return Err(CHANGED.into());
        }
        let file = open_entry(&self.file.canonical).map_err(|_| CHANGED)?;
        let identity = FileIdentity::from_open(&file).map_err(|_| CHANGED)?;
        if identity.len != reported as u64 {
            return Err(CHANGED.into());
        }
        let mut entries = registry().lock().unwrap_or_else(|e| e.into_inner());
        let entry = entries.get_mut(&self.token).ok_or(CHANGED)?;
        if !Arc::ptr_eq(&self.file, &entry.artifact)
            || entry.release_requested
            || !matches!(entry.mail, Some(DeliveryState::Writing))
        {
            return Err(CHANGED.into());
        }
        entry.mail = Some(DeliveryState::Ready(identity));
        self.committed = true;
        Ok(())
    }
}

fn is_html(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("htm") || ext.eq_ignore_ascii_case("html"))
}

impl Drop for MailDelivery {
    fn drop(&mut self) {
        if !self.committed {
            // Cancellation and failed writes cannot leave a reusable,
            // partly downloaded file. A concurrent revocation already won.
            let _ = release_temp_token(&self.token);
        }
    }
}

pub(crate) fn delivered_attachment(path: &Path, identity: &FileIdentity) -> bool {
    let entries = registry().lock().unwrap_or_else(|e| e.into_inner());
    entries.values().any(|entry| {
        entry.artifact.canonical == path
            && matches!(&entry.mail, Some(DeliveryState::Ready(saved)) if saved == identity)
    })
}

/// The initial selection supplies a source. Reload must independently check
/// that a delivered attachment still has its original native file identity.
pub(in crate::viewer) fn permits_preview(
    path: &Path,
    identity: &FileIdentity,
    selection: Option<LocalSource>,
) -> bool {
    let entries = registry().lock().unwrap_or_else(|e| e.into_inner());
    let Some(entry) = entries
        .values()
        .find(|entry| entry.artifact.canonical == path)
    else {
        return false;
    };
    match &entry.mail {
        None => true,
        Some(DeliveryState::Reserved | DeliveryState::Writing) => false,
        Some(DeliveryState::Ready(saved)) => {
            saved == identity && selection.is_none_or(|s| s == LocalSource::MailAttachment)
        }
    }
}
