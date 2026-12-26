//! Identity directory persistence and pure CRUD transitions.
//!
//! The first use of an application profile creates one blank default regular
//! identity. Existing legacy browser data (`browser/private` and `browser/sites`)
//! is never read, moved or deleted. Directory mutations are validated on a
//! clone and written before the in-memory state is replaced.

use super::super::model::{BrowserError, ErrorCode};
use super::storage::{ensure_identity_partition, read_directory_file, write_directory_file};
use super::types::{
    IDENTITY_SCHEMA, IdentityAction, IdentityDirectorySnapshot, IdentityState, IdentitySummary,
    MAX_IDENTITY_NAME_CHARS,
};
use crate::runtime::paths::ProfilePaths;
use serde::{Deserialize, Serialize};

pub const DEFAULT_IDENTITY_NAME: &str = "Default";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredDirectory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_import: Option<String>,
    #[serde(default)]
    pub startup: taomni_browser_routing::startup::StartupMode,
    pub format_version: u32,
    pub revision: u64,
    pub default_id: String,
    /// Ordinary main-window selection only; not a URL, lease or session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_regular_id: Option<String>,
    pub identities: Vec<IdentitySummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<super::routes::RouteRule>,
    /// Non-reusable retired IDs whose local native/filesystem data still
    /// needs cleanup. Never interpreted as active identities or rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cleanup_pending: Vec<String>,
}

impl StoredDirectory {
    pub fn snapshot(&self) -> IdentityDirectorySnapshot {
        IdentityDirectorySnapshot {
            startup: self.startup,
            rules: self.rules.clone(),
            cleanup_pending: self.cleanup_pending.clone(),
            identities: self.identities.clone(),
            default_id: self.default_id.clone(),
            revision: self.revision,
        }
    }
}

fn storage_error(detail: &str) -> BrowserError {
    BrowserError::storage(detail)
}

fn policy_error(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::PolicyDenied, false).detail(detail)
}

fn not_found() -> BrowserError {
    BrowserError::new(ErrorCode::NotFound, false).detail("identity")
}

fn normalize_name(raw: &str) -> Result<String, BrowserError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_IDENTITY_NAME_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return Err(policy_error("identity-name"));
    }
    Ok(trimmed.to_string())
}

fn normalize_optional(
    raw: Option<&str>,
    detail: &str,
    max: usize,
) -> Result<Option<String>, BrowserError> {
    let Some(value) = raw else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.chars().count() > max || trimmed.chars().any(char::is_control) {
        return Err(policy_error(detail));
    }
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_string()))
    }
}

pub(crate) fn validate_directory(directory: &StoredDirectory) -> Result<(), BrowserError> {
    if directory.format_version != IDENTITY_SCHEMA {
        return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("identity-schema"));
    }
    if directory.identities.is_empty() {
        return Err(storage_error("identity-directory"));
    }
    for id in &directory.cleanup_pending {
        super::storage::safe_identity_id(id)?;
        if directory.identities.iter().any(|i| &i.id == id) {
            return Err(storage_error("identity-cleanup"));
        }
    }
    if directory.rules.len() > 512 {
        return Err(storage_error("identity-rules"));
    }
    for (i, rule) in directory.rules.iter().enumerate() {
        super::storage::safe_identity_id(&rule.id)?;
        super::storage::safe_identity_id(&rule.identity_id)?;
        if super::routes::normalize(&rule.selector)? != rule.selector
            || directory.rules[..i]
                .iter()
                .any(|r| r.id == rule.id || r.selector == rule.selector)
        {
            return Err(storage_error("identity-rules"));
        }
    }
    let mut defaults = 0usize;
    for (index, identity) in directory.identities.iter().enumerate() {
        super::storage::safe_identity_id(&identity.id)
            .map_err(|_| storage_error("identity-directory"))?;
        if normalization_ok(&identity.name).is_err() {
            return Err(storage_error("identity-directory"));
        }
        if directory
            .identities
            .iter()
            .skip(index + 1)
            .any(|other| other.id == identity.id)
        {
            return Err(storage_error("identity-directory"));
        }
        if identity.is_default {
            defaults += 1;
        }
    }
    let default_matches = directory
        .identities
        .iter()
        .find(|identity| identity.id == directory.default_id)
        .is_some_and(|identity| identity.is_default);
    if defaults != 1 || !default_matches {
        return Err(storage_error("identity-directory"));
    }
    Ok(())
}

