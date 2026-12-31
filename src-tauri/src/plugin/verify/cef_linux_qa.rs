//! Opt-in Linux x86-64 QA only. Use the shipping ZIP, signature and lifecycle
//! code in an owner-only temporary profile. This bridge never starts an image.

use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::archive::TreeDigests;
use super::package::{inspect_installed_with, verify_installed_with};
use super::signature::{MAX_SIGNATURE_BYTES, SignatureVerifier};
use super::{TrustError, VerifiedPackage, host_platform};
use crate::plugin::ModuleManifest;
use crate::plugin::data_contract::{require_directory, require_file};
use crate::plugin::install::{ModuleInstaller, UninstalledModule};

mod admission;
mod faults;
mod replacement;

const SLUG: &str = "tao-browser";
const PLATFORM: &str = "linux-x86_64";
const VERSION: &str = "0.0.1-qa.1";
const NEXT: &str = "0.0.2-qa.1";
const SDK: &str = "0.0.3-qa.1";
const WINDOWLESS: &str = "0.0.4-qa.1";
const CPU_VIEW: &str = "0.0.5-qa.1";
const HOST: &str = "runtime/taomni_cef_host_qa";
const CLIENT: &str = "runtime/taomni_cef_qa";
const INVENTORY: &str = "qa-inventory.json";
const IMAGES: [&str; 5] = [
    HOST,
    CLIENT,
    "runtime/libcef.so",
    "runtime/libvulkan.so.1",
    "runtime/libvk_swiftshader.so",
];

struct Run {
    root: PathBuf,
    verifier: SignatureVerifier,
    installer: ModuleInstaller,
}

fn private_root(path: &Path) {
    require_directory(path).unwrap();
    assert_eq!(fs::canonicalize(path).unwrap(), path);
    let info = fs::metadata(path).unwrap();
    assert_ne!(info.uid(), 0);
    assert_eq!(info.uid(), fs::metadata("/proc/self").unwrap().uid());
    assert_eq!(info.mode() & 0o7777, 0o700);
}

fn open_run(create: bool) -> Run {
    assert_eq!(host_platform(), PLATFORM);
    let nonce = std::env::var("TAOMNI_CEF_QA_RUN").expect("use the isolated Linux QA runner");
    assert!(nonce.len() == 32 && nonce.bytes().all(|c| c.is_ascii_hexdigit()));
    let root = Path::new("/tmp").join(format!("taomni-cef-qa-{nonce}"));
    private_root(&root);
    let profile = root.join("com.taomni.app.qa");
    if create {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&profile).unwrap();
    }
    private_root(&profile);
    let key = std::env::var("TAOMNI_CEF_QA_PUBLIC").unwrap();
    Run {
        root,
        verifier: SignatureVerifier::test_key(&key),
        installer: ModuleInstaller::new(profile.join("plugins")),
    }
}

fn expected(version: &str) -> ModuleManifest {
    let commands = match version {
        VERSION | NEXT => json!([]),
        SDK | WINDOWLESS | CPU_VIEW => json!(["cefqa/open", "cefqa/close"]),
        _ => panic!("unexpected test package"),
    };
    serde_json::from_value(json!({
        "id": "taomni-plugin-tao-browser", "slug": SLUG, "name": "Taomni CEF QA only",
        "version": version, "status": "provisional", "kind": "remote-client",
        "dataDir": "plugins/tao-browser", "coreApiVersion": "1", "platforms": [PLATFORM],
        "entry": {"host": HOST, "protocol": 1}, "snapshot": "file", "commands": commands,
        "tabs": [], "permissions": [], "legacyTables": [], "backupPaths": [], "vaultFixedKeys": []
    }))
    .unwrap()
}

fn image_is_x64(header: &[u8]) -> bool {
    header.len() >= 64
        && &header[..7] == b"\x7fELF\x02\x01\x01"
        && &header[16..24] == b"\x03\0\x3e\0\x01\0\0\0"
}

fn check_payload(root: &Path, hashes: &TreeDigests) {
    let expected_hash = std::env::var("TAOMNI_CEF_QA_INVENTORY").unwrap();
    check_inventory(root, hashes, &expected_hash);
}

