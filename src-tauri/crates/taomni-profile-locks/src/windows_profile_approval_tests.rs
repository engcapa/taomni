use super::*;
use crate::windows_private_files::tests::file_with_acl;

fn access(file: &File) -> u32 {
    #[repr(C)]
    #[derive(Default)]
    struct Basic {
        attributes: u32,
        granted: u32,
        handles: u32,
        pointers: u32,
        reserved: [u32; 10],
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryObject(
            handle: RawHandle,
            class: u32,
            info: *mut Basic,
            bytes: u32,
            written: *mut u32,
        ) -> i32;
    }
    let mut info = Basic::default();
    let mut bytes = 0;
    // SAFETY: live handle, PUBLIC_OBJECT_BASIC_INFORMATION and size output.
    let status = unsafe {
        NtQueryObject(
            file.as_raw_handle(),
            0,
            &mut info,
            size_of::<Basic>() as u32,
            &mut bytes,
        )
    };
    nt_result(status).unwrap();
    assert_eq!(bytes as usize, size_of::<Basic>());
    info.granted
}

#[test]
#[ignore = "hosted Windows: inspect rights granted by the filesystem during offline review"]
fn native_profile_preview_holds_read_only_pins_and_writers_cannot_change_contents() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("desktop");
    let id = LogonIdentity::current().unwrap();
    let shared = id.sqlite_directory_sddl() + "(A;OICI;GR;;;WD)";
    create_directory_with_descriptor(&data, &shared).unwrap();
    let seed = ProfileDirectory::open(&data, true).unwrap();
    for name in [
        "taomni.db",
        "notes.db",
        "vault.db",
        "orchestration.writer.lock",
    ] {
        file_with_acl(&seed, name, &id.private_file_sddl(), b"guard");
    }
    let broad = id.private_file_sddl() + "(A;;GR;;;WD)";
    file_with_acl(&seed, "orchestration.db", &broad, b"value");
    drop(seed);
    let root = Root::pin(&data, false).unwrap();
    let (profile, plan) = Profile::pin(&data, &root, true).unwrap();
    assert_eq!(plan.changes(), [".", "orchestration.db"]);
    let pins = profile
        .directory
        .review_pins()
        .chain(profile.members.iter().flatten().map(|item| &item.pin))
        .collect::<Vec<_>>();
    assert_eq!(pins.len(), 6);
    for pin in pins {
        assert_eq!(access(pin) & !(READ | 0x20), 0);
    }
    for file in [&root.dir.handle].into_iter().chain(&root._parents) {
        assert_eq!(access(file) & !(READ | 0x20), 0);
    }
    let guard = profile.directory.acquire(&data, &root).unwrap().unwrap();
    assert_eq!(access(&guard), ACL_ACCESS);
    let writer = root
        .dir
        .open_child("orchestration.db", ACL_ACCESS, SHARE_READ, OPEN, None)
        .unwrap();
    assert_eq!(access(&writer), ACL_ACCESS);
    assert!((&writer).write_all(b"forbidden").is_err());
    profile.verify(&root).unwrap();
    drop(writer);
    drop(profile);
    assert_eq!(
        std::fs::read(data.join("orchestration.db")).unwrap(),
        b"value"
    );
}

#[test]
#[ignore = "hosted Windows: siblings appearing during approval must block the entire operation"]
fn native_profile_changes_during_confirmation_abort_before_any_acl_update() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("agent");
    create_sqlite_directory(&data).unwrap();
    let seed = ProfileDirectory::open(&data, true).unwrap();
    let broad = seed.identity.private_file_sddl() + "(A;;GR;;;WD)";
    let db = data.join("orchestration.db");
    file_with_acl(&seed, "orchestration.db", &broad, b"original");
    for name in [
        "orchestration.writer.lock",
        "orchestration.db-wal",
        "orchestration.db-shm",
        "orchestration.db-journal",
    ] {
        let result = review_orchestration_acl(&data, |names, _| {
            assert_eq!(names, ["orchestration.db"]);
            file_with_acl(
                &seed,
                name,
                &seed.identity.private_file_sddl(),
                b"new sibling",
            );
            true
        });
        assert!(result.is_err());
        assert!(read_private(&db, 1024).is_err());
        assert_eq!(std::fs::read(data.join(name)).unwrap(), b"new sibling");
        std::fs::remove_file(data.join(name)).unwrap();
    }
    let wal = "orchestration.db-wal";
    file_with_acl(&seed, wal, &broad, b"other");
    let result = review_orchestration_acl(&data, |names, _| {
        assert_eq!(names, ["orchestration.db", wal]);
        let changed = seed
            .open_child(wal, ACL_ACCESS, SHARE_READ, OPEN, None)
            .unwrap();
        let sd = Descriptor::from_sddl(&(broad.clone() + "(A;;GR;;;BU)")).unwrap();
        apply_dacl(&changed, &sd).unwrap();
        true
    });
    assert!(result.is_err());
    assert!(read_private(&db, 1024).is_err());
    assert!(read_private(&data.join(wal), 1024).is_err());
    assert_eq!(std::fs::read(&db).unwrap(), b"original");
    assert_eq!(std::fs::read(data.join(wal)).unwrap(), b"other");
    let mut fresh = Vec::new();
    assert!(
        !review_orchestration_acl(&data, |_, bytes| {
            fresh.extend_from_slice(bytes);
            false
        })
        .unwrap()
    );
    assert!(review_orchestration_acl(&data, |_, bytes| fresh == bytes).unwrap());
    assert_eq!(read_private(&db, 1024).unwrap(), b"original");
    assert_eq!(read_private(&data.join(wal), 1024).unwrap(), b"other");
}
