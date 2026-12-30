//! Synthetic impulse data and disposable paths. No capture or decoder.
use super::*;
use std::{fs, io::Write};

// Keep the positive and negative controls independent of the runner's
// umask. Each replacement must qualify on its own before checking identity.
fn write_private(path: &Path, raw: &[u8]) {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    tmp.write_all(raw).unwrap();
    tmp.persist_noclobber(path).unwrap();
}

fn wave(count: usize) -> Vec<u8> {
    let mut raw = Vec::new();
    raw.extend(b"RIFF");
    raw.extend(((36 + count * 2) as u32).to_le_bytes());
    raw.extend(b"WAVEfmt ");
    raw.extend(16u32.to_le_bytes());
    raw.extend(1u16.to_le_bytes());
    raw.extend(1u16.to_le_bytes());
    raw.extend(16_000u32.to_le_bytes());
    raw.extend(32_000u32.to_le_bytes());
    raw.extend(2u16.to_le_bytes());
    raw.extend(16u16.to_le_bytes());
    raw.extend(b"data");
    raw.extend(((count * 2) as u32).to_le_bytes());
    raw.resize(HEADER + count * 2, 0);
    raw[HEADER..HEADER + 2].copy_from_slice(&i16::MIN.to_le_bytes());
    raw[HEADER + 2..HEADER + 4].copy_from_slice(&i16::MAX.to_le_bytes());
    raw
}

#[test]
fn r671_exact_pcm16_size_range_and_signed_samples_leave_no_header_or_metadata() {
    for count in [MIN, MIN + 1, MAX - 1, MAX] {
        let raw = wave(count);
        let result = pcm(&raw).unwrap();
        assert_eq!(result.len(), count);
        assert_eq!(result[0], -1.0);
        assert_eq!(result[1], 32767.0 / 32768.0);
        assert!(result[2..].iter().all(|v| *v == 0.0));
    }
    for count in [MIN - 1, MAX + 1] {
        assert!(pcm(&wave(count)).is_err());
    }
    let mut silent = wave(MIN);
    silent[HEADER..].fill(0);
    assert!(samples(&silent).is_err());
}

#[test]
fn r671_audio_rejects_each_header_mutation_truncation_extra_chunk_and_unknown_container() {
    let src = wave(MIN);
    for pos in 0..HEADER {
        let mut altered = src.clone();
        altered[pos] ^= 1;
        assert!(samples(&altered).is_err(), "field {pos}");
        assert!(samples(&altered[..pos]).is_err());
    }
    assert!(samples(&src[..src.len() - 1]).is_err());
    for suffix in [&b"x"[..], b"LIST", b"data0000", b"JUNK", b"RIFF"] {
        let mut altered = src.clone();
        altered.extend_from_slice(suffix);
        let n = (altered.len() - 8) as u32;
        altered[4..8].copy_from_slice(&n.to_le_bytes());
        assert!(samples(&altered).is_err());
    }
}

#[test]
fn r671_chooser_requires_a_safe_single_name_and_ignores_no_path_component() {
    assert!(accepted_name("Meeting notes-简短.WAV"));
    for name in [
        "file.wav.zip",
        ".sample.wav",
        "../sample.wav",
        "a\\b.wav",
        "a.wav:stream",
        "NUL.wav",
        "one.mp3",
        "\u{202e}abcd.wav",
        "\u{200b}example.wav",
        "name.wav ",
        "a\n.wav",
    ] {
        assert!(!accepted_name(name), "{name:?}");
    }
}

#[test]
fn r671_audio_reopens_the_exact_file_and_directory_and_refuses_same_content_replacement() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let profile = root.join("profile");
    let input = root.join("samples");
    fs::create_dir(&profile).unwrap();
    fs::create_dir(&input).unwrap();
    let path = input.join("item.wav");
    let raw = wave(MIN);
    write_private(&path, &raw);
    let (first, observed) = audio(&profile, &path).unwrap();
    assert_eq!(observed.as_slice(), raw.as_slice());
    first.check(&profile).unwrap();
    fs::rename(&path, input.join("old.wav")).unwrap();
    write_private(&path, &raw);
    assert!(first.check(&profile).is_err());
    let (again, _) = audio(&profile, &path).unwrap();
    fs::rename(&input, root.join("prior")).unwrap();
    fs::create_dir(&input).unwrap();
    write_private(&path, &raw);
    assert!(audio(&profile, &path).is_ok());
    assert!(again.check(&profile).is_err());
    fs::hard_link(&path, input.join("alias.wav")).unwrap();
    assert!(audio(&profile, &path).is_err());
}

#[test]
fn r671_primary_profile_ancestors_descendants_and_unknown_model_origins_are_ineligible() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let profile = root.join("profile");
    fs::create_dir(&profile).unwrap();
    let inside = profile.join("nested");
    fs::create_dir(&inside).unwrap();
    for dir in [&root, &profile, &inside] {
        let path = dir.join("item.wav");
        write_private(&path, &wave(MIN));
        assert!(audio(&profile, &path).is_err());
    }
    let selection = ModelSelection {
        models_root: root,
        model_id: "whisper-base".into(),
        language: "en".into(),
    };
    assert!(model(&profile, &selection, &|| true).is_err());
}

#[cfg(unix)]
#[test]
fn r671_symbolic_sources_and_parent_aliases_never_contribute_audio() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let profile = root.join("profile");
    let docs = root.join("files");
    fs::create_dir(&profile).unwrap();
    fs::create_dir(&docs).unwrap();
    let source = docs.join("source.wav");
    write_private(&source, &wave(MIN));
    assert!(audio(&profile, &source).is_ok());
    let alias = docs.join("alias.wav");
    std::os::unix::fs::symlink(&source, &alias).unwrap();
    assert!(audio(&profile, &alias).is_err());
    let other = root.join("other");
    std::os::unix::fs::symlink(&docs, &other).unwrap();
    assert!(audio(&profile, &other.join("source.wav")).is_err());
}