fn normalization_ok(name: &str) -> Result<(), BrowserError> {
    normalize_name(name).map(|_| ())
}

pub fn load_or_create(paths: &ProfilePaths) -> Result<StoredDirectory, BrowserError> {
    super::super::portable_restore::apply_pending(paths)?;
    if let Some(directory) = read_directory_file::<StoredDirectory>(paths)? {
        validate_directory(&directory)?;
        return Ok(directory);
    }
    let id = super::new_id("idn");
    ensure_identity_partition(paths, &id)?;
    let identity = IdentitySummary {
        id: id.clone(),
        name: DEFAULT_IDENTITY_NAME.to_string(),
        avatar_ref: None,
        color: None,
        state: IdentityState::Active,
        is_default: true,
        revision: 1,
    };
    let directory = StoredDirectory {
        last_import: None,
        startup: Default::default(),
        format_version: IDENTITY_SCHEMA,
        revision: 1,
        default_id: id,
        last_regular_id: None,
        identities: vec![identity],
        rules: Vec::new(),
        cleanup_pending: Vec::new(),
    };
    validate_directory(&directory)?;
    write_directory_file(paths, &directory)?;
    Ok(directory)
}

fn find_index(directory: &StoredDirectory, identity_id: &str) -> Result<usize, BrowserError> {
    directory
        .identities
        .iter()
        .position(|identity| identity.id == identity_id)
        .ok_or_else(not_found)
}

fn sync_default_flags(directory: &mut StoredDirectory) {
    for identity in &mut directory.identities {
        identity.is_default = identity.id == directory.default_id;
    }
}

