//! Synthetic files in private test roots. No database, extension host,
//! active desktop, external actor, or permission changes.
use super::*;
use crate::backup::control;
use crate::runtime::generation;
use rollback_copies::SavedSet;
use rollback_layout::Layout;
use serde_json::json;
use source::Stamp;

fn unbound(root: &Path, safety: &Path, data: &Path) {
    // Preserve the exact legacy journal originally used by
    // missing_or_damaged_safety_copy_never_deletes_readable_uncommitted_data.
    control::write_json(
        &root.join(JOURNAL_FILE),
        &json!({
            "committed": false, "plugin_owners": ["hello"],
            "entries": [{"path": data, "saved": safety, "existed": true,
                         "saved_sha256": bytes_sha256(b"old original data")}]
        }),
    )
    .unwrap();
}

#[test]
fn r1531_original_unbound_plugin_journal_changes_nothing_until_repair_then_rotates_once() {
    for damaged in [false, true] {
        let (_dir, profile) = root();
        for folder in ["plugins", "plugins/hello", "plugins/hello/data", "backups"] {
            Directory::create(&profile.join(folder)).unwrap();
        }
        let data = profile.join("plugins/hello/data/value");
        let safety = profile.join("backups/safety");
        write(&data, b"last readable data");
        if damaged {
            write(&safety, b"damaged safety copy");
        }
        let journal = profile.join(JOURNAL_FILE);
        unbound(&profile, &safety, &data);
        let initial = generation::current(&profile).unwrap();
        let original = fs::read(&journal).unwrap();
        assert!(
            serde_json::from_slice::<serde_json::Value>(&original)
                .unwrap()
                .get("profile_generation")
                .is_none()
        );
        let old = fs::read(&safety).ok();
        for _ in 0..2 {
            assert!(apply_pending_restore(&profile).is_err());
            assert_eq!(fs::read(&data).unwrap(), b"last readable data");
            assert_eq!(fs::read(&safety).ok(), old);
            assert_eq!(generation::current(&profile).unwrap(), initial);
            assert_eq!(fs::read(&journal).unwrap(), original);
        }
        if damaged {
            fs::write(&safety, b"old original data").unwrap();
        } else {
            write(&safety, b"old original data");
        }
        apply_pending_restore(&profile).unwrap();
        let recovered = generation::current(&profile).unwrap();
        assert_ne!(recovered, initial);
        assert_eq!(fs::read(&data).unwrap(), b"old original data");
        assert!(!journal.exists());
        apply_pending_restore(&profile).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), recovered);
        assert_eq!(fs::read(data).unwrap(), b"old original data");
    }
}

fn uncommitted(profile: &Path) -> (RestoreJournal, PathBuf) {
    Directory::create(&profile.join("backups")).unwrap();
    let folder = profile
        .join("backups")
        .join(format!("restore-{}", uuid::Uuid::new_v4()));
    Directory::create(&folder).unwrap();
    let mut entries = vec![];
    for (key, name, old) in [
        (0, "notes.db", Some("other")),
        (1, "notes.db-wal", None),
        (2, "taomni.db", Some("prior")),
    ] {
        let path = profile.join(name);
        write(&path, b"readable");
        let saved = folder.join(key.to_string());
        if let Some(value) = old {
            write(&saved, value.as_bytes())
        }
        entries.push(RollbackEntry {
            path,
            saved,
            existed: old.is_some(),
            saved_sha256: old.map(|s| bytes_sha256(s.as_bytes())),
        });
    }
    let journal = RestoreJournal {
        staged_objects_v1: None,
        committed: false,
        entries,
        agent_copies: None,
        profile_generation: None,
        plugin_owners: vec![],
    };
    (journal, folder)
}

fn reject_pending(profile: &Path, journal: &RestoreJournal) {
    let path = profile.join(JOURNAL_FILE);
    control::write_json(&path, journal).unwrap();
    let before = Stamp::capture(&path).unwrap();
    let original = fs::read(&path).unwrap();
    let initial = generation::current(profile).unwrap();
    let guard = journal
        .entries
        .iter()
        .map(|row| fs::read(&row.path).ok())
        .collect::<Vec<_>>();
    let error = apply_pending_restore(profile).unwrap_err();
    assert!(!error.contains(profile.to_str().unwrap()));
    assert_eq!(generation::current(profile).unwrap(), initial);
    assert_eq!(fs::read(&path).unwrap(), original);
    before.recheck(&path).unwrap();
    assert_eq!(
        journal
            .entries
            .iter()
            .map(|row| fs::read(&row.path).ok())
            .collect::<Vec<_>>(),
        guard
    );
}

