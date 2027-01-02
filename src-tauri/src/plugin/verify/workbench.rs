//! A single preinstalled Windows QA archive in an isolated desktop build.
//! No alternative key for normal/offline installs, catalog, updater, external
//! handoff, other modules, profiles or versions. Nothing is read from runtime
//! environment variables, the manifest or a renderer to select this key.
use super::{TrustError, archive::TreeDigests, signature::SignatureVerifier};
use crate::plugin::ModuleManifest;
use std::path::Path;

struct Pin<'a> {
    sha: &'a str,
    public: &'a str,
    port: u16,
    tls: u16,
    reject: u16,
    proxy: u16,
}

impl<'a> Pin<'a> {
    fn parse(raw: &'a str) -> Option<Self> {
        let mut values = raw.split(':');
        let sha = values.next()?;
        let public = values.next()?;
        let port = values.next()?.parse::<u16>().ok()?;
        let tls = values.next()?.parse::<u16>().ok()?;
        let reject = values.next()?.parse::<u16>().ok()?;
        let proxy = values.next()?.parse::<u16>().ok()?;
        let ports = std::collections::BTreeSet::from([port, tls, reject, proxy]);
        if values.next().is_some()
            || ports.len() != 4
            || ports.iter().any(|p| *p < 1024)
            || public.is_empty()
            || sha.len() != 64
            || !sha.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return None;
        }
        Some(Self {
            sha,
            public,
            port,
            tls,
            reject,
            proxy,
        })
    }
    fn site(&self, address: &str) -> bool {
        address.starts_with(&format!("http://document.taomni.test:{}/", self.port))
            || [self.tls, self.reject]
                .iter()
                .any(|p| address.starts_with(&format!("https://127.0.0.1:{p}/")))
    }
}

fn pin() -> Option<Pin<'static>> {
    if !cfg!(all(windows, target_arch = "x86_64", debug_assertions))
        || !crate::qa_profile_active()
        || super::local_qa::mixed()
    {
        return None;
    }
    Pin::parse(option_env!("TAOMNI_CEF_WORKBENCH_PIN")?)
}

pub(crate) fn workbench_site(address: &str) -> bool {
    pin().is_some_and(|p| p.site(address))
}

pub(crate) fn workbench_proxy() -> Option<u16> {
    pin().map(|p| p.proxy)
}

pub(super) fn installed_key(path: &Path) -> Result<SignatureVerifier, TrustError> {
    if let Some(key) = super::compat::installed(path)? {
        return Ok(key);
    }
    if let Some(pin) = pin()
        && path.ends_with(
            Path::new("com.taomni.app.qa")
                .join("plugins")
                .join("tao-browser")
                .join("versions")
                .join("0.2.0"),
        )
    {
        return SignatureVerifier::pinned_workbench(pin.public, pin.sha);
    }
    SignatureVerifier::embedded()
}

fn expected(version: &str) -> Result<ModuleManifest, TrustError> {
    let mut manifest: ModuleManifest =
        serde_json::from_str(include_str!("../../../plugins/tao-browser/module.json"))?;
    if version != manifest.version && !(cfg!(test) && version == "0.2.1-qa.1") {
        return Err(TrustError::Package("unrecognized workbench version".into()));
    }
    manifest.version = version.into();
    manifest.name = "Tao Browser (isolated QA)".into();
    manifest.platforms = ["windows-x86_64".to_owned()].into();
    manifest.entry.host = Some("taomni-plugin-tao-browser.exe".to_owned());
    manifest.permissions.insert("network.egress".into());
    Ok(manifest)
}

pub(super) fn check(manifest: &ModuleManifest, tree: &TreeDigests) -> Result<(), TrustError> {
    if manifest != &expected(&manifest.version)?
        || tree.len() != 241
        || ![
            "cef-index.json",
            "runtime/taomni_browser.dll",
            "runtime/taomni_browser.exe",
            "runtime/libcef.dll",
            "runtime/LICENSE.txt",
            "runtime/CREDITS.html",
            "runtime/locales/en-US.pak",
        ]
        .iter()
        .all(|&name| tree.contains_key(name))
    {
        return Err(TrustError::Package("incomplete workbench candidate".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_site_and_no_default_authority() {
        let spec = format!("{}:key:39187:39188:39189:39190", "f".repeat(64));
        let pin = Pin::parse(&spec).unwrap();
        assert!(pin.site("http://document.taomni.test:39187/1"));
        assert!(pin.site("https://127.0.0.1:39188/secure"));
        assert!(pin.site("https://127.0.0.1:39189/reject"));
        assert!(Pin::parse(&spec.replace("39190", "39188")).is_none());
        for bad in [
            "https://127.0.0.1:39190/",
            "https://127.0.0.1:39189@other.test/",
            "http://document.taomni.test:39187@other.test/",
            "http://document.taomni.test:39188/",
            "http://127.0.0.1:39187/",
            "https://document.taomni.test:39187/",
        ] {
            assert!(!pin.site(bad));
        }
        assert!(Pin::parse("short:key:80").is_none());
        assert!(SignatureVerifier::embedded().unwrap().workbench.is_none());
        assert!(expected("0.1.2").is_err());
        assert!(check(&expected("0.2.0").unwrap(), &Default::default()).is_err());
    }
}
