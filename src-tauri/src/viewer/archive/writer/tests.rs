use super::*;
use crate::viewer::archive::stage::Target;
use crate::viewer::archive::{extract, list};
use crate::viewer::paths::display;
use std::fs;

fn path(path: &Path) -> String {
    display(path)
}

fn create(format: Format, member: &Path, output: &Path) -> Request {
    Request {
        source: None,
        additions: vec![path(member)],
        removals: Vec::new(),
        destination: path(output),
        format,
    }
}

fn publish_copy(
    request: Request,
    cancel: &ReadCancellation,
    advance: impl FnMut(Phase, Option<&str>, u64) -> Result<(), String>,
    before_publish: impl FnOnce(),
) -> Result<String, String> {
    let destination = request.destination()?;
    let target = Target::new(&display(destination.parent().unwrap()))?;
    let (_guard, stamp) = Stage::allocate(&target)?;
    let stage = Stage::open(&target, &stamp)?;
    let name = destination.file_name().unwrap().to_str().unwrap();
    let candidate = build_candidate(&request, &stage, name, cancel, advance)?;
    before_publish();
    stage.publish(&target, &stamp, &candidate.relative, &candidate.publication)
}

#[test]
fn creates_and_edits_an_independent_archive_for_both_formats() {
    for format in [Format::Zip, Format::SevenZip] {
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("first.txt");
        let added = root.path().join("second.txt");
        fs::write(&input, b"first member").unwrap();
        fs::write(&added, "独立副本").unwrap();
        let first = root.path().join(format!("original.{}", format.extension()));
        let updated = root.path().join(format!("updated.{}", format.extension()));
        let cancel = ReadCancellation::new();
        publish_copy(
            create(format, &input, &first),
            &cancel,
            |_, _, _| Ok(()),
            || {},
        )
        .unwrap();
        let original = fs::read(&first).unwrap();
        let members = list(&path(&first)).unwrap();
        assert_eq!(members[0].name, "first.txt");
        let mut request = create(format, &added, &updated);
        request.source = Some(path(&first));
        request.removals = members;
        publish_copy(request, &cancel, |_, _, _| Ok(()), || {}).unwrap();
        let target = root.path().join("extracted");
        fs::create_dir(&target).unwrap();
        let folder = extract(&path(&updated), &path(&target), None).unwrap();
        assert_eq!(
            fs::read(Path::new(&folder).join("second.txt")).unwrap(),
            "独立副本".as_bytes()
        );
        assert!(!Path::new(&folder).join("first.txt").exists());
        assert_eq!(fs::read(&first).unwrap(), original);
        assert!(!fs::read_dir(root.path()).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".taomni-extract-")
        }));
    }
}

#[test]
fn cancellation_and_collisions_do_not_publish_a_candidate() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("notice.txt");
    fs::write(&input, b"archive member").unwrap();
    let output = root.path().join("notice.zip");
    let cancel = ReadCancellation::new();
    let result = publish_copy(
        create(Format::Zip, &input, &output),
        &cancel,
        |phase, _, _| {
            if phase == Phase::Verifying {
                cancel.cancel();
            }
            Ok(())
        },
        || {},
    );
    assert!(result.is_err());
    assert!(!output.exists());
    let result = publish_copy(
        create(Format::Zip, &input, &output),
        &ReadCancellation::new(),
        |_, _, _| Ok(()),
        || fs::write(&output, b"other writer").unwrap(),
    );
    assert!(result.is_err());
    assert_eq!(fs::read(&output).unwrap(), b"other writer");
}
