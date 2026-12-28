//! Legacy tab projection and optional network transport for a Core document.
use super::grant::LocalSource;
use super::transport::Network;
use crate::browser::model::{LocalPreview, LocalTabSnapshot};
use crate::viewer::local_html::{live::Document, resource::PreviewResourceRoot};

pub(crate) type SessionRoot = PreviewResourceRoot<super::project::Authority>;

pub(crate) struct LocalSession {
    pub document: Document<super::project::Authority>,
    pub allow_network: bool,
    pub proxy_mode: String,
    pub network: Option<Network>,
}

impl crate::viewer::local_html::sessions::LiveSession for LocalSession {
    fn token(&self) -> &str {
        &self.document.token
    }
    fn owner_window(&self) -> &str {
        &self.document.owner_window
    }
    fn profile_generation(&self) -> &str {
        &self.document.profile_generation
    }
}

impl crate::viewer::local_html::service::ManagedSession for LocalSession {
    fn document_generation(&self) -> u64 {
        self.document.document_generation
    }

    fn source(&self) -> LocalSource {
        self.document.source
    }

    fn cancel(&self) {
        self.cancel_network();
    }
}

impl crate::viewer::local_html::live::PreviewSession for LocalSession {
    type Project = super::project::Authority;
    fn document(&self) -> &Document<Self::Project> {
        &self.document
    }
}

impl LocalSession {
    pub(crate) fn cancel_network(&self) {
        if let Some(network) = &self.network {
            network.cancel();
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalOpened {
    pub tab_id: String,
    pub path: String,
    pub name: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_reason: Option<String>,
    pub allow_scripts: bool,
    pub allow_network: bool,
    pub proxy_mode: String,
    pub document_generation: u64,
    pub preview: LocalPreview,
}

impl LocalOpened {
    /// Projection core can assign to `tab.local` (`needsOpen: false`).
    pub fn tab_snapshot(&self) -> LocalTabSnapshot {
        LocalTabSnapshot {
            path: self.path.clone(),
            name: self.name.clone(),
            read_only_reason: self.read_only_reason.clone(),
            allow_scripts: self.allow_scripts,
            allow_network: self.allow_network,
            preview: Some(self.preview.clone()),
            needs_open: false,
            document_generation: self.document_generation,
            source: self.source.clone(),
            proxy_mode: Some(self.proxy_mode.clone()),
        }
    }
}

pub(crate) fn opened_from_session(session: &LocalSession) -> LocalOpened {
    let url = session.document.url();
    LocalOpened {
        tab_id: session.document.document_id.clone(),
        path: session.document.entry_display.clone(),
        name: session.document.entry_name.clone(),
        source: session.document.source.as_str().into(),
        read_only_reason: session.document.read_only_reason.clone(),
        allow_scripts: session.document.allow_scripts,
        allow_network: session.allow_network,
        proxy_mode: session.proxy_mode.clone(),
        document_generation: session.document.document_generation,
        preview: LocalPreview {
            development_origin: session
                .network
                .as_ref()
                .and_then(|n| n.development_origin.clone()),
            url,
            token: session.document.token.clone(),
            project: match session.document.root.as_ref() {
                SessionRoot::Project { scope, .. } => Some(scope.row()),
                _ => None,
            },
            allow_network: session.allow_network,
            proxy_mode: session.proxy_mode.clone(),
        },
    }
}
