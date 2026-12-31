//! Two reviewed frontend-only packages. An empty command list alone is
//! never proof of a limited renderer. All executable and data surfaces are pinned.
use crate::plugin::{
    LifecycleState, ModuleManifest, PluginKind, PluginRecord, PluginStatus, SnapshotMode,
    current_platform,
};
use serde::{Deserialize, Serialize};

pub(crate) const PERMISSION: &str = "fs.readUserFile";
pub(super) const ENTRY: &str = "frontend/index.js";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) enum Target {
    #[serde(rename = "taoffice-image")]
    Image,
    #[serde(rename = "taoffice-pdf")]
    Pdf,
}
impl Target {
    pub(crate) fn slug(self) -> &'static str {
        match self {
            Self::Image => "taoffice-image",
            Self::Pdf => "taoffice-pdf",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Image => "taomni-plugin-taoffice-image",
            Self::Pdf => "taomni-plugin-taoffice-pdf",
        }
    }

    pub(crate) fn version(self) -> &'static str {
        match self {
            Self::Image => "0.2.4",
            Self::Pdf => "0.3.46",
        }
    }

    fn documents(self, m: &ModuleManifest) -> bool {
        let Some(types) = &m.document else {
            return false;
        };
        match self {
            Self::Image => {
                m.name == "TaOffice Image"
                    && m.backup_paths.is_empty()
                    && types.file_kinds == ["image"]
                    && types.extensions
                        == [
                            "png", "jpg", "jpeg", "heic", "heif", "psd", "cr2", "nef", "arw", "dng",
                        ]
            }
            Self::Pdf => {
                m.name == "TaOffice PDF"
                    && m.backup_paths
                        == [
                            "plugins/taoffice-pdf/data/document-versions",
                            "plugins/taoffice-pdf/data/document-drafts",
                        ]
                    && types.file_kinds == ["pdf"]
                    && types.extensions == ["pdf"]
            }
        }
    }

    pub(super) fn accepts(self, m: &ModuleManifest) -> bool {
        m.slug == self.slug()
            && m.id == self.id()
            && m.version == self.version()
            && m.core_api_version == "1"
            && m.min_core_version.is_none()
            && m.kind == PluginKind::Media
            && m.status == PluginStatus::Stable
            && m.snapshot == SnapshotMode::File
            && !m.removal_candidate
            && current_platform() != "unsupported"
            && m.platforms.contains(current_platform())
            && m.entry.host.is_none()
            && m.entry.frontend.as_deref() == Some(ENTRY)
            && m.entry.protocol == 1
            && m.tabs.is_empty()
            && m.permissions.len() == 1
            && m.permissions.contains(PERMISSION)
            && m.vault_fixed_keys.is_empty()
            && m.commands.is_empty()
            && m.legacy_tables.is_empty()
            && m.data_schema_version == 1
            && m.data_dir == format!("plugins/{}", self.slug())
            && self.documents(m)
    }

    pub(super) fn matches(self, record: &PluginRecord, enabled: bool) -> bool {
        let state = if enabled {
            LifecycleState::Enabled
        } else {
            LifecycleState::Disabled
        };
        record.state == state && record.reason.is_none() && self.accepts(&record.manifest)
    }
}
