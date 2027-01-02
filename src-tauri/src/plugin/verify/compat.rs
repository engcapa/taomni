//! A QA desktop can open a pinned comparison package or a matched pair. No
//! runtime switch, release key replacement, proxy exception or URL allowance.
//! The older Windows workbench has an independent fixture-only contract.
use super::{TrustError, archive::TreeDigests, host_platform, signature::SignatureVerifier};
use crate::plugin::ModuleManifest;
use sha2::{Digest, Sha256};
use std::path::Path;

#[cfg(test)]
mod qa;

const PLATFORM_HOST: &str = "taomni-plugin-tao-browser";
const WINDOWS_HOST: &str = "taomni-plugin-tao-browser.exe";
const LINUX_NAMES: &str = "5ddc2f912f5b8635b8301eb3987f1aade0df75455a55508d6bd128f9ab4adafc";

#[derive(Debug, Clone)]
pub(super) struct Pin {
    pub platform: String,
    pub version: String,
    pub digest: String,
    index: String,
    runtime: String,
    public: String,
}

fn invalid() -> TrustError {
    TrustError::Package("invalid browser comparison package".into())
}

fn declaration() -> Result<ModuleManifest, TrustError> {
    Ok(serde_json::from_str(include_str!(
        "../../../plugins/tao-browser/module.json"
    ))?)
}

