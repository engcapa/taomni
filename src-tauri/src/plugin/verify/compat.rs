//! A QA desktop can open one exact preinstalled comparison package. No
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
            || version != declaration()?.version && !(cfg!(test) && version == "0.2.1")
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
    const ROOT: &str = "runtime/taomni_browser.app/Contents";
    (10..=4096).contains(&files)
        && tree.keys().filter(|p| p.starts_with("runtime/"))
            .all(|p| p.starts_with("runtime/taomni_browser.app/Contents/")
                || matches!(p.as_str(), "runtime/LICENSE.txt" | "runtime/CREDITS.html"))
        && ["Info.plist","MacOS/taomni_browser","_CodeSignature/CodeResources",
            "Frameworks/Chromium Embedded Framework.framework/Versions/A/Chromium Embedded Framework"]
            .iter().all(|name| tree.contains_key(&format!("{ROOT}/{name}")))
        && [""," (GPU)"," (Alerts)"," (Plugin)"," (Renderer)"].iter().all(|suffix| {
            let helper = format!("taomni_browser Helper{suffix}");
            let path = format!("{ROOT}/Frameworks/{helper}.app/Contents");
            tree.contains_key(&format!("{path}/MacOS/{helper}"))
                && tree.contains_key(&format!("{path}/_CodeSignature/CodeResources"))
        })
}

pub(super) fn installed(path: &Path) -> Result<Option<SignatureVerifier>, TrustError> {
    if !cfg!(debug_assertions) || !crate::qa_profile_active() {
        return Ok(None);
    }
    let Some(raw) = option_env!("TAOMNI_CEF_COMPAT_PIN") else {
        return Ok(None);
    };
    if !path.ends_with(
        Path::new(crate::QA_APP_ID)
            .join("plugins/tao-browser/versions")
            .join(declaration()?.version),
    ) {
        return Ok(None);
    }
    if option_env!("TAOMNI_CEF_WORKBENCH_PIN").is_some() {
        return Err(invalid());
    }
    Pin::parse(raw)?.key().map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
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
            raw.replace("0.2.0", "0.1.0"),
            raw.replace("aaaa", "AAAA"),
            format!("{raw}:unused"),
        ] {
            assert!(Pin::parse(&wrong).is_err());
        }
        assert!(SignatureVerifier::release_key().unwrap().compat.is_none());
        assert!(SignatureVerifier::embedded().unwrap().compat.is_none());
    }
}
