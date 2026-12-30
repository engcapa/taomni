//! Synthetic ZIP/XML mutations of the checked-in Excel test workbook.
//! No renderer, application profile, plugin or external resource is used.
use super::*;
use std::io::{Cursor, Write};
const SAMPLE: &[u8] =
    include_bytes!("../../../../qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx");
const INVENTORY: &str = "xl/worksheets/sheet2.xml";
const TOTALS: &str = "xl/worksheets/sheet1.xml";
const BOOK: &str = "xl/workbook.xml";
const ACTIVE: &str = "xl/_rels/workbook.xml.rels";

fn sample_target(index: u32) -> Sheet {
    Sheet {
        index,
        name: (if index == 1 { "Totals" } else { "Inventory" }).to_owned(),
    }
}

fn pack(files: &Parts) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes.as_slice()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
fn change(path: &str, old: &str, new: &str) -> Vec<u8> {
    let mut parts = package::open(SAMPLE, &|| true).unwrap();
    let prior = std::str::from_utf8(&parts[path]).unwrap();
    assert!(prior.contains(old), "{path} {old}");
    let updated = prior.replacen(old, new, 1);
    parts.insert(path.to_owned(), Zeroizing::new(updated.into_bytes()));
    pack(&parts)
}
fn read(data: &[u8], sheet: u32, area: &str) -> Result<Vec<Cell>> {
    project(data, &sample_target(sheet), Area::parse(area)?, &|| true)
}

#[test]
fn r691_quarterly_workbook_returns_only_one_explicit_visible_rectangle_with_typed_addresses() {
    let sheets = inspect(SAMPLE, &|| true).unwrap();
    assert_eq!(
        sheets
            .iter()
            .map(|s| (s.index, s.name.as_str()))
            .collect::<Vec<_>>(),
        [(1, "Totals"), (2, "Inventory")]
    );
    let cells = read(SAMPLE, 2, "A1:B2").unwrap();
    assert_eq!(
        cells
            .iter()
            .map(|c| (c.address.as_str(), c.kind, c.value.as_str()))
            .collect::<Vec<_>>(),
        [
            ("A1", Kind::Text, "Region"),
            ("B1", Kind::Text, "Available"),
            ("A2", Kind::Text, "上海"),
            ("B2", Kind::Boolean, "true")
        ]
    );
    let bytes = serde_json::to_string(&cells).unwrap();
    for other in [
        "Totals",
        "Keyboard",
        "Hidden worksheet",
        "Internal",
        "46353",
        "B2*2",
        "C2",
        "Next page",
    ] {
        assert!(!bytes.contains(other));
    }
    let plain = read(SAMPLE, 1, "A1:B3").unwrap();
    assert_eq!(plain[2].value, "Keyboard");
    assert_eq!(plain[3].kind, Kind::Number);
    assert_eq!(plain[3].value, "12");
    assert_eq!(plain[5].value, "8");
    let sparse = read(SAMPLE, 1, "A35:C35").unwrap();
    assert_eq!(sparse[0].kind, Kind::Blank);
    assert_eq!(sparse[1].value, "Next page");
    assert_eq!(sparse[2].kind, Kind::Blank);
    assert_eq!(read(SAMPLE, 1, "M35").unwrap()[0].value, "Beyond L");
    assert!(read(SAMPLE, 1, "A5:B7").is_err());
    assert!(read(SAMPLE, 1, "A1:C2").is_err());
    assert!(read(SAMPLE, 2, "C2").is_err());
    let forged = Sheet {
        index: 3,
        name: "Internal".into(),
    };
    assert!(project(SAMPLE, &forged, Area::parse("A1").unwrap(), &|| true).is_err());
    let wrong = Sheet {
        index: 1,
        name: "Inventory".into(),
    };
    assert!(project(SAMPLE, &wrong, Area::parse("A1").unwrap(), &|| true).is_err());
}

