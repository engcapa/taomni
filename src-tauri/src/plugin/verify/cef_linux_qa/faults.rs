//! Exercise a signed but inadmissible update before it can reach staging.
//! This entry is available only in the isolated Linux QA test image.

use super::*;

fn reason(
    prepared: Result<VerifiedPackage, TrustError>,
    sha: &str,
    inventory: &str,
) -> &'static str {
    let next = match prepared {
        Err(TrustError::Package(msg)) => {
            return match msg.as_str() {
                "module entry is absent from the signed file tree" => "missing-entry",
                "archive links and special files are forbidden" => "archive-link",
                "archive SHA-256 does not match its signed metadata" => "outer-digest",
                _ => panic!("unexpected ZIP refusal: {msg}"),
            };
        }
        Err(_) => panic!("expected a correctly signed QA package"),
        Ok(package) => package,
    };
    assert_eq!(next.archive_sha256(), sha);
    assert_eq!(next.manifest(), &expected(NEXT));
    admission::check(next.directory(), &next.checksums, inventory)
        .expect_err("malformed Linux QA package accepted")
}

#[test]
#[ignore = "requires a signed fault, an installed Linux QA runtime and an unchanged pointer"]
fn reject_signed_update() {
    let run = open_run(false);
    let active = run.installer.active_pointer(SLUG).unwrap();
    assert_eq!(active.active_version.as_deref(), Some(VERSION));
    assert_eq!(active.previous_version, None);
    check_retained(&run);
    let dest = run.installer.version_dir(SLUG, NEXT).unwrap();
    assert!(!dest.try_exists().unwrap());
    let archive = run.root.join("fault.taomni-plugin");
    let signature = run.root.join("fault.minisig");
    for path in [&archive, &signature] {
        require_file(&fs::symlink_metadata(path).unwrap()).unwrap();
    }
    assert!(signature.metadata().unwrap().len() <= MAX_SIGNATURE_BYTES as u64);
    let detached = fs::read_to_string(signature).unwrap();
    let fault_sha = std::env::var("TAOMNI_CEF_QA_FAULT_SHA256").unwrap();
    let expected_inventory = std::env::var("TAOMNI_CEF_QA_INVENTORY").unwrap();
    // Bind the refusal to the exact reviewed bytes even on early ZIP errors.
    assert_eq!(
        super::super::archive::hash_file(&mut File::open(&archive).unwrap()).unwrap(),
        fault_sha
    );
    let mut input = File::open(&archive).unwrap();
    assert!(matches!(
        SignatureVerifier::release_key()
            .unwrap()
            .verify_file(&mut input, &detached),
        Err(TrustError::Signature(_))
    ));
    let result = VerifiedPackage::prepare(&archive, &detached, PLATFORM, &run.verifier, None);
    let refused = reason(result, &fault_sha, &expected_inventory);
    assert_eq!(refused, std::env::var("TAOMNI_CEF_QA_REFUSAL").unwrap());
    assert_eq!(run.installer.active_pointer(SLUG).unwrap(), active);
    assert!(!dest.try_exists().unwrap());
    let old = run.installer.version_dir(SLUG, VERSION).unwrap();
    let previous = inspect_installed_with(&old, PLATFORM, &run.verifier).unwrap();
    assert_eq!(previous.manifest, expected(VERSION));
    check_inventory(&old, &previous.checksums, &expected_inventory);
    check_retained(&run);
    println!("TAOMNI_CEF_QA_UPDATE_DENIED {refused} {fault_sha}");
}