fn check_inventory(root: &Path, hashes: &TreeDigests, expected_hash: &str) {
    admission::check(root, hashes, expected_hash).expect("unadmitted Linux QA runtime");
}

fn check_retained(run: &Run) {
    let path = run.installer.root().join(SLUG).join("data/sentinel");
    require_file(&fs::symlink_metadata(&path).unwrap()).unwrap();
    assert_eq!(fs::read(path).unwrap(), b"keep");
}

fn package(run: &Run, version: &str) -> VerifiedPackage {
    let (base, env) = match version {
        VERSION => ("test", "TAOMNI_CEF_QA_SHA256"),
        NEXT => ("next", "TAOMNI_CEF_QA_NEXT_SHA256"),
        SDK => ("sdk", "TAOMNI_CEF_QA_SDK_SHA256"),
        WINDOWLESS => ("windowless", "TAOMNI_CEF_QA_SDK_SHA256"),
        CPU_VIEW => ("cpu-view", "TAOMNI_CEF_QA_SDK_SHA256"),
        _ => unreachable!(),
    };
    let archive = run.root.join(format!("{base}.taomni-plugin"));
    let signature = run.root.join(format!("{base}.minisig"));
    for path in [&archive, &signature] {
        require_file(&fs::symlink_metadata(path).unwrap()).unwrap();
    }
    assert!(signature.metadata().unwrap().len() <= MAX_SIGNATURE_BYTES as u64);
    let detached = fs::read_to_string(signature).unwrap();
    let release = SignatureVerifier::release_key().unwrap();
    assert!(matches!(
        release.verify_file(&mut File::open(&archive).unwrap(), &detached),
        Err(TrustError::Signature(_))
    ));
    let package =
        VerifiedPackage::prepare(&archive, &detached, PLATFORM, &run.verifier, None).unwrap();
    assert_eq!(package.archive_sha256(), std::env::var(env).unwrap());
    assert_eq!(package.manifest(), &expected(version));
    check_payload(package.directory(), &package.checksums);
    package
}

#[test]
#[ignore = "requires an ephemeral Linux CEF package and an empty QA profile"]
fn install_signed_candidate() {
    install_initial(VERSION)
}

#[test]
#[ignore = "requires the separate signed, two-command, Linux SDK comparison"]
fn install_sdk_candidate() {
    install_initial(sdk_version())
}

fn sdk_version() -> &'static str {
    match std::env::var("TAOMNI_CEF_QA_SDK_VERSION").unwrap().as_str() {
        SDK => SDK,
        WINDOWLESS => WINDOWLESS,
        CPU_VIEW => CPU_VIEW,
        _ => panic!("unexpected SDK comparison"),
    }
}

fn install_initial(version: &str) {
    let run = open_run(true);
    let package = package(&run, version);
    let path = run.installer.stage_verified(&package).unwrap();
    let reopened = inspect_installed_with(&path, PLATFORM, &run.verifier).unwrap();
    assert_eq!(&reopened.manifest, package.manifest());
    assert_eq!(reopened.checksums, package.checksums);
    check_payload(&path, &reopened.checksums);
    let active = run.installer.activate(SLUG, version).unwrap();
    assert_eq!(active.active_version.as_deref(), Some(version));
    assert_eq!(active.previous_version, None);
    assert_eq!(run.installer.active_pointer(SLUG).unwrap(), active);
    let retained = run.installer.root().join(SLUG).join("data");
    fs::create_dir(&retained).unwrap();
    fs::write(retained.join("sentinel"), b"keep").unwrap();
    check_retained(&run);
    println!("TAOMNI_CEF_QA_ACTIVATED {}", package.archive_sha256());
}

