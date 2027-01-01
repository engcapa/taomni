//! Every test uses a disposable archive. No app, IPC, live profile or credentials.
use super::*;
use std::io::Write;

#[test]
fn r2011_only_an_omitted_member_may_request_all_files() {
    let valid = json!({
        "action":"archive.extract", "archivePath":"in.zip", "destDir":"out",
        "worktreeRoot":"/root", "expectedArchiveSha256":"a".repeat(64), "humanConfirmed":true
    });
    assert_eq!(requested_member(&valid).unwrap(), None);
    for value in [
        Value::Null,
        json!(false),
        json!(0),
        json!([]),
        json!({}),
        json!(""),
        json!("x/"),
        json!("child/../x"),
    ] {
        let mut request = valid.clone();
        request["entryPath"] = value;
        assert!(requested_member(&request).is_err());
    }
    let mut dots = valid.clone();
    dots["entryPath"] = json!("v1..backup.txt");
    assert_eq!(requested_member(&dots).unwrap(), Some("v1..backup.txt"));
    for unknown in ["entry", "entryPaths", "entry_path", "EntryPath", "path"] {
        let mut request = valid.clone();
        request[unknown] = json!("only.txt");
        assert!(requested_member(&request).is_err());
    }
    let mut request = valid;
    request["entryPath"] = json!("资料/only.txt");
    assert_eq!(requested_member(&request).unwrap(), Some("资料/only.txt"));
}

#[test]
fn r2012_a_single_selection_rejects_aliases_in_unselected_paths_in_either_order() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let archive = root.join("in.zip");
    let dest = root.join("out");
    for (a, b) in [
        ("other/one.txt", "OTHER/two.txt"),
        ("files/X/one.txt", "files/x/two.txt"),
        ("data", "data/other.txt"),
        ("Data", "data/item"),
        ("café/one.txt", "cafe\u{301}/two.txt"),
        ("d/É.txt", "d/e\u{301}.txt"),
        ("a/ONE.txt", "a/one.txt"),
    ] {
        for (left, right) in [(a, b), (b, a)] {
            tests::fixture(&archive, &["only.txt", left, right]);
            let digest = hex::encode(Sha256::digest(std::fs::read(&archive).unwrap()));
            assert!(list(&archive, 1).is_err());
            for selected in [None, Some("only.txt")] {
                let failure = extract(&archive, &dest, selected, Some(&digest), 1).unwrap_err();
                assert_eq!(failure.code, ErrorCode::ScopeDenied);
                assert!(!dest.exists());
                assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
            }
        }
    }
}

#[test]
fn r2013_a_declared_directory_can_precede_or_follow_its_children_but_never_alias_a_file() {
    for first in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let archive = root.join("in.zip");
        let dest = root.join("out");
        let options = zip::write::SimpleFileOptions::default();
        let mut writer = zip::ZipWriter::new(File::create(&archive).unwrap());
        if first {
            writer.add_directory("Folder/", options).unwrap();
        }
        for name in ["Folder/one.txt", "Folder/two.txt", "other/one.txt"] {
            writer.start_file(name, options).unwrap();
            writer.write_all(b"ok").unwrap();
        }
        if !first {
            writer.add_directory("Folder/", options).unwrap();
        }
        writer.finish().unwrap();
        let inventory = list(&archive, 1).unwrap();
        assert_eq!(inventory["totalBytes"], 6);
        let digest = inventory["archiveSha256"].as_str();
        for alias in ["Folder/", "Folder/one.txt/", "folder/one.txt"] {
            assert!(extract(&archive, &dest, Some(alias), digest, 1).is_err());
            assert!(!dest.exists());
        }
        let single = extract(&archive, &dest, Some("Folder/one.txt"), digest, 1).unwrap();
        assert_eq!(single["extractedFiles"], json!(["Folder/one.txt"]));
        assert_eq!(single["totalBytes"], 2);
        assert_eq!(std::fs::read(dest.join("Folder/one.txt")).unwrap(), b"ok");
        assert!(!dest.join("Folder/two.txt").exists() && !dest.join("other").exists());
        let full = extract(&archive, &root.join("all"), None, digest, 1).unwrap();
        assert_eq!(full["totalBytes"], 6);
        assert_eq!(
            full["extractedFiles"],
            json!(["Folder/one.txt", "Folder/two.txt", "other/one.txt"])
        );
    }
}

#[test]
fn r2014_device_aliases_cannot_be_selected_or_used_as_implicit_parents() {
    for name in [
        "con",
        "PrN.log",
        "AuX .old",
        "nUl  .zip",
        "COM1",
        "com².log",
        "LPT³.bin",
        "Lpt¹",
        "CONIN$",
        "conout$.log",
    ] {
        for path in [name.to_owned(), format!("data/{name}/one")] {
            assert_eq!(entry_path(&path).unwrap_err().code, ErrorCode::ScopeDenied);
        }
    }
    for path in [
        "controls/next.txt",
        "LPT12/list.csv",
        "COM10.txt",
        "AUXiliary",
        "null.dat",
        "notes/conference",
    ] {
        assert!(entry_path(path).is_ok());
    }
}

#[test]
fn r2015_invalid_member_types_do_not_expand_to_the_entire_archive_on_the_approved_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let archive = root.join("in.zip");
    let dest = root.join("out");
    tests::fixture(&archive, &["one.txt", "two.txt"]);
    let digest = list(&archive, 1).unwrap()["archiveSha256"].clone();
    for value in [
        Value::Null,
        json!(false),
        json!(["one.txt"]),
        json!({"name":"one.txt"}),
    ] {
        let params = json!({"archivePath":archive,"destDir":dest,"entryPath":value,"expectedArchiveSha256":digest});
        let error = super::super::domain_p2::execute_p2_infra_action(
            "archive.extract",
            &params,
            true,
            true,
            None,
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert!(!dest.exists());
    }
}

#[test]
fn r2012_duplicate_raw_names_and_disagreeing_local_headers_block_every_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let archive = root.join("in.zip");
    let dest = root.join("out");
    for duplicate in [false, true] {
        tests::fixture(&archive, &["only.txt", "one.txt", "two.txt"]);
        let mut bytes = std::fs::read(&archive).unwrap();
        let positions = bytes
            .windows(7)
            .enumerate()
            .filter_map(|(i, name)| (name == b"two.txt").then_some(i))
            .collect::<Vec<_>>();
        assert_eq!(positions.len(), 2);
        // Change just the local spelling, then both local and central names.
        for &i in positions.iter().take(if duplicate { 2 } else { 1 }) {
            bytes[i..i + 7].copy_from_slice(b"one.txt");
        }
        let digest = hex::encode(Sha256::digest(&bytes));
        std::fs::write(&archive, bytes).unwrap();
        assert!(list(&archive, 1).is_err());
        for selected in [None, Some("only.txt")] {
            assert_eq!(
                extract(&archive, &dest, selected, Some(&digest), 1)
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidInput
            );
            assert!(!dest.exists());
        }
    }
}
