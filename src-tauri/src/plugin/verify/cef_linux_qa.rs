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

mod replacement;

const SLUG: &str = "tao-browser";
const PLATFORM: &str = "linux-x86_64";
const VERSION: &str = "0.0.1-qa.1";
const NEXT: &str = "0.0.2-qa.1";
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
    assert!(matches!(version, VERSION | NEXT));
    serde_json::from_value(json!({
        "id": "taomni-plugin-tao-browser", "slug": SLUG, "name": "Taomni CEF QA only",
        "version": version, "status": "provisional", "kind": "remote-client",
        "dataDir": "plugins/tao-browser", "coreApiVersion": "1", "platforms": [PLATFORM],
        "entry": {"host": HOST, "protocol": 1}, "snapshot": "file", "commands": [],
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
    let inventory = root.join(INVENTORY);
    assert_eq!(hashes[INVENTORY], expected_hash);
    assert!(inventory.metadata().unwrap().len() < 1024 * 1024);
    let data: Value = serde_json::from_slice(&fs::read(inventory).unwrap()).unwrap();
    assert_eq!(data["format"], "linux-cef-qa-v1");
    assert_eq!(data["platform"], PLATFORM);
    assert_eq!(data["api"], 15800);
    assert_eq!(data["apiHash"], "8897ebe542a667ae7611766e9f5be0d6d3d4d471");
    let files = data["files"].as_object().unwrap();
    assert_eq!(files.len(), 234);
    assert_eq!(hashes.len(), files.len() + 3);
    for name in [
        "LICENSE.txt",
        "CREDITS.html",
        "README.txt",
        "resources.pak",
        "icudtl.dat",
        "v8_context_snapshot.bin",
        "locales/en-US.pak",
        "locales/zh-CN.pak",
    ] {
        assert!(files.contains_key(name));
    }
    assert!(!files.contains_key("chrome-sandbox"));
    for (name, item) in files {
        let relative = format!("runtime/{name}");
        // The verifier already admitted the exact safe archive paths. Only
        // open a name present in that set, never an arbitrary JSON path.
        assert_eq!(
            hashes.get(&relative).unwrap(),
            item["sha256"].as_str().unwrap()
        );
        let path = root.join(&relative);
        let info = fs::symlink_metadata(&path).unwrap();
        require_file(&info).unwrap();
        assert_eq!(info.len(), item["bytes"].as_u64().unwrap());
        let executable = matches!(relative.as_str(), HOST | CLIENT);
        assert_eq!(info.mode() & 0o7777, if executable { 0o700 } else { 0o600 });
    }
    for name in IMAGES {
        let mut header = [0; 64];
        assert!(hashes.contains_key(name));
        File::open(root.join(name))
            .unwrap()
            .read_exact(&mut header)
            .unwrap();
        assert!(image_is_x64(&header), "unexpected image architecture");
    }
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
    let run = open_run(true);
    let package = package(&run, VERSION);
    let path = run.installer.stage_verified(&package).unwrap();
    let reopened = inspect_installed_with(&path, PLATFORM, &run.verifier).unwrap();
    assert_eq!(&reopened.manifest, package.manifest());
    assert_eq!(reopened.checksums, package.checksums);
    check_payload(&path, &reopened.checksums);
    let active = run.installer.activate(SLUG, VERSION).unwrap();
    assert_eq!(active.active_version.as_deref(), Some(VERSION));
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
    let run = open_run(false);
    let dir = run.installer.version_dir(SLUG, VERSION).unwrap();
    let manifest = verify_installed_with(&dir, PLATFORM, &run.verifier).unwrap();
    assert_eq!(manifest, expected(VERSION));
    let active = run.installer.active_pointer(SLUG).unwrap();
    assert_eq!(active.active_version.as_deref(), Some(VERSION));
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
    println!("TAOMNI_CEF_QA_REMOVED {VERSION}");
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