#[test]
#[ignore = "requires the same isolated Linux CEF installation and a second signed QA package"]
fn verify_signed_update() {
    let run = open_run(false);
    let old = run.installer.version_dir(SLUG, VERSION).unwrap();
    let new = run.installer.version_dir(SLUG, NEXT).unwrap();
    let active = run.installer.active_pointer(SLUG).unwrap();
    assert_eq!(active.active_version.as_deref(), Some(VERSION));
    let installed = inspect_installed_with(&old, PLATFORM, &run.verifier).unwrap();
    assert_eq!(installed.manifest, expected(VERSION));
    let next = package(&run, NEXT);
    assert_eq!(next.checksums.len(), installed.checksums.len());
    for (name, digest) in installed.checksums {
        if !matches!(name.as_str(), "SHA256SUMS" | "module.json") {
            assert_eq!(next.checksums[&name], digest);
        }
    }
    // Exercise the actual staging checks on the disposable verified payload.
    // Faults must leave both the current version and the active pointer intact.
    let entry = next.directory().join(HOST);
    let saved = fs::read(&entry).unwrap();
    for fault in ["missing", "changed", "link"] {
        fs::remove_file(&entry).unwrap();
        match fault {
            "changed" => fs::write(&entry, b"altered").unwrap(),
            "link" => std::os::unix::fs::symlink(old.join(HOST), &entry).unwrap(),
            _ => {}
        }
        assert!(run.installer.stage_verified(&next).is_err());
        assert_eq!(run.installer.active_pointer(SLUG).unwrap(), active);
        assert!(!new.exists());
        if fault != "missing" {
            fs::remove_file(&entry).unwrap();
        }
        use std::os::unix::fs::PermissionsExt;
        fs::write(&entry, &saved).unwrap();
        fs::set_permissions(&entry, fs::Permissions::from_mode(0o700)).unwrap();
        println!("TAOMNI_CEF_QA_REFUSED {fault}");
    }
    assert_eq!(run.installer.stage_verified(&next).unwrap(), new);
    assert_eq!(run.installer.active_pointer(SLUG).unwrap(), active);
    let reopened = inspect_installed_with(&new, PLATFORM, &run.verifier).unwrap();
    assert_eq!(reopened.manifest, expected(NEXT));
    check_payload(&new, &reopened.checksums);
    let upgraded = run.installer.activate(SLUG, NEXT).unwrap();
    assert_eq!(upgraded.active_version.as_deref(), Some(NEXT));
    assert_eq!(upgraded.previous_version.as_deref(), Some(VERSION));
    check_retained(&run);
    let back = run.installer.rollback(SLUG).unwrap();
    check_retained(&run);
    assert_eq!(back.active_version.as_deref(), Some(VERSION));
    assert_eq!(back.previous_version.as_deref(), Some(NEXT));
    assert_eq!(run.installer.active_pointer(SLUG).unwrap(), back);
    let restored = verify_installed_with(&old, PLATFORM, &run.verifier).unwrap();
    assert_eq!(restored, installed.manifest);
    println!("TAOMNI_CEF_QA_ROLLED_BACK {}", next.archive_sha256());
}

#[test]
#[ignore = "requires an installed, stopped Linux CEF QA candidate"]
fn uninstall_signed_candidate() {
    remove_installed(VERSION)
}

#[test]
#[ignore = "requires the separate signed, two-command, Linux SDK comparison"]
fn uninstall_sdk_candidate() {
    remove_installed(sdk_version())
}

fn remove_installed(version: &str) {
    let run = open_run(false);
    let dir = run.installer.version_dir(SLUG, version).unwrap();
    let manifest = verify_installed_with(&dir, PLATFORM, &run.verifier).unwrap();
    assert_eq!(manifest, expected(version));
    let active = run.installer.active_pointer(SLUG).unwrap();
    assert_eq!(active.active_version.as_deref(), Some(version));
    let owner = run.installer.root().join(SLUG);
    let retained = owner.join("data");
    check_retained(&run);
    run.installer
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
    run.installer.remove_code_trees(SLUG).unwrap();
    assert!(
        run.installer
            .active_pointer(SLUG)
            .unwrap()
            .was_uninstalled()
    );
    assert!(!owner.join("versions").exists() && !owner.join("runtime").exists());
    assert_eq!(fs::read(retained.join("sentinel")).unwrap(), b"keep");
    println!("TAOMNI_CEF_QA_REMOVED {version}");
}

#[test]
fn linux_qa_requires_a_shared_x86_64_image() {
    let mut header = [0; 64];
    header[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    header[16..24].copy_from_slice(b"\x03\0\x3e\0\x01\0\0\0");
    assert!(image_is_x64(&header));
    assert!(!image_is_x64(&header[..63]));
    for i in [0, 4, 5, 6, 16, 18, 20] {
        let mut broken = header;
        broken[i] ^= 1;
        assert!(!image_is_x64(&broken));
    }
}
