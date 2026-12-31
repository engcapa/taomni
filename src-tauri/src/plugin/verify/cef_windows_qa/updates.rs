//! Full signed update controls for the isolated Windows CEF QA installer.
//! The production archive verifier checks the outer manifest, entries and ZIP.
//! The QA-only preflight additionally requires this candidate's exact runtime,
//! architecture and sufficient free space before handing it to stage_verified.
use super::*;
use crate::plugin::verify::{archive::TreeDigests, package::inspect_installed_with};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::ffi::OsStrExt;
use winapi::um::fileapi::GetDiskFreeSpaceExW;

const NEXT: &str = "0.0.2-qa.1";
const CLIENT: &str = "runtime/taomni_cef_qa.dll";

fn free_space(root: &Path) -> std::io::Result<u64> {
    let path: Vec<_> = root.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut available = std::mem::MaybeUninit::uninit();
    // SAFETY: path is NUL-terminated and the first output points to writable
    // storage. The two unused optional outputs are null.
    let result = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            available.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if result == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a successful call initialized the ULARGE_INTEGER byte count.
    Ok(unsafe { *available.assume_init().QuadPart() })
}

fn x64(path: &Path, dll: bool) -> std::io::Result<bool> {
    let mut file = File::open(path)?;
    let mut dos = [0_u8; 64];
    file.read_exact(&mut dos)?;
    let offset = u32::from_le_bytes(dos[60..].try_into().unwrap());
    if &dos[..2] != b"MZ" || offset < 64 || offset > 1024 * 1024 {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(offset.into()))?;
    let mut pe = [0_u8; 26];
    file.read_exact(&mut pe)?;
    let flags = u16::from_le_bytes(pe[22..24].try_into().unwrap());
    Ok(&pe[..6] == b"PE\0\0\x64\x86"
        && pe[24..26] == [0x0b, 0x02]
        && flags & 2 != 0
        && (flags & 0x2000 != 0) == dll)
}

fn check_update(
    package: &VerifiedPackage,
    baseline: &TreeDigests,
    proof_bytes: u64,
    available: u64,
) -> Result<(), &'static str> {
    let tree = package.directory();
    if !x64(&tree.join(ENTRY), false).unwrap_or(false) {
        return Err("bootstrap-machine");
    }
    if !package.checksums.contains_key(SUPERVISOR) {
        return Err("host-absent");
    }
    if !x64(&tree.join(SUPERVISOR), false).unwrap_or(false) {
        return Err("host-machine");
    }
    if !x64(&tree.join(CLIENT), true).unwrap_or(false) {
        return Err("client-machine");
    }
    // This QA update bumps the envelope only. The signed CEF distribution,
    // Authenticode images, CREDITS, licenses and inner receipt must be identical.
    if package.checksums.len() != baseline.len()
        || baseline.iter().any(|(name, digest)| {
            !matches!(name.as_str(), "SHA256SUMS" | "module.json")
                && package.checksums.get(name) != Some(digest)
        })
    {
        return Err("inner-digest");
    }
    if available < required_bytes(package, proof_bytes) {
        return Err("insufficient-space");
    }
    Ok(())
}

fn proof_bytes(root: &Path, name: &str) -> u64 {
    ["taomni-plugin", "minisig"]
        .into_iter()
        .map(|ext| {
            fs::metadata(root.join(format!("{name}.{ext}")))
                .unwrap()
                .len()
        })
        .sum()
}

// Logical file bytes for the immutable stage, retained proof and one runtime.
// Free-space accounting never replaces error handling on real writes.
fn required_bytes(package: &VerifiedPackage, proof_bytes: u64) -> u64 {
    package.checksums.keys().fold(proof_bytes, |total, name| {
        let bytes = fs::metadata(package.directory().join(name)).unwrap().len();
        total + bytes * if name.starts_with("runtime/") { 2 } else { 1 }
    })
}

fn prepare(
    root: &Path,
    name: &str,
    verifier: &SignatureVerifier,
) -> (String, Result<VerifiedPackage, TrustError>) {
    let archive = root.join(format!("{name}.taomni-plugin"));
    let signature = root.join(format!("{name}.minisig"));
    for path in [&archive, &signature] {
        require_file(&fs::symlink_metadata(path).unwrap()).unwrap();
    }
    assert!(
        signature.metadata().unwrap().len() <= super::super::signature::MAX_SIGNATURE_BYTES as u64
    );
    let detached = fs::read_to_string(signature).unwrap();
    let digest = super::super::archive::hash_file(&mut File::open(&archive).unwrap()).unwrap();
    let result = VerifiedPackage::prepare(&archive, &detached, host_platform(), verifier, None);
    if let Ok(package) = &result {
        assert_eq!(package.archive_sha256(), digest);
    }
    (digest, result)
}

