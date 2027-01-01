//! Explicit, local test binary only. The QA desktop itself has no installer
//! RPC for this key. The operator builds, signs and stages an exact payload
//! before starting the release workbench in a separate empty profile.
use super::*;
use crate::plugin::{
    host::{HostProcess, HostProfileConfig},
    install::{ModuleInstaller, UninstalledModule},
    verify::{VerifiedPackage, package::verify_installed_with, validate_candidate_version},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    path::PathBuf,
    time::{Duration, Instant},
};
use taomni_profile_locks::{PluginSlug, ProfileRoot};

const SLUG: &str = "tao-browser";

fn root() -> PathBuf {
    let base = PathBuf::from(std::env::var_os("TAOMNI_CEF_COMPAT_STAGE").unwrap())
        .canonicalize()
        .unwrap();
    let name = base
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("bv3-")
        .unwrap();
    assert!(name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit()));
    let local = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("qa-ui-auto-report/_local");
    let allowed = std::env::temp_dir().canonicalize().unwrap();
    assert!(base.starts_with(allowed) || local.canonicalize().is_ok_and(|p| base.starts_with(p)));
    assert!(!base.join(crate::QA_APP_ID).exists());
    base
}

struct Package {
    verified: VerifiedPackage,
    key: SignatureVerifier,
    version: String,
}

impl Package {
    fn read(base: &Path, name: &str, version: &str) -> Self {
        let folder = base.join(name);
        let raw = fs::read_to_string(folder.join("pin")).unwrap();
        let pin = Pin::parse(raw.trim()).unwrap();
        assert_eq!(pin.version, version);
        let digest = pin.digest.clone();
        let verifier = pin.key().unwrap();
        let path = folder.join("browser.taomni-plugin");
        let signature = fs::read_to_string(folder.join("browser.minisig")).unwrap();
        assert!(
            SignatureVerifier::release_key()
                .unwrap()
                .verify_file(&mut File::open(&path).unwrap(), &signature)
                .is_err()
        );
        let package =
            VerifiedPackage::prepare(&path, &signature, host_platform(), &verifier, None).unwrap();
        assert_eq!(package.archive_sha256(), digest);
        assert_eq!(package.manifest().version, version);
        assert_eq!(package.manifest().commands, declaration().unwrap().commands);
        assert_eq!(
            package.manifest().permissions,
            ["fs.dataDir".to_owned(), "network.egress".to_owned()].into()
        );
        assert_eq!(
            package.manifest().backup_paths,
            ["plugins/tao-browser/data/preferences.json"]
        );
        Self {
            verified: package,
            key: verifier,
            version: version.into(),
        }
    }

    fn verify(&self, installer: &ModuleInstaller, previous: Option<&str>) -> PathBuf {
        let pointer = installer.active_pointer(SLUG).unwrap();
        assert_eq!(
            pointer.active_version.as_deref(),
            Some(self.version.as_str())
        );
        assert_eq!(pointer.previous_version.as_deref(), previous);
        let active = installer.version_dir(SLUG, &self.version).unwrap();
        let manifest = verify_installed_with(&active, host_platform(), &self.key).unwrap();
        assert_eq!(manifest, *self.verified.manifest());
        active
    }

