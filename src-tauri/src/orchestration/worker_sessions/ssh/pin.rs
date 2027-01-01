//! Only immutable, operator-provisioned public resources are available.
//! No caller supplies shell text, an SSH option, a path or a destination.
use super::super::Engine;
use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::worker_sessions) struct Pin {
    pub host_key_sha256: String,
    pub root: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub expected_revision: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub expected_tree: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub tree_directory: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub file_name: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub file_sha256: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub bytes: Option<u64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "publication"
    )]
    pub public_release: Option<Publication>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "publication"
    )]
    pub public_text: Option<Publication>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "authenticator"
    )]
    pub authenticator: Option<Authenticator>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "health"
    )]
    pub health: Option<super::super::tunnel::Service>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::worker_sessions) struct Authenticator {
    pub scheme: String,
    pub account_id: String,
}

pub(super) fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

fn health<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<super::super::tunnel::Service>, D::Error> {
    super::super::tunnel::Service::deserialize(d).map(Some)
}

fn authenticator<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Authenticator>, D::Error> {
    Authenticator::deserialize(d).map(Some)
}

fn component(name: &str) -> bool {
    (1..=96).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && !name.contains("..")
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

pub(super) fn hex_digest(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().any(|b| b != b'0')
        && text
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Pin {
    pub(in crate::orchestration::worker_sessions) fn valid(&self, engine: Engine) -> bool {
        if !self
            .host_key_sha256
            .strip_prefix("SHA256:")
            .is_some_and(|s| {
                s.len() == 43
                    && STANDARD_NO_PAD.decode(s).is_ok_and(|v| {
                        v.len() == 32
                            && v.iter().any(|x| *x != 0)
                            && STANDARD_NO_PAD.encode(&v) == s
                    })
            })
        {
            return false;
        }
        if let Some(path) = &self.tree_directory
            && (self.expected_tree.is_none()
                || path.len() > 255
                || !path.split('/').all(component)
                || path.split('/').count() > 8)
        {
            return false;
        }
        if self.expected_tree.is_some()
            && (!cfg!(target_os = "linux")
                || engine != Engine::Ssh
                || self.expected_revision.is_some()
                || self.health.is_some()
                || self.authenticator.is_some())
        {
            return false;
        }
        if let Some(auth) = &self.authenticator
            && (!cfg!(target_os = "linux")
                || engine != Engine::Ssh
                || auth.scheme != "totp-v1"
                || !uuid::Uuid::parse_str(&auth.account_id).is_ok_and(|id| {
                    id.get_version_num() == 4
                        && id.get_variant() == uuid::Variant::RFC4122
                        && id.to_string() == auth.account_id
                }))
        {
            return false;
        }
        if let Some(service) = &self.health {
            return cfg!(target_os = "linux")
                && engine == Engine::Ssh
                && self.root == "/"
                && service.valid()
                && self.authenticator.is_none()
                && self.public_release.is_none()
                && self.public_text.is_none()
                && self.expected_revision.is_none()
                && self.file_name.is_none()
                && self.file_sha256.is_none()
                && self.bytes.is_none();
        }
        match engine {
            Engine::Ssh if self.public_release.is_some() || self.public_text.is_some() => false,
            Engine::Ssh => {
                self.root.len() <= 512
                    && self.root.strip_prefix("/srv/taomni/").is_some_and(|path| {
                        path.split('/').all(component) && path.split('/').count() <= 8
                    })
                    && self
                        .expected_revision
                        .as_deref()
                        .or(self.expected_tree.as_deref())
                        .is_some_and(|rev| matches!(rev.len(), 40 | 64) && hex_digest(rev))
                    && self.file_name.is_none()
                    && self.file_sha256.is_none()
                    && self.bytes.is_none()
            }
            Engine::Sftp => {
                self.root == "/"
                    && !(self.public_release.is_some() && self.public_text.is_some())
                    && self.public_text.as_ref().is_none_or(|p| p.text(self))
                    && self
                        .public_release
                        .as_ref()
                        .is_none_or(|publication| publication.accepts(self))
                    && self.expected_revision.is_none()
                    && self.file_name.as_deref().is_some_and(component)
                    && self
                        .file_sha256
                        .as_deref()
                        .is_some_and(|s| s.len() == 64 && hex_digest(s))
                    && self
                        .bytes
                        .is_some_and(|n| (1..=8 * 1024 * 1024).contains(&n))
            }
            _ => false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::worker_sessions) struct Publication {
    pub format: String,
    pub root_modified_seconds: u32,
    pub file_modified_seconds: u32,
}

impl Publication {
    fn text(&self, pin: &Pin) -> bool {
        let now = crate::orchestration::store::now_ms() / 1000;
        cfg!(target_os = "linux")
            && self.format == "public-text-v1"
            && pin.file_name.as_deref() == Some("public.txt")
            && pin.bytes.is_some_and(|n| (1..=4096).contains(&n))
            && [self.root_modified_seconds, self.file_modified_seconds]
                .iter()
                .all(|&v| v > 0 && i64::from(v) <= now)
    }

    fn accepts(&self, pin: &Pin) -> bool {
        let now = crate::orchestration::store::now_ms() / 1000;
        cfg!(target_os = "linux")
            && self.format == "release-v1"
            && pin.file_name.as_deref() == Some("release.txt")
            && pin.bytes.is_some_and(|size| (40..=54).contains(&size))
            && [self.root_modified_seconds, self.file_modified_seconds]
                .iter()
                .all(|&mtime| mtime > 0 && i64::from(mtime) <= now)
    }
}

fn publication<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Publication>, D::Error> {
    Publication::deserialize(d).map(Some)
}
