//! In-memory ZIP mutations and the repository's actual DOCX fixture.
use super::*;
use std::io::{Cursor, Write};
const SAMPLE: &[u8] =
    include_bytes!("../../../../../qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx");
const ACTIVE: &str = "word/_rels/document.xml.rels";
const STYLE: &str = "word/styles.xml";
const TYPES: &str = "[Content_Types].xml";
const TAB: &str = r#"<w:tbl><w:tblGrid><w:gridCol w:w="1200"/><w:gridCol w:w="1200"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>Alpha</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl>"#;

fn pack(files: &Parts) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in files {
        zip.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(content.as_slice()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
fn sample_parts(body: &str) -> Parts {
    let mut parts = Parts::new();
    let mut add = |name: &str, data: String| {
        parts.insert(name.to_owned(), Zeroizing::new(data.into_bytes()));
    };
    add(
        TYPES,
        format!(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
        <Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
        <Override PartName="/{MAIN_PATH}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
        <Override PartName="/{STYLE}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#
        ),
    );
    let link = |target: &str, role: &str| {
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/{role}" Target="{target}"/></Relationships>"#
        )
    };
    add("_rels/.rels", link(MAIN_PATH, "officeDocument"));
    add(ACTIVE, link("styles.xml", "styles"));
    add(STYLE, format!(r#"<w:styles xmlns:w="{WORD}"/>"#));
    add(
        MAIN_PATH,
        format!(r#"<w:document xmlns:w="{WORD}"><w:body>{body}</w:body></w:document>"#),
    );
    parts
}
fn changed(path: &str, old: &str, new: &str) -> Vec<u8> {
    let mut parts = sample_parts(TAB);
    let raw = std::str::from_utf8(&parts[path]).unwrap();
    assert!(raw.contains(old));
    let value = raw.replacen(old, new, 1);
    parts.insert(path.to_owned(), Zeroizing::new(value.into_bytes()));
    pack(&parts)
}
fn cells(bytes: &[u8], index: usize, range: &str) -> Result<Vec<Cell>> {
    let options = inspect(bytes, &|| true)?;
    project(bytes, options[index], Area::parse(range)?, &|| true)
}

#[test]
fn r936_real_docx_lists_only_dimensions_and_projects_only_the_authorized_cells() {
    let meta = inspect(SAMPLE, &|| true).unwrap();
    assert_eq!(
        serde_json::to_value(&meta).unwrap(),
        serde_json::json!([{"index":1,"rows":2,"columns":2}])
    );
    let chosen = cells(SAMPLE, 0, "B1:B2").unwrap();
    assert_eq!(
        chosen
            .iter()
            .map(|c| (c.address.as_str(), c.kind, c.value.as_str()))
            .collect::<Vec<_>>(),
        [("B1", Kind::Text, "Status"), ("B2", Kind::Text, "Ready")]
    );
    let value = serde_json::to_string(&chosen).unwrap();
    for hidden in [
        "Planning",
        "Task",
        "Pilot",
        "Internal review",
        "Owner approval",
        "planning-notes.docx",
    ] {
        assert!(!value.contains(hidden));
    }
    for wrong in [
        Table {
            index: 2,
            ..meta[0]
        },
        Table { rows: 3, ..meta[0] },
        Table {
            columns: 3,
            ..meta[0]
        },
    ] {
        assert!(project(SAMPLE, wrong, Area::parse("A1").unwrap(), &|| true).is_err());
    }
    assert!(super::super::inspect(SAMPLE, &|| true).is_err());
    let workbook =
        include_bytes!("../../../../../qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx");
    assert!(inspect(workbook, &|| true).is_err());
}

#[test]
fn r936_docx_distinguishes_physical_tables_empty_cells_and_split_literal_runs() {
    let other = TAB.replace(
        "Alpha",
        r#"研&amp;</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>发"#,
    );
    let bytes = pack(&sample_parts(&format!("{TAB}<w:p/>{other}")));
    let values = cells(&bytes, 1, "A1:B1").unwrap();
    assert_eq!(values[0].value, "研&发");
    assert_eq!(values[1].value, "");
    assert!(values[1].kind == Kind::Blank);
    assert_eq!(cells(&bytes, 0, "A1").unwrap()[0].value, "Alpha");
    for bad in ["B1", "B2", "A1:C1", "A0", "a1", "A1:B2", "B1:A1", "A1:A1"] {
        assert!(cells(&bytes, 0, bad).is_err(), "{bad}");
    }
    assert!(inspect(&pack(&sample_parts("")), &|| true).is_err());
    assert!(inspect(&pack(&sample_parts(&TAB.repeat(8))), &|| true).is_ok());
    assert!(inspect(&pack(&sample_parts(&TAB.repeat(9))), &|| true).is_err());
}

#[test]
fn r936_docx_fails_whole_document_on_hidden_revised_merged_dynamic_or_nested_data() {
    for bad in [
        "<w:gridSpan/>",
        "<w:vMerge/>",
        "<w:hMerge/>",
        "<w:bidiVisual/>",
        "<w:trHeight/>",
        "<w:sdt/>",
        "<w:vanish/>",
        "<w:webHidden/>",
        "<w:del/>",
        "<w:ins/>",
        "<w:instrText/>",
        "<w:fldSimple/>",
        "<w:fldChar/>",
        "<w:hyperlink/>",
        "<w:altChunk/>",
        "<w:tcPrChange/>",
        TAB,
    ] {
        let second = TAB.replace("<w:p/>", &format!("<w:p>{bad}</w:p>"));
        let bytes = pack(&sample_parts(&format!("{TAB}{second}")));
        assert!(
            project(
                &bytes,
                Table {
                    index: 1,
                    columns: 2,
                    rows: 1
                },
                Area::parse("A1").unwrap(),
                &|| true
            )
            .is_err(),
            "{bad}"
        );
    }
    for wrong in [
        TAB.replace("<w:tc><w:p/></w:tc>", ""),
        TAB.replace("<w:p/>", "<w:p/><w:p/>"),
        TAB.replace("1200", "0"),
        TAB.replace("<w:tr>", "<w:tr><w:trPr/>"),
        TAB.replace("<w:tblGrid>", "<w:tblGrid/><w:tblGrid>"),
    ] {
        assert!(inspect(&pack(&sample_parts(&wrong)), &|| true).is_err());
    }
    for hidden in [
        "vanish",
        "webHidden",
        "specVanish",
        "hidden",
        "trackRevisions",
        "dataBinding",
    ] {
        let style = changed(STYLE, "/>", &format!("><w:{hidden}/></w:styles>"));
        assert!(inspect(&style, &|| true).is_err());
    }
}

#[test]
fn r936_docx_rejects_competing_namespaces_external_bindings_duplicate_targets_and_orphans() {
    for (path, old, new) in [
        (
            TYPES,
            "wordprocessingml.document.main+xml",
            "macroEnabled.main+xml",
        ),
        (
            TYPES,
            "</Types>",
            r#"<Default Extension="xml" ContentType="application/xml"/></Types>"#,
        ),
        (ACTIVE, "styles.xml", "../word/styles.xml"),
        (ACTIVE, "styles.xml", "https://invalid.test/x"),
        (ACTIVE, "styles.xml", "sty%6ces.xml"),
        (
            ACTIVE,
            "<Relationship Id",
            r#"<Relationship TargetMode="External" Id"#,
        ),
        (ACTIVE, "rId1", "rId01"),
        (ACTIVE, "/styles\"", "/image\""),
        ("_rels/.rels", MAIN_PATH, "word/styles.xml"),
        (
            MAIN_PATH,
            "<w:tbl>",
            r#"<w:tbl xmlns:w="https://invalid.test/">"#,
        ),
        (
            MAIN_PATH,
            "<w:document ",
            r#"<w:document xml:base="https://invalid.test/" "#,
        ),
        (MAIN_PATH, "<w:document ", "<!DOCTYPE a><w:document "),
        (MAIN_PATH, "Alpha", "&external;"),
    ] {
        assert!(
            inspect(&changed(path, old, new), &|| true).is_err(),
            "{path} {old}"
        );
    }
    for id in ["rId1", "rId2"] {
        let duplicated = format!(
            r#"<Relationship Id="{id}" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#
        );
        assert!(inspect(&changed(ACTIVE, "</Relationships>", &duplicated), &|| true).is_err());
    }
    for bad in [
        "word/settings.xml",
        "word/Document.xml",
        "word/../word/document.xml",
        "word/vbaProject.bin",
        "word/media/image.xml",
        "customXml/item1.xml",
        "word/header1.xml",
    ] {
        let mut files = sample_parts(TAB);
        files.insert(bad.into(), Zeroizing::new(b"<x/>".to_vec()));
        assert!(inspect(&pack(&files), &|| true).is_err(), "{bad}");
    }
}

#[test]
fn r936_docx_bounds_expansion_and_rechecks_every_header_before_reading() {
    let bytes = pack(&sample_parts(TAB));
    let mut wrong = bytes.clone();
    wrong[30] ^= 1;
    assert!(inspect(&wrong, &|| true).is_err());
    let central = bytes.windows(4).position(|s| s == b"PK\x01\x02").unwrap();
    for offset in [6, 8, 20, 24, 30, 34, 42, 46] {
        let mut changed = bytes.clone();
        changed[central + offset] ^= 1;
        assert!(inspect(&changed, &|| true).is_err());
    }
    assert!(inspect(&vec![1; MAX_FILE + 1], &|| true).is_err());
    let mut files = sample_parts(TAB);
    files.insert(STYLE.into(), Zeroizing::new(vec![b' '; MAX_PART + 1]));
    assert!(pack(&files).len() < MAX_FILE);
    assert!(inspect(&pack(&files), &|| true).is_err());
    assert!(inspect(&changed(MAIN_PATH, "Alpha", &"a".repeat(257)), &|| true).is_err());
    for invalid in ["=1+1", "+CMD", "_x0000_", " A", "&#13;", "   "] {
        assert!(
            inspect(&changed(MAIN_PATH, "Alpha", invalid), &|| true).is_err(),
            "{invalid}"
        );
    }
    let deep = format!("{}x{}", "<w:p>".repeat(36), "</w:p>".repeat(36));
    assert!(inspect(&pack(&sample_parts(&format!("{deep}{TAB}"))), &|| true).is_err());
}

#[test]
fn r936_docx_exact_selection_size_and_mid_parse_revocation_never_return_partial_results() {
    let value = "a".repeat(256);
    let row = format!(
        "<w:tr>{}</w:tr>",
        format!("<w:tc><w:p><w:r><w:t>{value}</w:t></w:r></w:p></w:tc>").repeat(8)
    );
    let body = |n| {
        format!(
            "<w:tbl><w:tblGrid>{}</w:tblGrid>{}</w:tbl>",
            r#"<w:gridCol w:w="600"/>"#.repeat(8),
            row.repeat(n)
        )
    };
    let bytes = pack(&sample_parts(&body(22)));
    assert_eq!(cells(&bytes, 0, "A1:H8").unwrap().len(), 64);
    assert!(cells(&bytes, 0, "A1:H9").is_err());
    assert!(cells(&bytes, 0, "A1:H21").is_err());
    assert!(inspect(&pack(&sample_parts(&body(257))), &|| true).is_err());
    let ticks = std::cell::Cell::new(0usize);
    let run = |limit| {
        project(
            &bytes,
            Table {
                index: 1,
                rows: 22,
                columns: 8,
            },
            Area::parse("A1").unwrap(),
            &|| {
                ticks.set(ticks.get() + 1);
                ticks.get() <= limit
            },
        )
    };
    run(usize::MAX).unwrap();
    let max = ticks.get();
    for limit in [0, 2, max / 2, max - 1] {
        ticks.set(0);
        assert!(run(limit).is_err());
    }
}
