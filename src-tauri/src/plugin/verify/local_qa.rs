//! Disposable local modules are a separate signature domain. A QA build only
//! admits exact archive identities compiled into that build. A renderer, a
//! sidecar or an installed manifest can never supply a verification key.
use super::{
    TrustError,
    catalog::{PLATFORMS, valid_slug},
    compare_versions, host_platform,
    signature::{SignatureVerifier, signature_envelope},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use std::{collections::BTreeSet, fs, path::Path};

pub(super) const DOMAIN: &[u8] = b"taomni.local-qa.module.v1\0";
pub(super) const LABEL: &str = "untrusted comment: Taomni disposable local QA only";

#[cfg(all(
    debug_assertions,
    feature = "local-qa-module-trust",
    not(feature = "qa-release-trust-gates")
))]
const COMPILED: Option<&str> = option_env!("TAOMNI_LOCAL_QA_MODULE_PINS");
#[cfg(not(all(
    debug_assertions,
    feature = "local-qa-module-trust",
    not(feature = "qa-release-trust-gates")
)))]
const COMPILED: Option<&str> = None;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    slug: String,
    version: String,
    platform: String,
    sha256: String,
    public_key: String,
}

fn invalid() -> TrustError {
    TrustError::Package("invalid local QA module authorization".into())
}

pub(super) fn mixed() -> bool {
    COMPILED.is_some()
        && crate::qa_profile_active()
        && [
            option_env!("TAOMNI_CEF_WORKBENCH_PIN"),
            option_env!("TAOMNI_CEF_COMPAT_PIN"),
            option_env!("TAOMNI_CEF_COMPAT_UPGRADE_PIN"),
            option_env!("TAOMNI_CEF_COMPAT_LEGACY_PIN"),
        ]
        .iter()
        .any(Option::is_some)
}

fn public_key(encoded: &str) -> Result<SignatureVerifier, TrustError> {
    if encoded.len() > 1024 {
        return Err(invalid());
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| invalid())?;
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
    let mut lines = text.lines();
    if lines.next() != Some(LABEL) {
        return Err(invalid());
    }
    let raw = STANDARD
        .decode(lines.next().ok_or_else(invalid)?)
        .map_err(|_| invalid())?;
    if lines.next().is_some() || raw.len() != 42 || !raw.starts_with(b"Ed") {
        return Err(invalid());
    }
    SignatureVerifier::encoded_key(encoded)
}

fn pins(raw: &str) -> Result<Vec<Pin>, TrustError> {
    if raw.len() > 256 * 1024 {
        return Err(invalid());
    }
    // Serde also permits positional sequences for a derived struct. Require
    // JSON objects and then re-parse the source to reject duplicate keys.
    let entries: Vec<serde_json::Value> = serde_json::from_str(raw).map_err(|_| invalid())?;
    if !entries.iter().all(serde_json::Value::is_object) {
        return Err(invalid());
    }
    let list: Vec<Pin> = serde_json::from_str(raw).map_err(|_| invalid())?;
    if list.is_empty() || list.len() > 256 {
        return Err(invalid());
    }
    let mut identities = BTreeSet::new();
    let mut archives = BTreeSet::new();
    for pin in &list {
        if pin.slug == "tao-browser"
            || !valid_slug(&pin.slug)
            || pin.platform != host_platform()
            || !PLATFORMS.contains(&pin.platform.as_str())
            || pin.sha256.len() != 64
            || !pin
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || !identities.insert((&pin.slug, &pin.version))
            || !archives.insert(&pin.sha256)
        {
            return Err(invalid());
        }
        compare_versions(&pin.version, &pin.version)?;
        public_key(&pin.public_key)?;
    }
    Ok(list)
}

impl Pin {
    pub(super) fn comment(&self) -> String {
        format!(
            "scope=local-qa id=taomni-plugin-{} version={} platform={} coreApiVersion={} sha256={}",
            self.slug,
            self.version,
            self.platform,
            crate::plugin::CORE_API_VERSION,
            self.sha256
        )
    }

    pub(super) fn check_path(&self, path: &Path) -> Result<(), TrustError> {
        let suffix = Path::new(crate::QA_APP_ID)
            .join("plugins")
            .join(&self.slug)
            .join("versions")
            .join(&self.version);
        if !path.is_absolute()
            || path
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            || !path.ends_with(&suffix)
            || !fs::canonicalize(path)?.ends_with(&suffix)
        {
            return Err(invalid());
        }
        for ancestor in path.ancestors().take(5) {
            let meta = fs::symlink_metadata(ancestor)?;
            if !meta.is_dir() || meta.file_type().is_symlink() {
                return Err(invalid());
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err(invalid());
                }
            }
        }
        Ok(())
    }
}

fn select(
    compiled: Option<&str>,
    qa: bool,
    conflict: bool,
    detached: &str,
) -> Result<Option<SignatureVerifier>, TrustError> {
    let Some(raw) = compiled.filter(|_| qa) else {
        return Ok(None);
    };
    if conflict {
        return Err(invalid());
    }
    let candidates = pins(raw)?;
    let envelope = signature_envelope(detached)?;
    let Some(hint) = envelope
        .lines()
        .nth(2)
        .and_then(|line| line.strip_prefix("trusted comment: "))
    else {
        return Ok(None);
    };
    if !hint.starts_with("scope=local-qa ") {
        return Ok(None);
    }
    // An unverified comment may only nominate one candidate. The signed
    // comment, archive hash, host platform and package tree are checked again.
    let pin = candidates
        .into_iter()
        .find(|p| p.comment() == hint)
        .ok_or_else(invalid)?;
    let mut key = public_key(&pin.public_key)?;
    key.local_qa = Some(pin);
    Ok(Some(key))
}

pub(super) fn candidate(detached: &str) -> Result<Option<SignatureVerifier>, TrustError> {
    select(COMPILED, crate::qa_profile_active(), mixed(), detached)
}

#[cfg(test)]
mod tests;
