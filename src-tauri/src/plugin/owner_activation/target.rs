//! Five reviewed frontend-only packages. An empty command list alone is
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
    #[serde(rename = "taoffice-visio")]
    Visio,
    #[serde(rename = "taoffice-word")]
    Word,
    #[serde(rename = "taoffice-ppt")]
    Ppt,
}
impl Target {
    pub(crate) fn slug(self) -> &'static str {
        match self {
            Self::Image => "taoffice-image",
            Self::Pdf => "taoffice-pdf",
            Self::Visio => "taoffice-visio",
            Self::Word => "taoffice-word",
            Self::Ppt => "taoffice-ppt",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Image => "taomni-plugin-taoffice-image",
            Self::Pdf => "taomni-plugin-taoffice-pdf",
            Self::Visio => "taomni-plugin-taoffice-visio",
            Self::Word => "taomni-plugin-taoffice-word",
            Self::Ppt => "taomni-plugin-taoffice-ppt",
        }
    }

    pub(crate) fn version(self) -> &'static str {
        match self {
            Self::Image => "0.2.5",
            Self::Pdf => "0.3.47",
            Self::Visio => "0.4.11",
            Self::Word => "0.6.55",
            Self::Ppt => "0.3.65",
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
            Self::Visio => {
                m.name == "TaOffice Visio"
                    && m.backup_paths
                        == [
                            "plugins/taoffice-visio/data/document-versions",
                            "plugins/taoffice-visio/data/document-drafts",
                        ]
                    && types.file_kinds == ["visio"]
                    && types.extensions == ["vsdx", "vsdm", "vstx", "vsd", "vss", "vst", "drawio"]
            }
            Self::Word => {
                m.name == "TaOffice Word"
                    && m.backup_paths
                        == [
                            "plugins/taoffice-word/data/document-versions",
                            "plugins/taoffice-word/data/document-drafts",
                        ]
                    && types.file_kinds == ["word"]
                    && types.extensions == ["docx", "doc", "docm", "odt", "rtf"]
            }
            Self::Ppt => {
                m.name == "TaOffice PowerPoint"
                    && m.backup_paths
                        == [
                            "plugins/taoffice-ppt/data/document-versions",
                            "plugins/taoffice-ppt/data/document-drafts",
                        ]
                    && types.file_kinds == ["powerpoint"]
                    && types.extensions == ["pptx", "ppt", "odp"]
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn visio() -> (Target, ModuleManifest) {
        let target = serde_json::from_value(json!("taoffice-visio")).unwrap();
        let manifest =
            serde_json::from_str(include_str!("../../../plugins/taoffice-visio/module.json"))
                .unwrap();
        (target, manifest)
    }

    #[test]
    fn six_target_release_checks_each_manifest_and_rejects_earlier_versions() {
        let targets = [
            "windows-x86_64",
            "windows-aarch64",
            "linux-x86_64",
            "linux-aarch64",
            "darwin-x86_64",
            "darwin-aarch64",
        ];
        for (target, version, raw) in [
            (
                Target::Image,
                "0.2.4",
                include_str!("../../../plugins/taoffice-image/module.json"),
            ),
            (
                Target::Pdf,
                "0.3.46",
                include_str!("../../../plugins/taoffice-pdf/module.json"),
            ),
            (
                Target::Visio,
                "0.4.10",
                include_str!("../../../plugins/taoffice-visio/module.json"),
            ),
            (
                Target::Word,
                "0.6.54",
                include_str!("../../../plugins/taoffice-word/module.json"),
            ),
            (
                Target::Ppt,
                "0.3.64",
                include_str!("../../../plugins/taoffice-ppt/module.json"),
            ),
        ] {
            let mut manifest: ModuleManifest = serde_json::from_str(raw).unwrap();
            assert_eq!(manifest.platforms.len(), targets.len());
            assert!(targets.iter().all(|p| manifest.platforms.contains(*p)));
            assert_eq!(
                target.accepts(&manifest),
                current_platform() != "unsupported"
            );
            manifest.version = version.into();
            assert!(!target.accepts(&manifest));
        }
    }

    #[test]
    fn r2256_only_the_reviewed_diagram_editor_can_use_its_binding() {
        let (target, manifest) = visio();
        assert_eq!(
            target.accepts(&manifest),
            current_platform() != "unsupported"
        );
        assert!(!Target::Image.accepts(&manifest));
        assert!(!Target::Pdf.accepts(&manifest));
        assert_eq!(serde_json::to_value(target).unwrap(), "taoffice-visio");
        for invalid in [
            "taoffice-excel",
            "taoffice-project",
            "taoffice-visio/",
            "TaOffice-Visio",
            "../taoffice-visio",
        ] {
            assert!(serde_json::from_value::<Target>(json!(invalid)).is_err());
        }
    }

    #[test]
    fn r2256_diagram_types_and_backups_must_match_the_original_renderer() {
        let (target, manifest) = visio();
        for (field, value) in [
            ("version", json!("0.4.9")),
            ("name", json!("TaOffice PDF")),
            ("slug", json!("taoffice-pdf")),
            ("backupPaths", json!([])),
            (
                "backupPaths",
                json!([
                    "plugins/taoffice-pdf/data/document-versions",
                    "plugins/taoffice-pdf/data/document-drafts"
                ]),
            ),
            ("permissions", json!(["fs.readUserFile", "network.egress"])),
            ("commands", json!(["diagram.open"])),
            (
                "entry",
                json!({"frontend":ENTRY,"protocol":1,"host":"sidecar"}),
            ),
            (
                "document",
                json!({"fileKinds":["visio"],"extensions":["vsdx"]}),
            ),
            (
                "document",
                json!({"fileKinds":["visio"],"extensions":["vsdx","vsdm","vstx","vsd","vss","vst","drawio","pdf"]}),
            ),
        ] {
            let mut raw = serde_json::to_value(&manifest).unwrap();
            raw[field] = value;
            let changed = serde_json::from_value(raw).unwrap();
            assert!(!target.accepts(&changed), "{field}");
        }
    }
}

#[cfg(test)]
#[path = "editor_tests.rs"]
mod editor_tests;
