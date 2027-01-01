//! ZIP integrity must hold for unselected entries too. Exercise ordinary
//! writer output and coherent central/local forgery, not just parse errors.
use super::*;
use crate::viewer::workbook_projection::checked_inventory;

fn accepted(raw: &[u8]) -> bool {
    checked_inventory(raw, |_| true, &|| true).is_ok()
}
fn directory(raw: &[u8]) -> usize {
    let end = raw.len() - 22;
    assert_eq!(&raw[end..end + 4], b"PK\x05\x06");
    u32::from_le_bytes(raw[end + 16..end + 20].try_into().unwrap()) as usize
}
fn patch_size(raw: &mut [u8], offset: usize, n: usize) {
    raw[offset..offset + 4].copy_from_slice(&u32::try_from(n).unwrap().to_le_bytes());
}
fn both(raw: &mut [u8], n: usize, size: usize) {
    let central = directory(raw);
    patch_size(raw, n, size);
    patch_size(raw, central + n + 2, size);
}
#[test]
fn r1166_archive_bounded_streams_require_complete_crc_exact_end_and_ordinary_attributes() {
    for mode in [Stored, Deflated] {
        let raw = package(&[("entry.md", CONTENTS)], mode);
        assert!(accepted(&raw));
        let central = directory(&raw);
        for (at, mask) in [
            (0, 32),
            (30, 1),
            (28, 1),
            (8, 3),
            (central + 5, 0x80),
            (central + 30, 1),
            (central + 32, 1),
            (central + 34, 1),
            (central + 36, 2),
            (central + 38, 2),
            (central + 38, 0x10),
            (central + 39, 4),
            (central + 40, 1),
            (central + 41, 0x20),
            (central + 42, 1),
            (raw.len() - 2, 1),
        ] {
            let mut bytes = raw.clone();
            bytes[at] ^= mask;
            assert!(!accepted(&bytes), "offset {at} mask {mask}");
        }
        for (at, mask) in [(4, 128), (6, 1), (6, 8), (8, 2), (14, 1)] {
            let mut bytes = raw.clone();
            bytes[at] ^= mask;
            bytes[central + at + 2] ^= mask;
            assert!(!accepted(&bytes), "both {at} mask {mask}");
        }
        for n in [0, CONTENTS.len() - 1, CONTENTS.len() + 1, 2_097_153] {
            let mut bytes = raw.clone();
            both(&mut bytes, 22, n);
            assert!(!accepted(&bytes));
        }
        let mut bytes = raw.clone();
        bytes[38] ^= 1;
        assert!(!accepted(&bytes));
        // Correct offsets and compressed lengths should still not permit
        // trailing data after a stored member or a complete DEFLATE stream.
        let mut tail = raw.clone();
        let size = central - 38;
        tail.insert(central, 0x42);
        let end = tail.len() - 22;
        patch_size(&mut tail, end + 16, central + 1);
        both(&mut tail, 18, size + 1);
        assert!(!accepted(&tail));
        let mut short = raw.clone();
        short.remove(central - 1);
        let end = short.len() - 22;
        patch_size(&mut short, end + 16, central - 1);
        both(&mut short, 18, size - 1);
        assert!(!accepted(&short));
    }
}

#[test]
fn r1166_archive_limits_actual_output_member_count_and_cancellation_between_chunks() {
    let records = (0..65)
        .map(|i| format!("file{i:02}.md"))
        .collect::<Vec<_>>();
    let refs = records
        .iter()
        .map(|name| (name.as_str(), b"a".as_slice()))
        .collect::<Vec<_>>();
    assert!(accepted(&package(&refs[..64], Stored)));
    assert!(!accepted(&package(&refs, Stored)));
    let large = vec![b'a'; 2_097_152];
    let groups = records[..5]
        .iter()
        .map(|name| (name.as_str(), large.as_slice()))
        .collect::<Vec<_>>();
    let accepted_group = package(&groups[..4], Deflated);
    assert!(accepted(&accepted_group));
    assert!(!accepted(&package(&groups, Deflated)));
    let budget = std::cell::Cell::new(0);
    assert!(
        checked_inventory(&accepted_group, |_| true, &|| {
            budget.set(budget.get() + 1);
            budget.get() < 6
        })
        .is_err()
    );
    assert_eq!(budget.get(), 6);
    let mut lie = package(&groups[..1], Deflated);
    both(&mut lie, 22, 1);
    assert!(!accepted(&lie));
}

