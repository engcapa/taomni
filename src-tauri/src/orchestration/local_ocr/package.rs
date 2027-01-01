//! Package eligibility for one private OCR decision. The command list
//! describes the signed host and grants no recording or redaction rights.
use super::{ASSETS, SLUG, VERSION};
use crate::plugin::{ModuleManifest, PluginKind, PluginStatus, SnapshotMode, current_platform};
use taomni_screenshot_api::COMMANDS;

#[cfg(windows)]
const HOST: &str = "taomni-plugin-screenshot.exe";
#[cfg(not(windows))]
const HOST: &str = "taomni-plugin-screenshot";

pub(super) fn supports(m: &ModuleManifest) -> bool {
    m.slug == SLUG
        && m.id == "taomni-plugin-screenshot"
        && m.version == VERSION
        && m.core_api_version == "1"
        && m.min_core_version.is_none()
        && m.kind == PluginKind::Media
        && m.status == PluginStatus::Stable
        && m.snapshot == SnapshotMode::File
        && !m.removal_candidate
        && m.platforms.contains(current_platform())
        && m.entry.frontend.as_deref() == Some(ASSETS[0])
        && m.entry.host.as_deref() == Some(HOST)
        && m.entry.protocol == 1
        && m.tabs.is_empty()
        && m.permissions.is_empty()
        && m.vault_fixed_keys.is_empty()
        && m.commands.len() == COMMANDS.len()
        && COMMANDS.iter().all(|command| m.commands.contains(*command))
        && m.data_dir == "plugins/screenshot"
        && m.data_schema_version == 1
        && m.backup_paths.is_empty()
        && m.legacy_tables.is_empty()
        && m.document.is_none()
}
