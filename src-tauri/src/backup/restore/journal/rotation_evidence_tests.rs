//! Private synthetic files only. Actual ACL and restart checks run on hosted Windows.
use super::*;
use crate::backup::control;
use crate::runtime::generation;
use agent_copies::RotationEvidence;

fn interrupt(rolling: &Path, safety: &Path, step: usize) {
    let previous = safety.join("previous-agent");
    if step == 0 {
        return;
    }
    Directory::create(&previous).unwrap();
    for name in MEMBERS.iter().take(step.min(3)) {
        fs::rename(rolling.join(name), previous.join(name)).unwrap();
    }
    if step >= 4 {
        write(&rolling.join(MEMBERS[3]), b"live journal");
    }
    if step == 5 {
        write(&rolling.join(DATABASE), b"live backup");
    }
}

fn reject(profile: &Path, journal: &RestoreJournal) {
    let path = profile.join(JOURNAL_FILE);
    control::write_json(&path, journal).unwrap();
    let original = source::Stamp::capture(&path).unwrap();
    let initial = generation::current(profile).unwrap();
    let before = fs::read(profile.join(DATABASE)).unwrap();
    for _ in 0..2 {
        let error = apply_pending_restore(profile).unwrap_err();
        assert!(
            error.starts_with("Cannot verify the committed Agent rotation"),
            "{error}"
        );
        assert!(!error.contains(profile.to_str().unwrap()));
        assert_eq!(generation::current(profile).unwrap(), initial);
        original.recheck(&path).unwrap();
        assert_eq!(fs::read(profile.join(DATABASE)).unwrap(), before);
    }
}

#[test]
fn r1556_committed_corruption_does_not_rebind_the_generation_or_create_an_archive() {
    for source in [0, 1, 2] {
        let (_tmp, profile) = root();
        let (journal, rolling, safety) = backup_set(&profile);
        write(&profile.join(DATABASE), b"new live");
        let critical = [safety.join("3"), rolling.join(MEMBERS[1]), safety.join("0")];
        let content = fs::read(&critical[source]).unwrap();
        fs::write(&critical[source], vec![b'x'; content.len()]).unwrap();
        reject(&profile, &journal);
        assert!(!safety.join("previous-agent").exists());
        assert_eq!(
            fs::read(rolling.join(DATABASE)).unwrap(),
            b"previous backup"
        );
        fs::write(&critical[source], content).unwrap();
        apply_pending_restore(&profile).unwrap();
        assert_eq!(fs::read(profile.join(DATABASE)).unwrap(), b"new live");
        assert_eq!(fs::read(rolling.join(DATABASE)).unwrap(), b"live backup");
    }
}

#[test]
fn r1556_each_commit_interruption_is_resumable_in_the_original_producer_order() {
    for step in 0..=5 {
        let (_tmp, profile) = root();
        let (journal, rolling, safety) = backup_set(&profile);
        write(&profile.join(DATABASE), b"new live");
        interrupt(&rolling, &safety, step);
        let path = profile.join(JOURNAL_FILE);
        control::write_json(&path, &journal).unwrap();
        let initial = generation::current(&profile).unwrap();
        apply_pending_restore(&profile).unwrap();
        assert!(!path.exists());
        let next = generation::current(&profile).unwrap();
        assert_ne!(initial, next);
        apply_pending_restore(&profile).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), next);
        assert_eq!(fs::read(profile.join(DATABASE)).unwrap(), b"new live");
        assert_eq!(fs::read(rolling.join(DATABASE)).unwrap(), b"live backup");
        assert_eq!(fs::read(rolling.join(MEMBERS[3])).unwrap(), b"live journal");
        let archive = safety.join("previous-agent");
        assert_eq!(
            fs::read(archive.join(DATABASE)).unwrap(),
            b"previous backup"
        );
        assert_eq!(fs::read(archive.join(MEMBERS[2])).unwrap(), b"previous SHM");
    }
}

#[test]
fn r1556_valid_bytes_cannot_authorize_a_skipped_move_or_premature_publication() {
    for step in 0..=3 {
        let (_tmp, profile) = root();
        let (journal, rolling, safety) = backup_set(&profile);
        write(&profile.join(DATABASE), b"new live");
        let archive = safety.join("previous-agent");
        match step {
            0 => {
                Directory::create(&archive).unwrap();
                fs::rename(rolling.join(MEMBERS[1]), archive.join(MEMBERS[1])).unwrap();
            }
            1 => {
                interrupt(&rolling, &safety, 1);
                write(&rolling.join(MEMBERS[3]), b"live journal");
            }
            2 => {
                interrupt(&rolling, &safety, 3);
                write(&rolling.join(DATABASE), b"live backup");
            }
            _ => {
                interrupt(&rolling, &safety, 1);
                fs::write(archive.join(DATABASE), b"replaced").unwrap();
            }
        }
        reject(&profile, &journal);
        assert_eq!(archive.join(DATABASE).exists(), step != 0);
        assert_eq!(rolling.join(MEMBERS[3]).exists(), step == 1);
    }
}

#[test]
fn r1556_pin_the_three_families_and_absences_through_publication() {
    for stage in 0..5 {
        let (_tmp, profile) = root();
        let (journal, rolling, safety) = backup_set(&profile);
        interrupt(&rolling, &safety, 1);
        let witness = RotationEvidence::capture(&profile, &journal)
            .unwrap()
            .unwrap();
        witness.check().unwrap();
        assert!(witness.check_published(&profile, &journal).is_err());
        let path = match stage {
            0 => safety.join("3"),
            1 => rolling.join(MEMBERS[1]),
            2 => safety.join("previous-agent").join(DATABASE),
            3 => safety.join("1"),
            _ => {
                agent_copies::finish(&profile, &journal).unwrap();
                witness.check_published(&profile, &journal).unwrap();
                safety.join("0")
            }
        };
        if path.exists() {
            let bytes = fs::read(&path).unwrap();
            fs::rename(&path, path.with_extension("removed")).unwrap();
            write(&path, &bytes);
        } else {
            write(&path, b"unexpected");
        }
        assert!(witness.check().is_err());
        if stage == 4 {
            assert!(witness.check_published(&profile, &journal).is_err());
        }
    }
}

#[test]
fn r1556_a_first_rotation_has_no_retired_primary_or_inferred_sidecars() {
    let (_tmp, profile) = root();
    let (mut journal, rolling, safety) = backup_set(&profile);
    for name in &MEMBERS[..3] {
        fs::remove_file(rolling.join(name)).unwrap();
    }
    let folder = Directory::open(&rolling).unwrap();
    journal.agent_copies =
        Some(agent_copies::Rotation::capture(&safety, &rolling, &folder).unwrap());
    let witness = RotationEvidence::capture(&profile, &journal)
        .unwrap()
        .unwrap();
    witness.check().unwrap();
    assert!(!safety.join("previous-agent").exists());
    agent_copies::finish(&profile, &journal).unwrap();
    witness.check_published(&profile, &journal).unwrap();
    assert!(!safety.join("previous-agent").join(DATABASE).exists());
}