#[test]
fn r1531_last_ordinary_copy_is_verified_before_generation_or_first_destination_changes() {
    for missing in [true, false] {
        let (_dir, profile) = root();
        let (mut journal, folder) = uncommitted(&profile);
        journal.profile_generation = Some(generation::current(&profile).unwrap());
        let initial = generation::begin_restore(&profile).unwrap();
        let last = folder.join("2");
        if missing {
            fs::remove_file(&last).unwrap()
        } else {
            fs::write(&last, b"other").unwrap()
        }
        reject_pending(&profile, &journal);
        if missing {
            write(&last, b"prior")
        } else {
            fs::write(&last, b"prior").unwrap()
        }
        apply_pending_restore(&profile).unwrap();
        let recovered = generation::current(&profile).unwrap();
        assert_ne!(initial, recovered);
        assert_ne!(Some(&recovered), journal.profile_generation.as_ref());
        assert_eq!(fs::read(profile.join("notes.db")).unwrap(), b"other");
        assert_eq!(fs::read(profile.join("taomni.db")).unwrap(), b"prior");
        assert!(!profile.join("notes.db-wal").exists());
        apply_pending_restore(&profile).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), recovered);
    }
}

#[test]
fn r1531_mixed_ordinary_and_agent_numbered_contents_block_before_any_rebinding() {
    for key in ["0", "3", "4"] {
        let (_temp, profile) = root();
        let (mut journal, rolling, safety) = backup_set(&profile);
        journal.committed = false;
        let path = profile.join("taomni.db");
        let saved = safety.join("4");
        write(&path, b"partial ordinary");
        write(&saved, b"ordinary");
        write(&profile.join(DATABASE), b"partial agent");
        journal.entries.push(RollbackEntry {
            path,
            saved,
            existed: true,
            saved_sha256: Some(bytes_sha256(b"ordinary")),
        });
        let critical = safety.join(key);
        let original = fs::read(&critical).unwrap();
        fs::write(&critical, vec![b'?'; original.len()]).unwrap();
        reject_pending(&profile, &journal);
        fs::write(&critical, &original).unwrap();
        apply_pending_restore(&profile).unwrap();
        assert_eq!(fs::read(profile.join(DATABASE)).unwrap(), b"live backup");
        assert_eq!(fs::read(profile.join(MEMBERS[3])).unwrap(), b"live journal");
        assert_eq!(fs::read(profile.join("taomni.db")).unwrap(), b"ordinary");
        assert_eq!(
            fs::read(rolling.join(DATABASE)).unwrap(),
            b"previous backup"
        );
        assert_eq!(fs::read(critical).unwrap(), original);
    }
}

#[test]
fn r1531_original_holes_extra_aliases_and_unexpected_directories_are_not_members() {
    for extra in [
        "1",
        "00",
        "+0",
        "3",
        "9999999999999999999999999999999",
        "previous-agent",
    ] {
        let (_dir, profile) = root();
        let (journal, folder) = uncommitted(&profile);
        let path = folder.join(extra);
        if extra == "previous-agent" {
            Directory::create(&path).unwrap();
        } else {
            write(&path, b"unexpected");
        }
        reject_pending(&profile, &journal);
        assert!(path.exists());
    }
}

#[test]
fn r1531_numbered_sources_cannot_omit_digests_swap_roles_or_change_ordinal_spelling() {
    let (_dir, profile) = root();
    let (journal, folder) = uncommitted(&profile);
    let raw = serde_json::to_value(journal).unwrap();
    for (index, field, value) in [
        (0, "saved_sha256", json!(null)),
        (0, "saved_sha256", json!("A".repeat(64))),
        (0, "saved_sha256", json!("0".repeat(63))),
        (1, "saved_sha256", json!(bytes_sha256(b""))),
        (0, "saved", json!(folder.join("2"))),
        (0, "saved", json!(folder.join("00"))),
        (1, "saved", json!(profile.join("unused"))),
        (2, "path", json!(profile.join("notes.db"))),
        (1, "path", json!(profile.join(JOURNAL_FILE))),
        (2, "saved", json!(profile.join("backups/restore-bad/2"))),
        (
            0,
            "saved",
            json!(
                profile
                    .join("backups")
                    .join(format!("restore-{}/0", uuid::Uuid::new_v4()))
            ),
        ),
    ] {
        let mut input = raw.clone();
        input["entries"][index as usize][field] = value;
        let journal = serde_json::from_value::<RestoreJournal>(input).unwrap();
        assert!(
            Layout::validate(&profile, &journal).is_err(),
            "{index} {field}"
        );
    }
    let mut all_missing = raw;
    for row in all_missing["entries"].as_array_mut().unwrap() {
        row.as_object_mut().unwrap().remove("saved_sha256");
    }
    let journal = serde_json::from_value::<RestoreJournal>(all_missing).unwrap();
    reject_pending(&profile, &journal);
}

