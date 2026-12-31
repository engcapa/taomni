use super::*;

fn original(size: u64) -> Identity {
    Identity {
        parent: "1:2:3".into(),
        object: "1:2:4".into(),
        modified: SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(100),
        changed: 222,
        #[cfg(target_os = "macos")]
        bundle: super::mac::Bundle::default(),
        size,
    }
}

#[test]
fn r1191_windows_sibling_excludes_links_directories_and_offline_placeholders() {
    for attributes in [0, 1, 0x20, 0x80] {
        for size in [1, MAX] {
            assert!(eligible(size, attributes));
            for forbidden in [0x10, 0x400, 0x1000, 0x40000, 0x400000] {
                assert!(!eligible(size, forbidden | attributes));
            }
        }
        assert!(!eligible(0, attributes));
        assert!(!eligible(MAX + 1, attributes));
    }
}

#[test]
fn r1191_desktop_sibling_binds_delivery_to_the_original_object_and_review() {
    let first = original(4);
    let revision = first.revision("original");
    assert_eq!(revision.len(), 64);
    assert_ne!(revision, first.revision("different generation"));
    for change in [
        |id: &mut Identity| id.parent.push('1'),
        |id: &mut Identity| id.object.push('1'),
        |id: &mut Identity| id.modified += std::time::Duration::from_nanos(1),
        |id: &mut Identity| id.changed += 1,
        |id: &mut Identity| id.size += 1,
    ] {
        let mut next = first.clone();
        change(&mut next);
        assert_ne!(revision, next.revision("original"));
        let body = &b"same"[..];
        assert!(
            read_exact(
                body,
                &first,
                next.clone(),
                &|| unreachable!(),
                || unreachable!()
            )
            .is_err()
        );
        assert!(read_exact(body, &first, first.clone(), &|| Ok(()), || Ok(next)).is_err());
    }
}

#[test]
fn r1191_desktop_digest_is_for_the_entire_program_including_the_last_short_chunk() {
    for size in [1usize, 65535, 65536, 65537, 200_000] {
        let mut bytes = vec![9; size];
        bytes[size - 1] = 0;
        let id = original(size as u64);
        let checks = std::cell::Cell::new(0);
        let result = read_exact(
            bytes.as_slice(),
            &id,
            id.clone(),
            &|| {
                checks.set(checks.get() + 1);
                Ok(())
            },
            || Ok(id.clone()),
        )
        .unwrap();
        assert_eq!(result, (hex::encode(Sha256::digest(&bytes)), size as u64));
        assert_eq!(checks.get(), size.div_ceil(65536) + 1);
    }
}

#[test]
fn r1191_desktop_digest_rejects_truncation_append_and_failure_of_the_final_observation() {
    let id = original(5);
    for data in [&b"four"[..], b"longer", b""] {
        assert!(read_exact(data, &id, id.clone(), &|| Ok(()), || unreachable!()).is_err());
    }
    assert!(
        read_exact(&b"valid"[..], &id, id.clone(), &|| Ok(()), || Err(
            unavailable()
        ))
        .is_err()
    );
    for size in [0, MAX + 1] {
        let invalid = original(size);
        assert!(
            read_exact(
                &[][..],
                &invalid,
                invalid.clone(),
                &|| unreachable!(),
                || unreachable!()
            )
            .is_err()
        );
    }
}

#[test]
fn r1191_desktop_digest_stops_at_the_first_revoked_block_without_reopening_the_path() {
    let bytes = vec![4; 65537];
    let id = original(bytes.len() as u64);
    for count in 0..=2 {
        let mut cursor = std::io::Cursor::new(&bytes);
        let step = std::cell::Cell::new(0);
        let result = read_exact(
            &mut cursor,
            &id,
            id.clone(),
            &|| {
                let n = step.get();
                step.set(n + 1);
                if n == count { Err(conflict()) } else { Ok(()) }
            },
            || unreachable!(),
        );
        assert!(result.is_err());
        assert_eq!(step.get(), count + 1);
        assert_eq!(cursor.position(), (count * 65536).min(bytes.len() as u64));
    }
}

#[cfg(windows)]
#[test]
#[ignore = "Hosted only. Needs the paired Windows CLI on a private local volume."]
fn hosted_windows_sibling_digest_matches_the_pinned_file_and_rejects_replacements() {
    use super::super::{payload, runnable_cli};
    use std::{fs, path::PathBuf};

    let source = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").expect("Windows companion"));
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let dir = dir.join("陶 明 CLI (测试)");
    fs::create_dir(&dir).unwrap();
    let bin = dir.join("taomni-cli.exe");
    let profile = dir.join("profile");
    fs::copy(&source, &bin).unwrap();
    let cli = runnable_cli(&dir.join("taomni.exe")).unwrap();
    let snapshot = || review(&profile, Some(&cli), "g", 1, inspect(&bin));
    let expected = hex::encode(Sha256::digest(fs::read(&source).unwrap()));
    let fingerprint = |review| payload::measure(review, || Ok(()), snapshot);
    let result = serde_json::to_value(fingerprint(snapshot()).unwrap()).unwrap();
    assert_eq!(result["artifact"]["sha256"], expected);
    assert_eq!(
        result["artifact"]["bytes"],
        fs::metadata(&source).unwrap().len()
    );

    let redirected = std::process::Command::new(&bin)
        .args(["orchestration", "compatibility", "--json"])
        .current_dir(&dir)
        .env("USERPROFILE", &profile)
        .env("APPDATA", &profile)
        .env("LOCALAPPDATA", &profile)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(redirected.status.success() && redirected.stderr.is_empty());
    let mut line = serde_json::to_vec(&super::super::ExpectedCli::release()).unwrap();
    line.push(b'\n');
    assert_eq!(redirected.stdout, line);
    let pinned = snapshot();
    let next = dir.join("other.exe");
    {
        let (input, identity) = open(&bin).unwrap();
        assert!(fs::rename(&bin, &next).is_err());
        assert!(fs::OpenOptions::new().write(true).open(&bin).is_err());
        assert_eq!(stamp(&bin, &input.file).unwrap(), identity);
    }
    fs::rename(&bin, &next).unwrap();
    fs::copy(&source, &bin).unwrap();
    assert_ne!(pinned.revision, snapshot().revision);
    assert!(fingerprint(pinned).is_err());

    let link = dir.join("linked.exe");
    fs::hard_link(&bin, &link).unwrap();
    let blocked = snapshot();
    assert_eq!(blocked.execution_issue, Some("windowsFile"));
    assert!(blocked.path.is_none() && blocked.compatibility.is_none());
    assert!(fingerprint(blocked).is_err());
    fs::remove_file(link).unwrap();
    let writer = fs::OpenOptions::new().write(true).open(&bin).unwrap();
    assert!(inspect(&bin).is_err());
    drop(writer);
    assert_eq!(snapshot().state, "available");
    assert!(!profile.exists());
}
