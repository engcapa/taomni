//! Model verification exercises only tiny synthetic inputs.
use super::*;
use std::{cell::Cell, fs, io::Write};

fn example() -> taomni_asr_models::Model {
    taomni_asr_models::Model {
        id: "whisper-base",
        filename: "sample.bin",
        bytes: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    }
}

fn stage(path: &Path, body: &[u8]) {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    file.write_all(body).unwrap();
    file.persist_noclobber(path).unwrap();
}

#[test]
fn r706_diagnostics_distinguish_a_missing_input_from_wrong_bytes_and_do_not_issue_an_audio_grant() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let profile = root.join("profile");
    let cache = root.join("weights");
    fs::create_dir(&profile).unwrap();
    fs::create_dir(&cache).unwrap();
    let path = cache.join("sample.bin");
    let check = || verify_weight(&profile, &path, &example(), &|| true).map(drop);
    assert_eq!(check(), Err(Issue::Access));
    for data in [b"a".as_slice(), b"axy", b"abcd", b""] {
        stage(&path, data);
        assert_eq!(check(), Err(Issue::Mismatch));
        fs::remove_file(&path).unwrap();
    }
    stage(&path, b"abc");
    assert_eq!(check(), Ok(()));
    let internal = profile.join("sample.bin");
    stage(&internal, b"abc");
    assert!(verify_weight(&profile, &internal, &example(), &|| true).is_err());
    assert!(verify_weight(&profile, &path, &example(), &|| false).is_err());
    assert_eq!(fs::read(path).unwrap(), b"abc");
}

#[test]
fn r706_model_verification_checks_cancellation_before_hashing_and_after_the_last_block() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let profile = root.join("profile");
    let cache = root.join("weights");
    fs::create_dir(&profile).unwrap();
    fs::create_dir(&cache).unwrap();
    let path = cache.join("sample.bin");
    stage(&path, b"abc");
    for permitted in 0..=2 {
        let calls = Cell::new(0);
        let active = || {
            calls.set(calls.get() + 1);
            calls.get() <= permitted
        };
        assert_eq!(
            verify_weight(&profile, &path, &example(), &active).map(drop),
            Err(Issue::Changed)
        );
        assert_eq!(calls.get(), permitted + 1);
    }
    let (original, input) = verify_weight(&profile, &path, &example(), &|| true).unwrap();
    drop(input);
    fs::rename(&path, cache.join("first.bin")).unwrap();
    stage(&path, b"abc");
    assert!(original.check(&profile).is_err());
    assert!(verify_weight(&profile, &path, &example(), &|| true).is_ok());
}