#[test]
fn r1531_unnumbered_legacy_keeps_digestless_previous_data_and_unread_absent_placeholders() {
    let (_dir, profile) = root();
    let target = profile.join("taomni.db");
    let absent = profile.join("taomni.db-wal");
    let saved = profile.join("rollback.db");
    let placeholder = profile.join("unused");
    write(&target, b"partial");
    write(&absent, b"partial sidecar");
    write(&saved, b"old core");
    write(&placeholder, b"unrelated");
    let raw = json!({"committed":false,"entries":[
        {"path":target,"saved":saved,"existed":true},
        {"path":absent,"saved":placeholder,"existed":false}
    ]});
    control::write_json(&profile.join(JOURNAL_FILE), &raw).unwrap();
    apply_pending_restore(&profile).unwrap();
    assert_eq!(fs::read(target).unwrap(), b"old core");
    assert_eq!(fs::read(saved).unwrap(), b"old core");
    assert!(!absent.exists());
    assert_eq!(fs::read(placeholder).unwrap(), b"unrelated");
}

#[test]
fn r1531_legacy_source_never_admits_a_control_or_mixed_digest_downgrade() {
    let (_temp, profile) = root();
    let raw = json!({"committed":false,"entries":[
        {"path":profile.join("taomni.db"),"saved":profile.join("rollback.db"),"existed":true},
        {"path":profile.join("notes.db"),"saved":profile.join("backups/old"),"existed":true}
    ]});
    let validate = |raw: serde_json::Value| {
        Layout::validate(&profile, &serde_json::from_value(raw).unwrap()).is_ok()
    };
    assert!(validate(raw.clone()));
    for other in [
        JOURNAL_FILE,
        RESTORE_INTENT_FILE,
        "rollback.db",
        "vault.db",
        "plugins/x/data/file",
        "../backups/other",
        "backups/../old",
    ] {
        let mut tmp = raw.clone();
        tmp["entries"][1]["saved"] = json!(profile.join(other));
        assert!(!validate(tmp), "{other}");
    }
    let mut mixed = raw;
    mixed["entries"][1]["saved_sha256"] = json!(bytes_sha256(b"data"));
    assert!(!validate(mixed));
}

#[test]
fn r1531_origin_checks_match_sqlite_mail_retained_and_account_scoped_plugin_targets() {
    let (_temp, profile) = root();
    let raw = json!({"committed":false,"plugin_owners":["hello"],"entries":[
        {"path":profile.join("taomni.db"),"saved":profile.join("rollback.db"),"existed":true}
    ]});
    let valid = |target: &str| {
        let mut raw = raw.clone();
        raw["entries"][0]["path"] = json!(profile.join(target));
        Layout::validate(&profile, &serde_json::from_value(raw).unwrap()).is_ok()
    };
    for target in [
        "taomni.db-journal",
        "notes.db-shm",
        "vault.db-wal",
        "mfa.db",
        "local-history/history.db",
        "mail-cache/abc.db-wal",
        "mail-cache/abc.generation",
        "mail-cache/abc.redirect.json",
        "mail-cache/attachments/abc/cd/file.bin",
        "plugins/hello/data/sub/database.db-shm",
        "plugins/.retained-data/hello.json",
        "rdp-server/key.pem",
        "ssh-server/host_ed25519",
        "tunnels.json",
    ] {
        assert!(valid(target), "{target}");
    }
    assert!(valid(&format!(
        "mail-cache/abc.mail/objects/aa/{}.eml.gz",
        "a".repeat(64)
    )));
    for target in [
        "plugins/hello/data",
        "plugins/hello/versions/payload",
        "plugins/hello/data/../foreign",
        "plugins/other/data/value",
        "plugins/.retained-data/other.json",
        "mail-cache/file.txt",
        "mail-cache/abc.mail/objects/aa/file.eml.gz",
        "backups/old",
        "mail-cache/a.db-private",
        "vault.db-wal-wal",
        ".profile-state.json",
        ".pending_restore/databases/taomni.db",
    ] {
        assert!(!valid(target), "{target}");
    }
}

