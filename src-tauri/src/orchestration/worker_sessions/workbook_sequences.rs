//! Read only disposable copies of the public sample, without a DB, picker,
//! real Worker lease, or IPC. Verify the XLSX projection before approval.
use super::{mutate, sample};
use crate::{
    orchestration::local_workbook::public_projection::PublicFile,
    viewer::workbook_projection::{self as viewer, Kind},
};

fn check(bytes: &[u8], test: impl FnOnce(PublicFile)) {
    let profile = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    let file = docs.path().canonicalize().unwrap().join("quarterly.xlsx");
    sample(&file, bytes);
    let book = PublicFile::new(profile.path(), file, 3, &|| true).unwrap();
    test(book);
}

fn with_rows(rows: &str) -> Vec<u8> {
    let marker = r#"<row r="35""#;
    mutate(
        "xl/worksheets/sheet1.xml",
        marker,
        &format!("{rows}{marker}"),
    )
}

#[test]
fn r1996_public_xlsx_blocks_split_text_in_rows_and_columns() {
    let bytes = with_rows(
        r#"
        <row r="4">
            <c r="A4" t="inlineStr"><is><t>P a</t></is></c>
            <c r="B4" t="inlineStr"><is><t>s.s</t></is></c>
            <c r="C4" t="inlineStr"><is><t>Wo_rd</t></is></c>
        </row>
        <row r="5"><c r="A5" t="inlineStr"><is><t>验</t></is></c></row>
        <row r="6">
            <c r="A6" t="inlineStr"><is><t>证</t></is></c>
            <c r="B6" t="inlineStr"><is><t>码</t></is></c>
        </row>
        <row r="7">
            <c r="A7" t="inlineStr"><is><t>Ac</t></is></c>
            <c r="B7" t="s"><v>0</v></c>
        </row>
        <row r="8"><c r="B8" t="s"><v>1</v></c></row>
        <row r="9">
            <c r="A9" t="inlineStr"><is><t>cess</t></is></c>
            <c r="B9" t="s"><v>2</v></c>
        </row>
        <row r="10"><c r="A10" t="inlineStr"><is><t>Key</t></is></c></row>
    "#,
    );
    check(&bytes, |book| {
        let sheets = viewer::inspect(&bytes, &|| true).unwrap();
        for range in ["A4:C4", "A5:B6", "A7:B10"] {
            // Exactly this range is structurally readable. Public text
            // policy alone must prevent the preview.
            let area = viewer::Area::parse(range).unwrap();
            viewer::project(&bytes, &sheets[0], area, &|| true).unwrap();
            assert!(book.project(1, range.into(), &|| true).is_err(), "{range}");
        }
        for range in ["A4:B4", "B4:C4", "A5:B5", "A6:B6", "A7:B9", "A9:B10"] {
            book.project(1, range.into(), &|| true).unwrap();
        }
    });
}

fn shared(values: [&str; 10]) -> Vec<u8> {
    let strings = |items: [&str; 10]| {
        items
            .iter()
            .map(|s| format!("<si><t>{s}</t></si>"))
            .collect::<String>()
    };
    let original = [
        "Product",
        "Q4",
        "Q5",
        "Keyboard",
        "Monitor",
        "Next page",
        "Beyond L",
        "Region",
        "Available",
        "上海",
    ];
    mutate("xl/sharedStrings.xml", &strings(original), &strings(values))
}

#[test]
fn r1996_public_xlsx_compares_both_grids_and_interleaved_addresses() {
    // Shared-string entries 0, 1 and 3 are A1, B1 and A2 on the first
    // sheet. Entries 7, 8 and 9 supply those addresses on the second.
    for parts in [
        [
            "Ac", "s", "Q5", "East", "Q1", "Q2", "Q3", "ces", "K e y", "West",
        ],
        [
            "Pa", "East", "Q5", "wo", "Q1", "Q2", "Q3", "ss", "West", "rd",
        ],
        [
            "验", "East", "Q5", "码", "Q1", "Q2", "Q3", "证", "West", "计划",
        ],
    ] {
        check(&shared(parts), |book| {
            for sheet in [1, 2] {
                book.project(sheet, "A1:B2".into(), &|| true).unwrap();
            }
            assert!(book.pair(1, 2, "A1:B2".into(), &|| true).is_err());
        });
    }
    let parts = [
        "Pa", "ss", "Q5", "word", "Q1", "Q2", "Q3", "North", "West", "East",
    ];
    check(&shared(parts), |book| {
        assert!(book.project(1, "A1:B2".into(), &|| true).is_err());
        book.project(2, "A1:B2".into(), &|| true).unwrap();
        for (left, right) in [(1, 2), (2, 1)] {
            assert!(book.pair(left, right, "A1:B2".into(), &|| true).is_err());
        }
    });
}

#[test]
fn r1996_public_xlsx_preserves_typed_values_and_existing_pair_limits() {
    let bytes = with_rows(
        r#"
        <row r="4"><c r="A4"><v>123</v></c><c r="B4"><v>456</v></c></row>
        <row r="5"><c r="A5"><v>789</v></c><c r="B5"><v>123</v></c></row>
        <row r="6"><c r="A6"><v>1234</v></c><c r="B6"><v>5678</v></c></row>
        <row r="7"><c r="A7" t="s"><v>0</v></c><c r="B7"><v>-12.5</v></c></row>
        <row r="8"><c r="B8" t="b"><v>0</v></c></row>
    "#,
    );
    check(&bytes, |book| {
        let numbers = book.project(1, "A4:B5".into(), &|| true).unwrap();
        assert!(numbers.cells.iter().all(|cell| cell.kind == Kind::Number));
        assert!(book.project(1, "A6:B6".into(), &|| true).is_err());
        let mixed = book.project(1, "A7:B8".into(), &|| true).unwrap();
        let values = mixed
            .cells
            .iter()
            .map(|cell| (cell.kind, cell.value.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            [
                (Kind::Text, "Product"),
                (Kind::Number, "-12.5"),
                (Kind::Blank, ""),
                (Kind::Boolean, "false")
            ]
        );
        book.project(1, "B8".into(), &|| true).unwrap();
        book.pair(1, 2, "A1:B4".into(), &|| true).unwrap();
        assert!(book.pair(1, 2, "A1:B4".into(), &|| false).is_err());
    });
}
