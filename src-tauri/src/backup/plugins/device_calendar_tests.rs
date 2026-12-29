use super::super::test_support::{dataset, manifest};
use super::*;
use crate::plugin::retained_data::{DataFileKind, RetainedDataFile};

fn file(path: &str) -> RetainedDataFile {
    RetainedDataFile {
        path: path.into(),
        kind: DataFileKind::Sqlite,
    }
}

#[test]
fn r576_device_calendar_stays_out_of_live_offline_and_rollback_inventories() {
    let dev = [
        "tmcalv01/calendar.db",
        "tmcalv01/calendar.db-journal",
        "tmcalv01/calendar.db-wal",
        "tmcalv01/calendar.db-shm",
    ];
    let regular = ["tmcalv01.db", "mail.db", "attachments/tmcalv01/test"];
    let all = regular.into_iter().chain(dev).map(file).collect::<Vec<_>>();
    assert_eq!(portable("mail", all.clone()).unwrap(), regular.map(file));
    assert_eq!(portable("mobile", all.clone()).unwrap(), all);
    for bad in [
        "tmcalv01/unknown",
        "TMCALV01/calendar.db",
        "tmcalv01/calendar.db/child",
        "tmcalv01",
    ] {
        assert!(portable("mail", vec![file(bad)]).is_err());
    }
}

#[test]
fn r576_older_restores_cannot_inject_local_calendar_or_its_sidecars() {
    for path in [
        "tmcalv01",
        "TMCALV01/calendar.db",
        "tmcalv01/calendar.db",
        "tmcalv01/calendar.db-journal",
        "tmcalv01/other",
    ] {
        for kind in [PluginDataFileKind::Sqlite, PluginDataFileKind::File] {
            let data = dataset("mail", &[(path, kind)]);
            assert!(data.validate().is_err());
            assert!(validate_manifest(&manifest(data)).is_err());
        }
    }
    let data = dataset("mail", &[("tmcalv01.db", PluginDataFileKind::Sqlite)]);
    assert!(validate_manifest(&manifest(data)).is_ok());
}

#[test]
#[ignore = "Hosted disposable profile with actual plugin data, portable backup and restart restore"]
fn native_device_calendar_is_retained_but_never_exported_or_replaced_by_mail_restore() {
    use super::super::{
        live, offline,
        test_support::{archive, write},
    };
    use crate::backup::{archive_writer::StagedFile, restore, snapshot_context::SnapshotContext};
    use crate::plugin::retained_data;
    use std::fs;
    use taomni_profile_locks::ProfileRoot;
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let area = tempfile::tempdir().unwrap();
    let profile = ProfileRoot::prepare(area.path()).unwrap();
    let plugins = profile.path().join("plugins");
    let data = plugins.join("mail/data");
    let diary = data.join("tmcalv01/calendar.db");
    fs::create_dir_all(diary.parent().unwrap()).unwrap();
    rusqlite::Connection::open(&diary).unwrap().execute_batch(
        "CREATE TABLE private_calendar(title TEXT);INSERT INTO private_calendar VALUES('Private title')"
    ).unwrap();
    let before = fs::read(&diary).unwrap();
    write(&data.join("ordinary"), b"old");
    let retained = retained_data::discover(&plugins, "mail", 1).unwrap();
    assert_eq!(retained.files.len(), 2);
    retained_data::save(&plugins, &retained).unwrap();
    let actual = live::inventory(&plugins, "mail", 1).unwrap();
    assert_eq!(actual.len(), 1);
    assert_eq!(actual[0].path, "ordinary");
    let staging = tempfile::tempdir().unwrap();
    let export = offline::stage(
        &profile,
        "mail",
        Some(1),
        staging.path(),
        &SnapshotContext::default(),
    )
    .unwrap();
    assert_eq!(export.inventory.len(), 1);
    assert_eq!(export.inventory[0].path, "ordinary");
    assert_eq!(export.files.len(), 1);
    assert_eq!(fs::read(&export.files[0].disk_path).unwrap(), b"old");
    let bundle = tempfile::tempdir().unwrap();
    let payload = bundle.path().join("payload");
    write(&payload, b"restored");
    let dataset = dataset("mail", &[("ordinary", PluginDataFileKind::File)]);
    let staged = StagedFile {
        archive_path: dataset.archive_path("ordinary"),
        disk_path: payload,
    };
    let bundle_path = archive(bundle.path(), dataset, &[staged], None);
    restore::stage_restore_to_dir(profile.path(), &bundle_path, None).unwrap();
    restore::apply_pending_restore(profile.path()).unwrap();
    assert_eq!(fs::read(data.join("ordinary")).unwrap(), b"restored");
    assert_eq!(fs::read(diary).unwrap(), before);
    let retained = retained_data::load(&plugins, "mail").unwrap().unwrap();
    assert!(
        retained
            .files
            .iter()
            .any(|file| file.path == "tmcalv01/calendar.db")
    );
}