    fn state(
        &self,
        installer: &ModuleInstaller,
        profile: &ProfileRoot,
        previous: Option<&str>,
        saved: Option<&Value>,
    ) -> Value {
        let active = self.verify(installer, previous);
        let config = HostProfileConfig::new(
            profile.clone(),
            PluginSlug::parse(SLUG).unwrap(),
            crate::runtime::generation::current(profile.path()).unwrap(),
        );
        let manifest = self.verified.manifest();
        let mut host = HostProcess::start_profiled(
            config,
            &manifest.id,
            &manifest.version,
            &active.join(manifest.entry.host.as_ref().unwrap()),
            &active,
            &manifest.commands.iter().cloned().collect::<Vec<_>>(),
            &manifest.permissions.iter().cloned().collect::<Vec<_>>(),
            Default::default(),
            None,
        )
        .unwrap();
        let mut state = host.invoke("browser/state", Some(json!({}))).unwrap();
        assert_eq!(state["version"], self.version);
        assert_eq!(state["engine"], "ready");
        let id = state["settings"]["profile"]["defaultId"].as_str().unwrap();
        assert_eq!(
            state["networkStatus"]["identities"][id]["actualSandbox"],
            "notRunning"
        );
        assert_eq!(state["networkStatus"]["sandboxPreference"], "always");
        assert!(
            state["networkStatus"]["diagnostics"]["windows"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        if let Some(previous) = saved {
            assert_eq!(previous, &state["settings"]);
        } else {
            let change = json!({"identityId":id,"hostInstance":state["hostInstance"],
                "revision":state["revision"],"edit":{"action":"create","name":"Upgrade QA"}});
            state = host.invoke("browser/edit", Some(change)).unwrap();
            assert_eq!(
                state["settings"]["profile"]["identities"]
                    .as_array()
                    .unwrap()
                    .len(),
                2
            );
        }
        host.stop_confirmed(Instant::now() + Duration::from_secs(8))
            .unwrap();
        state["settings"].take()
    }
}

#[test]
#[ignore = "requires one freshly signed platform-specific CEF archive"]
fn install_signed_engine() {
    let base = root();
    let package = Package::read(&base, "current", &declaration().unwrap().version);
    let profile = base.join("installed").join(crate::QA_APP_ID);
    assert!(profile.symlink_metadata().is_err());
    fs::create_dir_all(&profile).unwrap();
    let installer = ModuleInstaller::new(profile.join("plugins"));
    let directory = installer.stage_verified(&package.verified).unwrap();
    let original = installer.activate(SLUG, &package.version).unwrap();
    assert_eq!(package.verify(&installer, None), directory);
    let index = directory.join("cef-index.json");
    let data = fs::read(&index).unwrap();
    fs::write(&index, b"{}").unwrap();
    assert!(verify_installed_with(&directory, host_platform(), &package.key).is_err());
    assert_eq!(installer.active_pointer(SLUG).unwrap(), original);
    fs::write(index, data).unwrap();
    package.verify(&installer, None);
    assert!(!installer.root().join("tao-browser/data").exists());
    println!(
        "TAOMNI_COMPAT_INSTALLED {} {} {}",
        host_platform(),
        package.version,
        package.verified.archive_sha256()
    );
}

#[test]
#[ignore = "requires two independently built isolated signed hosts"]
fn verify_upgrade_and_retained_uninstall() {
    let base = root();
    let a = Package::read(&base, "current", &declaration().unwrap().version);
    let b = Package::read(&base, "upgrade", "0.2.1");
    let host = a.verified.manifest().entry.host.as_ref().unwrap();
    assert_ne!(a.verified.checksums[host], b.verified.checksums[host]);
    assert_ne!(a.verified.archive_sha256(), b.verified.archive_sha256());
    let temp = tempfile::tempdir_in(&base).unwrap();
    let profile = ProfileRoot::prepare(&temp.path().join(crate::QA_APP_ID)).unwrap();
    let installer = ModuleInstaller::new(profile.path().join("plugins"));
    let original = installer.stage_verified(&a.verified).unwrap();
    installer.activate(SLUG, &a.version).unwrap();
    let state = a.state(&installer, &profile, None, None);
    let owner = installer.root().join(SLUG);
    let prefs = owner.join("data/preferences.json");
    let saved = fs::read(&prefs).unwrap();
    assert!(!saved.is_empty());
    validate_candidate_version(Some(&a.version), &b.version, false).unwrap();
    let second = installer.stage_verified(&b.verified).unwrap();
    assert!(verify_installed_with(&second, host_platform(), &a.key).is_err());
    let upgraded = installer.activate(SLUG, &b.version).unwrap();
    b.state(&installer, &profile, Some(&a.version), Some(&state));
    assert_eq!(fs::read(&prefs).unwrap(), saved);
    assert!(validate_candidate_version(Some(&b.version), &a.version, false).is_err());
    assert_eq!(installer.active_pointer(SLUG).unwrap(), upgraded);
    let target = original.join("cef-index.json");
    let data = fs::read(&target).unwrap();
    fs::write(&target, b"tampered").unwrap();
    assert!(verify_installed_with(&original, host_platform(), &a.key).is_err());
    assert_eq!(installer.active_pointer(SLUG).unwrap(), upgraded);
    fs::write(&target, data).unwrap();
    assert_eq!(upgraded.rollback_version(SLUG).unwrap(), a.version);
    validate_candidate_version(Some(&b.version), &a.version, true).unwrap();
    let manifest = verify_installed_with(&original, host_platform(), &a.key).unwrap();
    assert_eq!(&manifest, a.verified.manifest());
    installer.rollback(SLUG).unwrap();
    a.state(&installer, &profile, Some(&b.version), Some(&state));
    assert_eq!(fs::read(&prefs).unwrap(), saved);
    installer
        .mark_uninstalled(
            SLUG,
            UninstalledModule {
                name: manifest.name,
                description: manifest.description,
                kind: manifest.kind,
                status: manifest.status,
            },
        )
        .unwrap();
    installer.remove_code_trees(SLUG).unwrap();
    assert!(installer.active_pointer(SLUG).unwrap().was_uninstalled());
    assert!(!owner.join("versions").exists() && !owner.join("runtime").exists());
    assert_eq!(fs::read(&prefs).unwrap(), saved);
    println!(
        "TAOMNI_COMPAT_RESTORED {} {} {}",
        host_platform(),
        a.verified.archive_sha256(),
        b.verified.archive_sha256()
    );
    temp.close().unwrap();
}
