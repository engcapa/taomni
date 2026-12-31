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

fn replace_copy(path: &Path) {
    let bytes = fs::read(path).unwrap();
    fs::rename(path, path.with_extension("preserved")).unwrap();
    write(path, &bytes);
}

#[test]
fn r1606_cannot_replace_a_retired_or_published_member_between_capture_and_resume() {
    for old in [true, false] {
        let (_tmp, profile) = root();
        let (journal, rolling, safety) = backup_set(&profile);
        interrupt(&rolling, &safety, 4);
        let witness = RotationEvidence::capture(&profile, &journal)
            .unwrap()
            .unwrap();
        let member = if old {
            safety.join("previous-agent").join(DATABASE)
        } else {
            rolling.join(MEMBERS[3])
        };
        replace_copy(&member);
        assert!(witness.finish(&profile, &journal, || Ok(())).is_err());
        assert!(!rolling.join(DATABASE).exists());
        assert!(member.with_extension("preserved").exists());
    }
}

#[test]
fn r1607_every_control_failure_stops_before_the_next_change_and_preserves_a_resumable_prefix() {
    // Before archive creation, three moves, two publications and final verification.
    for stop in 0..=6 {
        let (_tmp, profile) = root();
        let (journal, rolling, safety) = backup_set(&profile);
        let archive = safety.join("previous-agent");
        let mut checks = 0;
        let stopped = agent_copies::finish_checked(&profile, &journal, || {
            let index = checks;
            checks += 1;
            if index == stop {
                Err("withdrawn".into())
            } else {
                Ok(())
            }
        });
        assert!(stopped.is_err());
        assert_eq!(checks, stop + 1);
        assert_eq!(archive.exists(), stop >= 1);
        for (index, name) in MEMBERS.iter().take(3).enumerate() {
            let moved = stop >= index + 2;
            assert_eq!(archive.join(name).exists(), moved);
            assert_eq!(
                rolling.join(name).exists(),
                !moved || (index == 0 && stop == 6)
            );
        }
        assert_eq!(rolling.join(MEMBERS[3]).exists(), stop >= 5);
        assert_eq!(fs::read(safety.join("0")).unwrap(), b"live backup");
        let finished = agent_copies::finish_checked(&profile, &journal, || Ok(())).unwrap();
        agent_copies::check_finished(&finished).unwrap();
        assert_eq!(fs::read(rolling.join(DATABASE)).unwrap(), b"live backup");
    }
}

#[test]
fn r1607_recheck_moved_files_and_vacancies_even_when_the_new_bytes_match() {
    for stage in 0..4 {
        let (_tmp, profile) = root();
        let (journal, rolling, safety) = backup_set(&profile);
        let archive = safety.join("previous-agent");
        let mut checks = 0;
        let stop = [2, 4, 5, 5][stage];
        let result = agent_copies::finish_checked(&profile, &journal, || {
            let index = checks;
            checks += 1;
            if index == stop {
                match stage {
                    0 => replace_copy(&archive.join(DATABASE)),
                    1 => write(&rolling.join(MEMBERS[3]), b"live journal"),
                    2 => replace_copy(&rolling.join(MEMBERS[3])),
                    _ => replace_copy(&safety.join("0")),
                }
            }
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(checks, stop + 1);
        assert!(!rolling.join(DATABASE).exists());
        assert_eq!(rolling.join(MEMBERS[1]).exists(), stage == 0);
        assert_eq!(
            fs::read(archive.join(DATABASE)).unwrap(),
            b"previous backup"
        );
    }
}

#[test]
fn r1608_a_full_digest_match_is_not_cleanup_authority_after_replacement() {
    for stage in 0..6 {
        let (_tmp, profile) = root();
        let (journal, rolling, safety) = backup_set(&profile);
        let start = RotationEvidence::capture(&profile, &journal).unwrap();
        assert!(agent_copies::check_finished(&start).is_err());
        let finished = agent_copies::finish_checked(&profile, &journal, || Ok(())).unwrap();
        agent_copies::check_finished(&finished).unwrap();
        let archive = safety.join("previous-agent");
        match stage {
            0 => replace_copy(&archive.join(MEMBERS[1])),
            1 => replace_copy(&rolling.join(DATABASE)),
            2 => replace_copy(&safety.join("3")),
            3 => write(&archive.join(MEMBERS[3]), b"unexpected"),
            4 => write(&rolling.join(MEMBERS[1]), b"unexpected"),
            _ => write(&safety.join("2"), b"unexpected"),
        }
        assert!(agent_copies::check_finished(&finished).is_err());
        assert_eq!(fs::read(rolling.join(DATABASE)).unwrap(), b"live backup");
        assert_eq!(fs::read(safety.join("0")).unwrap(), b"live backup");
    }
}

#[test]
fn r1608_publication_must_match_the_installed_object_before_releasing_the_writer() {
    let (_tmp, profile) = root();
    let path = profile.join(DATABASE);
    write(&path, b"same");
    let original = fs::File::open(&path).unwrap();
    let other = profile.join("different");
    write(&other, b"same");
    assert!(RotationEvidence::published_file(&other, original.try_clone().unwrap()).is_err());
    assert!(RotationEvidence::published_file(&path, original).is_ok());
}