#[test]
#[ignore = "requires the Windows signed CEF update runner and isolated installed control"]
fn verify_signed_upgrades() {
    assert_eq!(host_platform(), "windows-x86_64");
    let root = run_root();
    let profile = root.join("com.taomni.app.qa");
    require_directory(&profile).unwrap();
    let verifier = SignatureVerifier::test_key(&std::env::var("TAOMNI_CEF_QA_PUBLIC").unwrap());
    let installer = ModuleInstaller::new(profile.join("plugins"));
    let old = installer.version_dir(SLUG, VERSION).unwrap();
    let new = installer.version_dir(SLUG, NEXT).unwrap();
    let base = inspect_installed_with(&old, host_platform(), &verifier).unwrap();
    expect_test_identity(&base.manifest);
    let mut manifest = base.manifest.clone();
    manifest.version = NEXT.to_owned();
    let original = installer.active_pointer(SLUG).unwrap();
    assert_eq!(original.active_version.as_deref(), Some(VERSION));
    assert!(original.previous_version.is_none());
    let pointer = installer.root().join(SLUG).join("active.json");
    let before = fs::read(&pointer).unwrap();
    let unchanged = || {
        assert_eq!(fs::read(&pointer).unwrap(), before);
        assert_eq!(installer.active_pointer(SLUG).unwrap(), original);
        let versions = fs::read_dir(old.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(versions, [old.clone()]);
        assert!(!new.exists());
    };
    unchanged();
    println!("TAOMNI_CEF_QA_BASE {VERSION}");
    for (variant, message, reason) in [
        (
            "missing",
            "module entry is absent from the signed file tree",
            "entry-absent",
        ),
        (
            "linked",
            "archive links and special files are forbidden",
            "archive-link",
        ),
        (
            "digest",
            "SHA256SUMS does not match the exact package contents",
            "outer-digest",
        ),
    ] {
        let (digest, result) = prepare(&root, variant, &verifier);
        match result.unwrap_err() {
            TrustError::Package(actual) => assert_eq!(actual, message),
            unexpected => panic!("unexpected {variant} rejection: {unexpected}"),
        }
        unchanged();
        println!("TAOMNI_CEF_QA_REFUSED {variant} {digest} {reason}");
    }
    for (variant, reason) in [
        ("client-bytes", "inner-digest"),
        ("missing-host", "host-absent"),
        ("bootstrap-arm64", "bootstrap-machine"),
        ("host-arm64", "host-machine"),
        ("client-arm64", "client-machine"),
    ] {
        let (digest, result) = prepare(&root, variant, &verifier);
        let package = result.unwrap();
        assert_eq!(package.manifest(), &manifest);
        assert_eq!(
            check_update(
                &package,
                &base.checksums,
                proof_bytes(&root, variant),
                free_space(&old).unwrap()
            ),
            Err(reason)
        );
        unchanged();
        println!("TAOMNI_CEF_QA_REFUSED {variant} {digest} {reason}");
    }

    // Restrict the available budget without creating a disk-filling file.
    let (digest, result) = prepare(&root, "clean", &verifier);
    let package = result.unwrap();
    assert_eq!(package.manifest(), &manifest);
    let proof = proof_bytes(&root, "clean");
    let minimum = required_bytes(&package, proof);
    let quota = free_space(&old).unwrap().min(minimum - 1);
    assert_eq!(
        check_update(&package, &base.checksums, proof, quota),
        Err("insufficient-space")
    );
    unchanged();
    println!("TAOMNI_CEF_QA_REFUSED space {digest} insufficient-space");
    println!("TAOMNI_CEF_QA_BYTES {minimum} {quota}");
    check_update(&package, &base.checksums, proof, free_space(&old).unwrap()).unwrap();
    assert_eq!(installer.stage_verified(&package).unwrap(), new);
    assert_eq!(fs::read(&pointer).unwrap(), before);
    let installed = verify_installed_with(&new, host_platform(), &verifier).unwrap();
    assert_eq!(installed, manifest);
    let upgraded = installer.activate(SLUG, NEXT).unwrap();
    assert_eq!(upgraded.active_version.as_deref(), Some(NEXT));
    assert_eq!(upgraded.previous_version.as_deref(), Some(VERSION));
    assert_eq!(installer.active_pointer(SLUG).unwrap(), upgraded);
    let rolled_back = installer.rollback(SLUG).unwrap();
    assert_eq!(rolled_back.active_version.as_deref(), Some(VERSION));
    assert_eq!(rolled_back.previous_version.as_deref(), Some(NEXT));
    assert_eq!(installer.active_pointer(SLUG).unwrap(), rolled_back);
    let restored = verify_installed_with(&old, host_platform(), &verifier).unwrap();
    assert_eq!(restored, base.manifest);
    installer.restore_pointer(SLUG, &original).unwrap();
    assert_eq!(fs::read(&pointer).unwrap(), before);
    println!("TAOMNI_CEF_QA_ROLLED_BACK {digest}");
}

#[test]
fn qa_pe_admission_checks_machine_role_and_optional_header() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("control.bin");
    let mut bytes = vec![0; 128 + 26];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60..64].copy_from_slice(&128_u32.to_le_bytes());
    bytes[128..134].copy_from_slice(b"PE\0\0\x64\x86");
    bytes[150..154].copy_from_slice(&[2, 0x20, 0x0b, 2]);
    fs::write(&image, &bytes).unwrap();
    assert!(x64(&image, true).unwrap());
    assert!(!x64(&image, false).unwrap());
    bytes[151] = 0;
    fs::write(&image, &bytes).unwrap();
    assert!(x64(&image, false).unwrap());
    assert!(!x64(&image, true).unwrap());
    for (index, value) in [(0, 0), (60, 32), (128, 0), (132, 0xaa), (150, 0), (153, 1)] {
        let mut bad = bytes.clone();
        bad[index] = value;
        fs::write(&image, bad).unwrap();
        assert!(!x64(&image, false).unwrap());
    }
    fs::write(&image, &bytes[..129]).unwrap();
    assert!(x64(&image, false).is_err());
}