fn hex(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Pin {
    pub fn parse(raw: &str) -> Result<Self, TrustError> {
        Self::decode(raw, false)
    }

    fn decode(raw: &str, migration: bool) -> Result<Self, TrustError> {
        let mut parts = raw.split(':');
        let [
            Some(platform),
            Some(version),
            Some(digest),
            Some(index),
            Some(runtime),
            Some(public),
            None,
        ] = std::array::from_fn(|_| parts.next())
        else {
            return Err(invalid());
        };
        if platform != host_platform()
            || !matches!(
                platform,
                "linux-x86_64" | "darwin-x86_64" | "darwin-aarch64" | "windows-x86_64"
            )
            || if migration {
                platform != "windows-x86_64" || version != "0.1.0"
            } else {
                version != declaration()?.version && version != "0.3.1"
            }
            || ![digest, index, runtime].into_iter().all(hex)
            || public.is_empty()
            || public.len() > 1024
        {
            return Err(invalid());
        }
        Ok(Self {
            platform: platform.to_owned(),
            version: version.to_owned(),
            digest: digest.to_owned(),
            index: index.to_owned(),
            runtime: runtime.to_owned(),
            public: public.to_owned(),
        })
    }

    pub fn key(self) -> Result<SignatureVerifier, TrustError> {
        let mut verifier = SignatureVerifier::encoded_key(&self.public)?;
        verifier.compat = Some(self);
        Ok(verifier)
    }

    pub fn check(&self, manifest: &ModuleManifest, tree: &TreeDigests) -> Result<(), TrustError> {
        let mut expected = declaration()?;
        expected.name = "Tao Browser (isolated QA)".into();
        expected.version.clone_from(&self.version);
        if self.version == "0.1.0" {
            if self.platform != "windows-x86_64" {
                return Err(invalid());
            }
            expected.min_core_version = Some("0.6.15".into());
        }
        expected.platforms = [self.platform.clone()].into();
        let host = if self.platform == "windows-x86_64" {
            WINDOWS_HOST
        } else {
            PLATFORM_HOST
        };
        expected.entry.host = Some(host.to_owned());
        if *manifest != expected
            || self.platform != host_platform()
            || tree.get("cef-index.json") != Some(&self.index)
            || ![
                "module.json",
                "SHA256SUMS",
                host,
                "frontend/index.js",
                "runtime/LICENSE.txt",
                "runtime/CREDITS.html",
            ]
            .iter()
            .all(|&name| tree.contains_key(name))
        {
            return Err(invalid());
        }
        let mut hashes = Sha256::new();
        let mut names = Sha256::new();
        let mut files = 0;
        for (path, digest) in tree {
            if let Some(name) = path.strip_prefix("runtime/") {
                names.update(format!("{name}\n"));
                hashes.update(format!("{digest}  {name}\n"));
                files += 1;
            }
        }
        if tree.len() != files + 5 || hex::encode(hashes.finalize()) != self.runtime {
            return Err(invalid());
        }
        let valid = match self.platform.as_str() {
            "linux-x86_64" => files == 232 && hex::encode(names.finalize()) == LINUX_NAMES,
            "windows-x86_64" => {
                files == 236
                    && [
                        "taomni_browser.exe",
                        "taomni_browser.dll",
                        "libcef.dll",
                        "locales/en-US.pak",
                    ]
                    .iter()
                    .all(|name| tree.contains_key(&format!("runtime/{name}")))
            }
            "darwin-aarch64" | "darwin-x86_64" => darwin(tree, files),
            _ => false,
        };
        valid.then_some(()).ok_or_else(invalid)
    }
}

fn darwin(tree: &TreeDigests, files: usize) -> bool {
    (10..=4096).contains(&files)
        && taomni_browser_routing::windows_release::mac_inventory(
            tree.keys().filter_map(|path| path.strip_prefix("runtime/")),
        )
}

fn candidates(current: &str, next: Option<&str>) -> Result<Vec<Pin>, TrustError> {
    let first = Pin::parse(current)?;
    if first.version != declaration()?.version {
        return Err(invalid());
    }
    let Some(next) = next else {
        return Ok(vec![first]);
    };
    let update = Pin::parse(next)?;
    if update.version != "0.3.1"
        || update.digest == first.digest
        || update.public != first.public
        || update.index != first.index
        || update.runtime != first.runtime
    {
        return Err(invalid());
    }
    Ok(vec![first, update])
}

fn with_migration(mut pins: Vec<Pin>, legacy: Option<&str>) -> Result<Vec<Pin>, TrustError> {
    let Some(raw) = legacy else {
        return Ok(pins);
    };
    let old = Pin::decode(raw, true)?;
    if pins.len() != 2
        || pins.iter().any(|pin| {
            pin.platform != old.platform
                || pin.public != old.public
                || pin.runtime == old.runtime
                || pin.index == old.index
                || pin.digest == old.digest
        })
    {
        return Err(invalid());
    }
    pins.push(old);
    Ok(pins)
}

// The legacy workbench and the signed CEF comparison share this gate.
// Local package QA and the production-key release harness are separate
// builds, even when their runtime profile also uses the QA identifier.
pub(super) fn browser_profile(qa: bool) -> bool {
    cfg!(all(
        debug_assertions,
        not(feature = "qa-release-trust-gates"),
        not(feature = "local-qa-module-trust")
    )) && qa
        && option_env!("TAOMNI_LOCAL_QA_MODULE_PINS").is_none()
}

fn compiled() -> Result<Vec<Pin>, TrustError> {
    if !browser_profile(crate::qa_profile_active()) {
        return Ok(Vec::new());
    }
    let Some(raw) = option_env!("TAOMNI_CEF_COMPAT_PIN") else {
        return Ok(Vec::new());
    };
    if option_env!("TAOMNI_CEF_WORKBENCH_PIN").is_some() {
        return Err(invalid());
    }
    with_migration(
        candidates(raw, option_env!("TAOMNI_CEF_COMPAT_UPGRADE_PIN"))?,
        option_env!("TAOMNI_CEF_COMPAT_LEGACY_PIN"),
    )
}

// Apply the same QA-only pin check to external link offers. An old V2
// migration host has no reviewed network policy and is never eligible.
pub(crate) fn comparison_handoff(digest: &str) -> bool {
    compiled().is_ok_and(|pins| {
        pins.iter()
            .any(|pin| pin.version != "0.1.0" && pin.digest == digest)
    })
}

pub(super) fn installed(path: &Path) -> Result<Option<SignatureVerifier>, TrustError> {
    let root = Path::new(crate::QA_APP_ID).join("plugins/tao-browser/versions");
    if !path.parent().is_some_and(|base| base.ends_with(&root)) {
        return Ok(None);
    }
    compiled()?
        .into_iter()
        .find(|pin| path.ends_with(root.join(&pin.version)))
        .map(Pin::key)
        .transpose()
}

fn select(pins: Vec<Pin>, detached: &str) -> Result<Option<Pin>, TrustError> {
    if pins.len() != 2
        && !(pins.len() == 3 && pins[2].platform == "windows-x86_64" && pins[2].version == "0.1.0")
    {
        return Ok(None);
    }
    // This unverified text can only nominate a compiled candidate. The normal
    // archive verifier authenticates the entire envelope, digest and tree.
    let normalized = super::signature::signature_envelope(detached)?;
    let hint = normalized.lines().nth(2);
    Ok(pins.into_iter().find(|pin| {
        let expected = format!(
            "trusted comment: id={PLATFORM_HOST} version={} platform={} coreApiVersion=1 sha256={}",
            pin.version, pin.platform, pin.digest
        );
        hint == Some(expected.as_str())
    }))
}

// The offline form can rehearse a signed upgrade only on a QA desktop
// built with both exact archive identities. Catalog, updater, normal
// installations and the single-pin snapshot still use their original keys.
pub(super) fn offline(detached: &str) -> Result<SignatureVerifier, TrustError> {
    match select(compiled()?, detached)? {
        Some(pin) => pin.key(),
        None => SignatureVerifier::embedded(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_qa_keys_require_an_exclusive_debug_desktop() {
        assert!(!browser_profile(false));
        let isolated = cfg!(debug_assertions)
            && !cfg!(feature = "qa-release-trust-gates")
            && !cfg!(feature = "local-qa-module-trust")
            && option_env!("TAOMNI_LOCAL_QA_MODULE_PINS").is_none();
        assert_eq!(browser_profile(true), isolated);
        if !isolated {
            assert!(compiled().unwrap().is_empty());
            assert_eq!(super::super::workbench::workbench_proxy(), None);
            assert!(!comparison_handoff(&"a".repeat(64)));
        }
    }

    #[test]
    fn offline_rehearsal_requires_an_exact_pair_before_signature_verification() {
        let entry = |version: &str, sha: &str| {
            format!(
                "{}:{version}:{sha}:{}:{}:key",
                host_platform(),
                "b".repeat(64),
                "c".repeat(64)
            )
        };
        let base = declaration().unwrap().version;
        let a = entry(&base, &"1".repeat(64));
        let b = entry("0.3.1", &"2".repeat(64));
        let request = format!(
            "untrusted comment: QA\nignored\ntrusted comment: id={PLATFORM_HOST} version=0.3.1 platform={} coreApiVersion=1 sha256={}\nignored",
            host_platform(),
            "2".repeat(64)
        );
        let pair = || candidates(&a, Some(&b)).unwrap();
        let old = entry("0.1.0", &"3".repeat(64))
            .replace(&"b".repeat(64), &"4".repeat(64))
            .replace(&"c".repeat(64), &"5".repeat(64));
        assert!(with_migration(pair(), Some(&a)).is_err());
        assert!(with_migration(candidates(&a, None).unwrap(), Some(&old)).is_err());
        assert!(with_migration(pair(), Some(&old.replace("key", "other"))).is_err());
        assert!(with_migration(pair(), Some(&entry("0.1.0", &"3".repeat(64)))).is_err());
        assert_eq!(
            with_migration(pair(), Some(&old)).is_ok(),
            host_platform() == "windows-x86_64"
        );
        assert!(
            select(candidates(&a, None).unwrap(), &request)
                .unwrap()
                .is_none()
        );
        assert_eq!(select(pair(), &request).unwrap().unwrap().version, "0.3.1");
        assert!(
            select(pair(), &request.replace("tao-browser", "other"))
                .unwrap()
                .is_none()
        );
        assert!(
            select(pair(), &request.replace(&"2".repeat(64), &"3".repeat(64)))
                .unwrap()
                .is_none()
        );
        assert!(candidates(&b, Some(&a)).is_err());
        assert!(candidates(&a, Some(&b.replace("key", "other"))).is_err());
        assert!(candidates(&a, Some(&b.replace(&"b".repeat(64), &"d".repeat(64)))).is_err());
        assert!(candidates(&a, Some(&b.replace(&"2".repeat(64), &"1".repeat(64)))).is_err());
        assert!(select(pair(), &request).unwrap().unwrap().key().is_err());
    }

    #[test]
    fn comparison_is_bound_to_the_cpu_version_archive_and_payload() {
        let raw = format!(
            "{}:{}:{}:{}:{}:key",
            host_platform(),
            declaration().unwrap().version,
            "a".repeat(64),
            "b".repeat(64),
            "c".repeat(64)
        );
        let pin = Pin::parse(&raw).unwrap();
        assert!(
            pin.check(&declaration().unwrap(), &TreeDigests::default())
                .is_err()
        );
        assert!(pin.key().is_err());
        for wrong in [
            raw.replace(host_platform(), "wrong"),
            raw.replace("0.3.0", "0.1.0"),
            raw.replace("aaaa", "AAAA"),
            format!("{raw}:unused"),
        ] {
            assert!(Pin::parse(&wrong).is_err());
        }
        assert!(SignatureVerifier::release_key().unwrap().compat.is_none());
        assert!(SignatureVerifier::embedded().unwrap().compat.is_none());
    }
}