/// Apply one directory action to a clone. Returns the new directory and, for
/// `Create`, the generated identity id so the caller can prepare its storage
/// partition before persisting the directory.
pub fn apply_action(
    current: &StoredDirectory,
    action: &IdentityAction,
) -> Result<(StoredDirectory, Option<String>), BrowserError> {
    let mut directory = current.clone();
    match action {
        IdentityAction::SetStartup { mode } => {
            directory.startup = *mode;
            directory.revision = directory.revision.saturating_add(1);
            Ok((directory, None))
        }
        IdentityAction::CreateFromCurrent { name, .. } => apply_action(
            &directory,
            &IdentityAction::Create {
                name: name.clone(),
                avatar_ref: None,
                color: None,
            },
        ),
        IdentityAction::PutRule {
            rule_id,
            selector,
            identity_id,
        } => {
            let idx = find_index(current, identity_id)?;
            if current.identities[idx].state != IdentityState::Active {
                return Err(policy_error("identity-disabled"));
            }
            super::routes::put(
                &mut directory.rules,
                rule_id.as_deref(),
                selector,
                identity_id,
            )?;
            directory.revision = directory.revision.saturating_add(1);
            Ok((directory, None))
        }
        IdentityAction::RemoveRule { rule_id } => {
            let idx = directory
                .rules
                .iter()
                .position(|r| r.id == *rule_id)
                .ok_or_else(not_found)?;
            directory.rules.remove(idx);
            directory.revision = directory.revision.saturating_add(1);
            Ok((directory, None))
        }
        IdentityAction::Create {
            name,
            avatar_ref,
            color,
        } => {
            let id = super::new_id("idn");
            let identity = IdentitySummary {
                id: id.clone(),
                name: normalize_name(name)?,
                avatar_ref: normalize_optional(avatar_ref.as_deref(), "identity-avatar", 256)?,
                color: normalize_optional(color.as_deref(), "identity-color", 32)?,
                state: IdentityState::Active,
                is_default: false,
                revision: 1,
            };
            directory.identities.push(identity);
            directory.revision = directory.revision.saturating_add(1);
            sync_default_flags(&mut directory);
            Ok((directory, Some(id)))
        }
        IdentityAction::Edit {
            identity_id,
            name,
            avatar_ref,
            color,
        } => {
            if name.is_none() && avatar_ref.is_none() && color.is_none() {
                return Err(policy_error("identity-edit"));
            }
            let index = find_index(&directory, identity_id)?;
            let identity = &mut directory.identities[index];
            if let Some(name) = name {
                identity.name = normalize_name(name)?;
            }
            if let Some(avatar) = avatar_ref {
                identity.avatar_ref = normalize_optional(Some(avatar), "identity-avatar", 256)?;
            }
            if let Some(color) = color {
                identity.color = normalize_optional(Some(color), "identity-color", 32)?;
            }
            identity.revision = identity.revision.saturating_add(1);
            directory.revision = directory.revision.saturating_add(1);
            Ok((directory, None))
        }
        IdentityAction::SetDefault { identity_id } => {
            let index = find_index(&directory, identity_id)?;
            if directory.identities[index].state != IdentityState::Active {
                return Err(policy_error("identity-disabled"));
            }
            if directory.default_id != *identity_id {
                directory.default_id = identity_id.clone();
                directory.revision = directory.revision.saturating_add(1);
                sync_default_flags(&mut directory);
            }
            Ok((directory, None))
        }
        IdentityAction::Disable { identity_id } => {
            let index = find_index(&directory, identity_id)?;
            if directory.identities[index].is_default || directory.default_id == *identity_id {
                return Err(policy_error("identity-default"));
            }
            if directory.identities[index].state != IdentityState::Disabled {
                directory.identities[index].state = IdentityState::Disabled;
                directory.identities[index].revision =
                    directory.identities[index].revision.saturating_add(1);
                directory.revision = directory.revision.saturating_add(1);
            }
            Ok((directory, None))
        }
        IdentityAction::Enable { identity_id } => {
            let index = find_index(&directory, identity_id)?;
            if directory.identities[index].state != IdentityState::Active {
                directory.identities[index].state = IdentityState::Active;
                directory.identities[index].revision =
                    directory.identities[index].revision.saturating_add(1);
                directory.revision = directory.revision.saturating_add(1);
            }
            Ok((directory, None))
        }
        IdentityAction::Delete {
            identity_id,
            replacement_default_id,
        } => {
            let index = find_index(&directory, identity_id)?;
            if directory.identities.len() <= 1 {
                return Err(policy_error("identity-last"));
            }
            let was_default = directory.default_id == *identity_id;
            if was_default {
                let replacement = replacement_default_id
                    .as_deref()
                    .ok_or_else(|| policy_error("identity-replacement"))?;
                if replacement == identity_id {
                    return Err(policy_error("identity-replacement"));
                }
                let replacement_index = find_index(&directory, replacement)?;
                if directory.identities[replacement_index].state != IdentityState::Active {
                    return Err(policy_error("identity-replacement"));
                }
                directory.default_id = replacement.to_string();
            }
            directory.identities.remove(index);
            directory.cleanup_pending.push(identity_id.clone());
            directory.revision = directory.revision.saturating_add(1);
            sync_default_flags(&mut directory);
            if directory.default_id == *identity_id {
                return Err(policy_error("identity-replacement"));
            }
            Ok((directory, None))
        }
    }
}

/// Prepare storage and persist a validated directory change.
pub fn prepare_and_write(
    paths: &ProfilePaths,
    next: &StoredDirectory,
    created_id: Option<&str>,
) -> Result<(), BrowserError> {
    if let Some(id) = created_id {
        ensure_identity_partition(paths, id)?;
    }
    validate_directory(next)?;
    write_directory_file(paths, next)
}