#[test]
fn r1166_archive_rejects_aliasing_overlaid_and_unlisted_local_entries() {
    let raw = fixture(b"unapproved");
    let central = directory(&raw);
    let second = central + 46 + "docs/status.json".len();
    let mut bytes = raw.clone();
    patch_size(&mut bytes, second + 42, 0);
    assert!(!accepted(&bytes));
    let mut bytes = raw.clone();
    // Drop a central record, retaining a complete unlisted local member.
    let width = 46 + "docs/status.json".len();
    bytes.drain(central..second);
    let end = bytes.len() - 22;
    bytes[end + 8] = 2;
    bytes[end + 10] = 2;
    patch_size(&mut bytes, end + 12, end - central);
    assert_eq!(raw.len() - bytes.len(), width);
    assert!(!accepted(&bytes));
    let mut bytes = package(&[("a.md", b"x"), ("b.md", b"y")], Stored);
    let second = directory(&bytes) + 50;
    bytes[35 + 30] = b'a';
    bytes[second + 46] = b'a';
    assert!(!accepted(&bytes));
    assert!(!accepted(&package(
        &[("a.md", b"x"), ("A.md", b"x")],
        Stored
    )));
}

#[tokio::test]
async fn r1166_archive_refuses_private_ambiguous_or_unapproved_names_before_exposing_any_row() {
    let mut doc = local();
    for bad in [
        "A.txt",
        "docs/other.md",
        "1/2/3/4/5.md",
        "notes.cmd",
        "other.zip",
        "AUTH.csv",
        "id_rsa.txt",
        "shadow.md",
        "passcode.json",
        "reset-token.md",
        "private.md",
        "keys.xml",
        "COM1.txt",
        "NUL.csv",
        "20261231.md",
        "a.b.css",
        "a-b-.md",
        "x%20y.txt",
        "api_key.md",
        "a.BAK",
        "long-directory/long-note.md",
        "tenant@private.test",
        "report.MD",
        "foo:bar.txt",
    ] {
        sample(
            &doc.file,
            &package(
                &[("a.txt", b"x"), ("Docs/readme.md", b"y"), (bad, b"x")],
                Stored,
            ),
        );
        assert!(choose(&doc).is_err(), "{bad}");
        doc.context = fresh();
    }
    let mut raw = package(&[("alpha.md", b"y")], Stored);
    let central = directory(&raw);
    for name in [
        "../x1.md",
        "/abcd.md",
        ".abcd.md",
        "a//bb.md",
        "a\\bbb.md",
        "a\nbbb.md",
    ] {
        raw[30..38].copy_from_slice(name.as_bytes());
        raw[central + 46..central + 54].copy_from_slice(name.as_bytes());
        sample(&doc.file, &raw);
        assert!(choose(&doc).is_err());
        doc.context = fresh();
    }
    sample(
        &doc.file,
        &package(&[("pass.md", b"x"), ("word.md", b"x")], Stored),
    );
    let chosen = choose(&doc).unwrap();
    assert!(review(&doc, &chosen, json!([1, 2])).is_err());
    doc.context = fresh();
    sample(&doc.file, SAMPLE);
    assert!(choose(&doc).is_err());
    for file in ["planning.ZIP", "private.zip", "token.zip", "plan.docx"] {
        doc.context = fresh();
        doc.file = doc.file.with_file_name(file);
        sample(&doc.file, &fixture(b"unapproved"));
        assert!(choose(&doc).is_err());
    }
    assert_eq!(rows(&doc), json!([]));
}

fn with_explicit_parent() -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_directory("docs/", SimpleFileOptions::default())
        .unwrap();
    for (path, body) in [
        ("docs/status.json", b"{}".as_slice()),
        ("README.md", CONTENTS),
        ("catalog.csv", b"unapproved".as_slice()),
    ] {
        writer
            .start_file(
                path,
                SimpleFileOptions::default().compression_method(Deflated),
            )
            .unwrap();
        writer.write_all(body).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[tokio::test]
async fn r2445_a_verified_parent_is_neither_selectable_nor_delivered_to_the_worker() {
    let doc = local();
    sample(&doc.file, &with_explicit_parent());
    // ready() verifies the entire digest and exactly three file rows,
    // reviewing only sorted file numbers 1 and 3.
    let (_, id) = ready(&doc).await;
    assert_eq!(claim(&doc, &id).result.unwrap(), expected(&id));
    assert!(!claim(&doc, &id).ok);
    redacted(&rows(&doc));
}

#[tokio::test]
async fn r2445_adding_only_a_parent_after_review_invalidates_the_original_approval() {
    let doc = local();
    let view = preview(&doc);
    sample(&doc.file, &with_explicit_parent());
    assert!(call(&doc, consent(&view)).is_err());
    assert_eq!(rows(&doc), json!([]));
}
