//! Check the remaining paths without upgrading legacy cleanup authority.
use super::*;

#[test]
fn r1986_legacy_committed_stage_refuses_a_gap_before_rotation_and_generation_recovery() {
    // Index order is the cleanup order, independent of the journal's entry order.
    for (companions, remaining) in [
        (3, 0b001),
        (3, 0b010),
        (3, 0b011),
        (3, 0b101),
        (1, 0b001),
        (2, 0b010),
    ] {
        let (_temp, profile) = root();
        let (mut journal, _, safety) = backup_set(&profile);
        assert!(journal.staged_objects_v1.is_none());
        write(&profile.join(DATABASE), b"live");
        let databases = stage(&profile);
        for (name, bit) in [("taomni.db", 2), ("notes.db", 1)] {
            if companions & bit != 0 {
                include(&mut journal, &profile, &safety, name);
                if remaining & bit != 0 {
                    write(&databases.join(name), b"companion");
                }
            }
        }
        if remaining & 4 == 0 {
            fs::remove_file(databases.join(DATABASE)).unwrap();
        }
        let path = profile.join(JOURNAL_FILE);
        control::write_json(&path, &journal).unwrap();
        let original = source::Stamp::capture(&path).unwrap();
        let epoch = generation::current(&profile).unwrap();
        let error = apply_pending_restore(&profile).unwrap_err();
        assert!(error.contains("committed Agent staging cleanup"), "{error}");
        assert!(!error.contains(profile.to_str().unwrap()));
        original.recheck(&path).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), epoch);
        assert!(!safety.join("previous-agent").exists());
        for (name, bit) in [("notes.db", 1), ("taomni.db", 2), (DATABASE, 4)] {
            let file = databases.join(name);
            assert_eq!(file.is_file(), remaining & bit != 0);
            if file.is_file() {
                let body: &[u8] = if bit == 4 { b"archive" } else { b"companion" };
                assert_eq!(fs::read(file).unwrap(), body);
            }
        }
        assert_eq!(fs::read(profile.join(DATABASE)).unwrap(), b"live");
    }
}

#[test]
fn r1987_valid_legacy_remainders_skip_only_out_of_scope_companions_and_the_removed_prefix() {
    for companions in 0..=3 {
        let order = [("notes.db", 1), ("taomni.db", 2), (DATABASE, 4)]
            .into_iter()
            .filter(|(_, bit)| (companions | 4) & *bit != 0)
            .map(|(name, _)| name)
            .collect::<Vec<_>>();
        for cleared in 0..=order.len() {
            let (_temp, profile) = root();
            let (mut journal, rolling, safety) = backup_set(&profile);
            write(&profile.join(DATABASE), b"live");
            let databases = stage(&profile);
            for &name in order.iter().rev().skip(1) {
                include(&mut journal, &profile, &safety, name);
                write(&databases.join(name), b"companion");
            }
            for name in &order[..cleared] {
                fs::remove_file(databases.join(name)).unwrap();
            }
            let path = profile.join(JOURNAL_FILE);
            control::write_json(&path, &journal).unwrap();
            let observed = Stage::capture(&profile, &journal, None).unwrap().unwrap();
            assert!(observed.original_objects(&journal).is_err());
            drop(observed);
            apply_pending_restore(&profile).unwrap();
            assert!(!path.exists() && !databases.parent().unwrap().exists());
            assert_eq!(fs::read(rolling.join(DATABASE)).unwrap(), b"live backup");
            assert_eq!(fs::read(profile.join(DATABASE)).unwrap(), b"live");
        }
    }
}
