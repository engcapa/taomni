//! Source identity must survive each material reread, even if the
//! spelling, text, modified time and final inode still match.
use super::source::Source;
use std::{fs, path::PathBuf};

fn project() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("project");
    let profile = base.join("private");
    let chosen = root.join("src/lib/part.rs");
    fs::create_dir_all(chosen.parent().unwrap()).unwrap();
    fs::create_dir(&profile).unwrap();
    fs::write(&chosen, "pub fn answer() -> u32 { 32 }\n").unwrap();
    (tmp, root, profile, chosen)
}

#[test]
fn r1431_substituting_an_ancestor_without_replacing_the_selected_file_revokes_disclosure() {
    let (_tmp, root, profile, file) = project();
    let (approved, text) = Source::capture(&root, &profile, &file, 1).unwrap();
    let parent = file.parent().unwrap();
    fs::rename(root.join("src"), root.join("aside")).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::rename(root.join("aside/lib"), parent).unwrap();
    let (fresh, same) = Source::capture(&root, &profile, &file, 1).unwrap();
    assert_eq!(text.as_str(), same.as_str());
    assert_eq!(approved.identity, fresh.identity);
    assert_eq!(approved.digest, fresh.digest);
    assert_eq!(approved.relative, fresh.relative);
    assert_eq!(approved.root_id, fresh.root_id);
    assert_ne!(approved.evidence(), fresh.evidence());
    assert!(approved.read(&root, &profile, 1).is_err());
    assert_eq!(
        fresh.read(&root, &profile, 1).unwrap().as_str(),
        text.as_str()
    );
}

#[cfg(unix)]
#[test]
fn r1431_rewritten_original_bytes_and_modified_time_are_not_a_fresh_consent() {
    use std::os::unix::fs::MetadataExt;
    let (_tmp, root, profile, file) = project();
    let (approved, text) = Source::capture(&root, &profile, &file, 1).unwrap();
    let initial = fs::metadata(&file).unwrap();
    let modified = initial.modified().unwrap();
    let changed = |m: &fs::Metadata| (m.ctime(), m.ctime_nsec());
    for _ in 0..20 {
        fs::write(&file, "A different body").unwrap();
        fs::write(&file, text.as_bytes()).unwrap();
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        if changed(&fs::metadata(&file).unwrap()) != changed(&initial) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let current = fs::metadata(&file).unwrap();
    assert_eq!(initial.ino(), current.ino());
    assert_eq!(initial.modified().unwrap(), current.modified().unwrap());
    assert_ne!(changed(&initial), changed(&current));
    assert_eq!(fs::read_to_string(&file).unwrap(), text.as_str());
    let (fresh, _) = Source::capture(&root, &profile, &file, 1).unwrap();
    assert_ne!(approved.evidence(), fresh.evidence());
    assert!(approved.read(&root, &profile, 1).is_err());
}

#[test]
fn r1431_unrelated_project_updates_do_not_change_the_reviewed_file() {
    let (_tmp, root, profile, file) = project();
    let (approved, text) = Source::capture(&root, &profile, &file, 1).unwrap();
    fs::write(root.join("src/lib/unrelated.rs"), "A separate public file").unwrap();
    assert_eq!(
        approved.read(&root, &profile, 1).unwrap().as_str(),
        text.as_str()
    );
    assert!(
        approved
            .read_bounded(&root, &profile, 1, text.len() - 1)
            .is_err()
    );
    assert_eq!(
        approved
            .read_bounded(&root, &profile, 1, text.len())
            .unwrap()
            .as_str(),
        text.as_str()
    );
}

#[test]
fn r1431_recall_offline_and_reparse_entries_cannot_be_loaded_as_local_files_or_parents() {
    use super::source::{LIMIT, eligible};
    use crate::orchestration::picker_input::local_folder;
    for attributes in [0, 0x20, 0x80, 0x21] {
        assert!(eligible(1, attributes));
        assert!(eligible(LIMIT as u64, attributes));
        assert!(!eligible(0, attributes));
        assert!(!eligible(LIMIT as u64 + 1, attributes));
        assert!(!eligible(1, attributes | 0x10));
        assert!(!local_folder(attributes));
        assert!(local_folder(attributes | 0x10));
        for flag in [0x400, 0x1000, 0x40000, 0x400000] {
            assert!(!eligible(1, attributes | flag));
            assert!(!local_folder(attributes | 0x10 | flag));
        }
    }
}

#[cfg(unix)]
#[test]
fn r1431_walk_binds_root_then_every_directory_on_the_way_to_the_open_descriptor() {
    use crate::orchestration::{
        directory_identity::directory_id, picker_input::local_project_input,
    };
    let (_tmp, root, _profile, file) = project();
    let expected = [root.clone(), root.join("src"), root.join("src/lib")]
        .map(|dir| directory_id(&dir).unwrap());
    let (held, actual) = local_project_input(&root, &file, super::source::eligible).unwrap();
    assert_eq!(actual, expected);
    assert!(held.file.metadata().unwrap().is_file());
    fs::rename(root.join("src"), root.join("moved")).unwrap();
    std::os::unix::fs::symlink(root.join("moved"), root.join("src")).unwrap();
    assert!(local_project_input(&root, &file, super::source::eligible).is_err());
}
