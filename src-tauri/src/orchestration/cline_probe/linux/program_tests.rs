use super::{
    super::tests::{image, install, private_dir},
    *,
};
use std::fs;

#[test]
fn r1196_cline_pin_is_independent_of_pty_and_has_no_extra_args_or_secrets() {
    let valid = json!({"package":PACKAGE,"version":RELEASE,"sha256":"d".repeat(64),
        "agentName":"cline","executable":"/opt/team/cline"});
    assert!(Pin::parse(&valid.to_string()).is_ok());
    for (key, value) in [
        ("package", json!("cline")),
        ("version", json!("latest")),
        ("version", json!("3.0.64")),
        ("agentName", json!("Gemini")),
        ("agentName", json!("cline\n")),
        ("sha256", json!("0".repeat(64))),
        ("sha256", json!("A".repeat(64))),
        ("sha256", json!("d".repeat(63))),
        ("executable", json!("cline")),
        ("executable", json!("//opt/team/cline")),
        ("executable", json!("/opt/./cline")),
        ("executable", json!("/proc/1/cline")),
        ("executable", json!("/opt/cline/../cline")),
        ("executable", json!("/tmp/.cline")),
        ("executable", json!("/opt/cline/")),
        ("args", json!(["--yolo"])),
        ("proxy", json!(null)),
        ("pty", json!(true)),
    ] {
        let mut bad = valid.clone();
        bad[key] = value;
        assert!(Pin::parse(&bad.to_string()).is_err(), "{key}");
    }
    let duplicate = format!(r#"{{"version":"3.0.65",{}"#, &valid.to_string()[1..]);
    assert!(Pin::parse(&duplicate).is_err());
    assert!(Pin::parse(&" ".repeat(4097)).is_err());
}

#[test]
fn r1196_cline_review_rejects_wrappers_foreign_images_and_invalid_program_headers() {
    let mut header: [u8; 64] = image()[..64].try_into().unwrap();
    assert!(native_header(&header, 120));
    assert!(!native_header(&header, 119));
    for offset in [0, 4, 5, 6, 16, 18, 20, 32, 52, 54, 56] {
        let mut bad = header;
        bad[offset] = 0;
        assert!(!native_header(&bad, 120), "{offset}");
    }
    header[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(!native_header(&header, 120));
    let image_dir = private_dir();
    let profile = private_dir();
    let mut bytes = [b' '; 120];
    let shim = b"#!/usr/bin/env node\n";
    bytes[..shim.len()].copy_from_slice(shim);
    let pin = Pin::parse(&install(image_dir.path(), &bytes).to_string()).unwrap();
    assert!(Program::inspect(pin, profile.path(), &|| true).is_err());
}

#[test]
fn r1196_cline_same_bytes_in_a_replacement_do_not_inherit_the_review() {
    let image_dir = private_dir();
    let profile = private_dir();
    let pin = Pin::parse(&install(image_dir.path(), &image()).to_string()).unwrap();
    let target = Program::inspect(pin.clone(), profile.path(), &|| true).unwrap();
    assert!(same_program(pin.path(), &target.metadata).is_ok());
    fs::rename(pin.path(), image_dir.path().join("old")).unwrap();
    install(image_dir.path(), &image());
    assert!(same_program(pin.path(), &target.metadata).is_err());
    let new = Program::inspect(pin.clone(), profile.path(), &|| true).unwrap();
    assert_ne!(target.reference, new.reference);
    assert_eq!(target.pin.sha256, new.pin.sha256);
    assert!(
        !new.summary("r", Duration::from_secs(1))
            .to_string()
            .contains(&pin.executable)
    );
}

#[test]
fn r1196_cline_invalid_digest_profile_scope_and_interrupted_read_never_issue_evidence() {
    let image_dir = private_dir();
    let profile = private_dir();
    let pin = Pin::parse(&install(image_dir.path(), &image()).to_string()).unwrap();
    let mut bad = pin.clone();
    bad.sha256 = "a".repeat(64);
    assert!(Program::inspect(bad, profile.path(), &|| true).is_err());
    assert!(Program::inspect(pin.clone(), image_dir.path(), &|| true).is_err());
    let current = std::cell::Cell::new(true);
    assert!(Program::inspect(pin, profile.path(), &|| current.replace(false)).is_err());
}