#[test]
fn r691_coordinate_bounds_use_canonical_single_areas_and_never_wrap_across_sheet_edges() {
    for (value, width, height) in [
        ("A1", 1, 1),
        ("Z9:AA10", 2, 2),
        ("XEW1048557:XFD1048576", 8, 20),
        ("A1:H20", 8, 20),
        ("XFD1048576", 1, 1),
    ] {
        let area = Area::parse(value).unwrap();
        assert_eq!((area.width(), area.height()), (width, height));
        assert_eq!(area.start.name(), value.split(':').next().unwrap());
    }
    for bad in [
        "",
        "A0",
        "a1",
        "A01",
        " A1",
        "Z",
        "@A1",
        "$A$1",
        "A1:A1",
        "Sheet!A1:B1",
        "A1,B1",
        "A1:I1",
        "A1:A21",
        "A2:A1",
        "B1:A2",
        "XFE1",
        "A1048577",
        "AAAA1",
        "A1:B2:C3",
        "A1\n",
        "Ａ1",
    ] {
        assert!(Area::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn r691_rejects_unlisted_parts_conflicting_headers_duplicate_central_members_and_high_expansion() {
    let parsed = package::open(SAMPLE, &|| true).unwrap();
    let clean = pack(&parsed);
    assert!(read(&clean, 2, "A1:B2").is_ok());
    for invalid in [
        "xl/vbaProject.bin",
        "xl/worksheets/Sheet2.xml",
        "xl/worksheets/sheet02.xml",
        "xl/worksheets/../styles.xml",
        "xl/externalLinks/externalLink1.xml",
        "xl/connections.xml",
        "xl/macrosheets/sheet1.xml",
        "xl/worksheets/sheet1.xml:extra",
        "xl/shared%53trings.xml",
    ] {
        assert!(!book::supported(invalid), "{invalid}");
        // Write a same-length safe name first. Do not depend on whether
        // this version of the ZIP writer accepts traversal-like names.
        let slot = "x".repeat(invalid.len());
        let mut files = parsed.clone();
        files.insert(slot.clone(), Zeroizing::new(b"unsupported".to_vec()));
        let mut bytes = pack(&files);
        let indices: Vec<_> = bytes
            .windows(slot.len())
            .enumerate()
            .filter_map(|(i, value)| (value == slot.as_bytes()).then_some(i))
            .collect();
        assert_eq!(indices.len(), 2);
        for index in indices {
            bytes[index..index + slot.len()].copy_from_slice(invalid.as_bytes());
        }
        assert!(inspect(&bytes, &|| true).is_err(), "{invalid}");
    }
    for slot in [
        0usize,
        6,
        8,
        14,
        18,
        22,
        26,
        28,
        30,
        SAMPLE.len() - 22,
        SAMPLE.len() - 2,
    ] {
        let mut copy = SAMPLE.to_vec();
        copy[slot] ^= 1;
        assert!(inspect(&copy, &|| true).is_err(), "{slot}");
    }
    let mut alias = SAMPLE.to_vec();
    let label = INVENTORY.as_bytes();
    let indexes = SAMPLE
        .windows(label.len())
        .enumerate()
        .filter_map(|(i, w)| (w == label).then_some(i))
        .collect::<Vec<_>>();
    assert_eq!(indexes.len(), 2);
    for i in indexes {
        alias[i..i + label.len()].copy_from_slice(TOTALS.as_bytes());
    }
    assert!(inspect(&alias, &|| true).is_err());
    let mut oversized = parsed.clone();
    oversized.insert(INVENTORY.into(), Zeroizing::new(vec![b' '; MAX_PART + 1]));
    assert!(package::open(&pack(&oversized), &|| true).is_err());
    let mut inflated = parsed;
    for path in [
        BOOK,
        INVENTORY,
        TOTALS,
        "xl/styles.xml",
        "xl/sharedStrings.xml",
    ] {
        inflated.insert(path.into(), Zeroizing::new(vec![b'a'; MAX_PART]));
    }
    assert!(package::open(&pack(&inflated), &|| true).is_err());
    assert!(inspect(&vec![0; MAX_FILE + 1], &|| true).is_err());
}

#[test]
fn r691_package_types_and_relationships_require_unique_canonical_local_roles_and_visible_sheets() {
    for (file, old, new) in [
        (BOOK, "name=\"Inventory\"", "name=\"totals\""),
        (BOOK, "sheetId=\"2\"", "sheetId=\"1\""),
        (BOOK, "r:id=\"rId2\"", "r:id=\"rId1\""),
        (BOOK, "state=\"hidden\"", "state=\"invalid\""),
        (BOOK, "<sheets>", "<definedNames/><sheets>"),
        (BOOK, "<sheets>", "<sheets xmlns=\"urn:other\">"),
        (ACTIVE, "Id=\"rId2\"", "Id=\"rId1\""),
        (
            ACTIVE,
            "Target=\"styles.xml\"",
            "Target=\"../xl/styles.xml\"",
        ),
        (
            ACTIVE,
            "Target=\"styles.xml\"",
            "Target=\"styles.xml\" TargetMode=\"External\"",
        ),
        (ACTIVE, "worksheets/sheet2.xml", "worksheets/sheet1.xml"),
        (
            ACTIVE,
            "worksheets/sheet2.xml",
            "https://example.invalid/sheet.xml",
        ),
        (ACTIVE, "relationships/worksheet", "relationships/hyperlink"),
        ("_rels/.rels", "xl/workbook.xml", "./xl/workbook.xml"),
        (
            "[Content_Types].xml",
            "spreadsheetml.sheet.main",
            "ms-excel.sheet.macroEnabled.main",
        ),
        (
            "[Content_Types].xml",
            "/xl/worksheets/sheet2.xml",
            "/xl/worksheets/sheet1.xml",
        ),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            "../tables/table1.xml",
            "../../../remote",
        ),
        (TOTALS, "r:id=\"rId1\"", "r:id=\"rId2\""),
        (
            "xl/tables/table1.xml",
            "<autoFilter",
            "<calculatedColumnFormula>2</calculatedColumnFormula><autoFilter",
        ),
    ] {
        assert!(
            inspect(&change(file, old, new), &|| true).is_err(),
            "{file} {new}"
        );
    }
    let hide = change(
        BOOK,
        "name=\"Inventory\"",
        "name=\"Inventory\" state=\"veryHidden\"",
    );
    assert_eq!(inspect(&hide, &|| true).unwrap().len(), 1);
    assert!(read(&hide, 2, "A1").is_err());
}

#[test]
fn r691_hidden_empty_positions_and_collapsed_rows_or_columns_prevent_any_partial_release() {
    for insertion in [
        "<cols><col min=\"3\" max=\"4\" hidden=\"1\"/></cols>",
        "<cols><col min=\"2\" max=\"3\" width=\"0\"/></cols>",
        "<cols><col min=\"1\" max=\"2\"/><col min=\"2\" max=\"3\"/></cols>",
        "<cols><col min=\"2\" max=\"2\" collapsed=\"1\"/></cols>",
        "<sheetProtection/>",
        "<mergeCells><mergeCell ref=\"C1:D1\"/></mergeCells>",
        "<autoFilter ref=\"C1:D2\"/>",
        "<conditionalFormatting/>",
        "<sheetData/>",
    ] {
        let bytes = change(INVENTORY, "<sheetData>", &format!("{insertion}<sheetData>"));
        assert!(read(&bytes, 2, "A1:C1").is_err(), "{insertion}");
    }
    for attr in [
        "hidden=\"1\"",
        "collapsed=\"true\"",
        "ht=\"0\"",
        "outlineLevel=\"1\"",
        "s=\"1\"",
    ] {
        let bytes = change(
            INVENTORY,
            "</sheetData>",
            &format!("<row r=\"3\" {attr}/></sheetData>"),
        );
        assert!(read(&bytes, 2, "A1:B3").is_err(), "{attr}");
        assert!(read(&bytes, 2, "A1:B2").is_ok());
    }
    let bytes = change(
        INVENTORY,
        "defaultRowHeight=\"15\"",
        "defaultRowHeight=\"15\" zeroHeight=\"true\"",
    );
    assert!(read(&bytes, 2, "A1").is_err());
    let bytes = change(
        "xl/styles.xml",
        "<xf numFmtId=\"0\"",
        "<xf numFmtId=\"164\"",
    );
    assert!(read(&bytes, 2, "A1").is_err());
}

#[test]
fn r691_rejects_duplicate_coordinates_invalid_shared_values_or_formulas_bound_outside_selection() {
    for (old, new) in [
        ("r=\"B2\"", "r=\"A2\""),
        ("r=\"B2\"", "r=\"C1\""),
        ("r=\"B2\"", "r=\"B02\""),
        ("<row r=\"2\"", "<row r=\"1\""),
        ("<v>9</v>", "<v>11</v>"),
        ("<v>1</v>", "<v>yes</v>"),
        ("t=\"b\"", "t=\"str\""),
        ("<v>9</v>", "<v>9</v><v>10</v>"),
        ("<v>9</v>", "<f>A1*2</f><v>9</v>"),
        ("<c r=\"A1\"", "<c cm=\"1\" r=\"A1\""),
    ] {
        assert!(
            read(&change(INVENTORY, old, new), 2, "A1:B2").is_err(),
            "{new}"
        );
    }
    for formula in [
        "<f t=\"array\" ref=\"A1:C2\">B2*2</f>",
        "<f t=\"shared\" si=\"1\"/>",
        "<f>HYPERLINK(&quot;file&quot;)</f>",
        "<f>SUM(A1:A3)</f>",
    ] {
        assert!(read(&change(TOTALS, "<f>B2*2</f>", formula), 1, "A1:B2").is_err());
    }
    for body in ["<r><t>rich</t></r>", "<t>=A1</t>", "<t>_x000D_data</t>"] {
        assert!(
            read(
                &change("xl/sharedStrings.xml", "<t>上海</t>", body),
                2,
                "A2"
            )
            .is_err()
        );
    }
}

#[test]
fn r691_safe_inline_and_shared_text_decodes_only_bounded_literals_and_never_resolves_external_entities()
 {
    let input = change(
        INVENTORY,
        "t=\"s\"><v>9</v>",
        "t=\"inlineStr\"><is><t>QA &amp; &#x4E00;</t></is>",
    );
    assert_eq!(read(&input, 2, "A2").unwrap()[0].value, "QA & 一");
    let dangerous = change(
        BOOK,
        "<workbook ",
        "<!DOCTYPE workbook [<!ENTITY external SYSTEM 'file:///never'>]><workbook ",
    );
    assert!(inspect(&dangerous, &|| true).is_err());
    let deep = format!("{}{}", "<d>".repeat(35), "</d>".repeat(35));
    let deep = change(
        "docProps/app.xml",
        "</Properties>",
        &format!("{deep}</Properties>"),
    );
    assert!(inspect(&deep, &|| true).is_err());
    let long = change("xl/sharedStrings.xml", "上海", &"z".repeat(257));
    assert!(read(&long, 2, "A2").is_err());
    let limit = std::cell::Cell::new(0);
    let live = || {
        let checks = limit.get() + 1;
        limit.set(checks);
        checks < 12
    };
    assert!(inspect(SAMPLE, &live).is_err());
    assert_eq!(limit.get(), 12);
    assert!(
        project(
            SAMPLE,
            &sample_target(1),
            Area::parse("A1").unwrap(),
            &|| false
        )
        .is_err()
    );
}