#[test]
fn r1531_same_bytes_at_replaced_control_and_saved_names_do_not_preserve_original_identity() {
    let (_temp, profile) = root();
    let (journal, folder) = uncommitted(&profile);
    let path = profile.join(JOURNAL_FILE);
    control::write_json(&path, &journal).unwrap();
    let (parsed, stamp) = source::document::<RestoreJournal>(&path, "bad").unwrap();
    stamp.verify_serialized(&journal).unwrap();
    let layout = Layout::validate(&profile, &parsed).unwrap();
    let set = SavedSet::capture(&profile, &parsed, layout).unwrap();
    let saved = folder.join("2");
    let parked = profile.join("old-file");
    fs::rename(&saved, &parked).unwrap();
    write(&saved, b"prior");
    assert!(set.check(&parsed.entries).is_err());
    assert!(set.restore(&profile, 2, &parsed.entries[2]).is_err());
    assert_eq!(fs::read(profile.join("taomni.db")).unwrap(), b"readable");
    fs::rename(&path, profile.join("original")).unwrap();
    control::write_json(&path, &journal).unwrap();
    assert!(stamp.recheck(&path).is_err());
    assert!(
        Stamp::capture(&path)
            .unwrap()
            .verify_serialized(&journal)
            .is_ok()
    );
}

#[test]
fn r1531_absent_control_cannot_become_a_file_or_directory_during_inspection() {
    let (_temp, profile) = root();
    let control = profile.join(RESTORE_INTENT_FILE);
    assert!(Stamp::optional(&control).unwrap().is_none());
    Stamp::check_optional(&control, None).unwrap();
    write(&control, b"fresh");
    assert!(Stamp::check_optional(&control, None).is_err());
    let seen = Stamp::optional(&control).unwrap();
    fs::remove_file(&control).unwrap();
    assert!(Stamp::check_optional(&control, seen.as_ref()).is_err());
    Directory::create(&control).unwrap();
    assert!(crate::backup::restore::has_pending_control(&profile));
    assert!(Stamp::optional(&control).is_err());
    assert!(apply_pending_restore(&profile).is_err());
    assert!(control.is_dir());
}

#[test]
fn r1531_damaged_controls_preserve_private_error_boundary_and_do_not_bind_generation() {
    for name in [JOURNAL_FILE, RESTORE_INTENT_FILE] {
        let (_temp, profile) = root();
        let initial = generation::current(&profile).unwrap();
        let path = profile.join(name);
        let invalid = b"{\"private\":\"private-value-omitted\",";
        write(&path, invalid);
        let message = apply_pending_restore(&profile).unwrap_err();
        assert!(matches!(
            message.as_str(),
            "Invalid restore journal" | "Invalid restore intent"
        ));
        assert!(!message.contains("private-value-omitted"));
        assert_eq!(fs::read(&path).unwrap(), invalid);
        assert_eq!(generation::current(&profile).unwrap(), initial);
        assert!(crate::backup::restore::has_pending_control(&profile));
    }
}

#[test]
fn r1531_chunked_copy_hashes_the_actual_published_bytes_and_keeps_an_unrelated_destination() {
    let (_temp, profile) = root();
    let (mut journal, folder) = uncommitted(&profile);
    let bytes = (0..=196_659).map(|i| (i % 251) as u8).collect::<Vec<_>>();
    fs::write(folder.join("2"), &bytes).unwrap();
    journal.entries[2].saved_sha256 = Some(bytes_sha256(&bytes));
    let layout = Layout::validate(&profile, &journal).unwrap();
    let set = SavedSet::capture(&profile, &journal, layout).unwrap();
    let row = &journal.entries[2];
    assert!(set.restore(&profile, 2, row).is_err());
    assert_eq!(fs::read(&row.path).unwrap(), b"readable");
    fs::remove_file(&row.path).unwrap();
    set.restore(&profile, 2, row).unwrap();
    assert_eq!(fs::read(&row.path).unwrap(), bytes);
    fs::remove_file(&row.path).unwrap();
    fs::write(&row.saved, b"truncated").unwrap();
    assert!(set.restore(&profile, 2, row).is_err());
    assert!(!row.path.exists());
}

#[test]
fn r1531_numbered_agent_plan_cannot_omit_an_absent_role_even_after_renumbering() {
    let (_temp, profile) = root();
    let (mut journal, _, safety) = backup_set(&profile);
    journal.committed = false;
    fs::remove_file(safety.join("3")).unwrap();
    journal.entries[3].existed = false;
    journal.entries[3].saved_sha256 = None;
    assert!(Layout::validate(&profile, &journal).is_ok());
    journal.entries.pop().unwrap();
    // No primary, sidecar, or ordinal mismatch would reveal this omitted role.
    // The producer reserved all four positions in the modern rotation plan.
    assert!(Layout::validate(&profile, &journal).is_err());
    reject_pending(&profile, &journal);
}
