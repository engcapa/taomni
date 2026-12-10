use std::io::Write;

use super::*;
use zip::{ZipWriter, write::SimpleFileOptions};

const XLS: &[u8] =
    include_bytes!("../../../../../qa-ui-auto-tests/fixtures/taoffice/legacy-orders.xls");
const XLSB: &[u8] =
    include_bytes!("../../../../../qa-ui-auto-tests/fixtures/taoffice/legacy-orders.xlsb");
const ODS: &[u8] =
    include_bytes!("../../../../../qa-ui-auto-tests/fixtures/taoffice/legacy-orders.ods");

#[test]
fn converts_three_real_workbooks_to_xlsx_packages() {
    for (format, bytes, formula) in [
        (LegacyFormat::Xls, XLS, Some("B2*3")),
        (LegacyFormat::Xlsb, XLSB, None),
        (LegacyFormat::Ods, ODS, Some("B2*3")),
    ] {
        let mut workbook = LegacyWorkbook::open(bytes.to_vec(), format, || Ok(())).unwrap();
        assert_eq!(workbook.sheets(), ["Orders", "Stock"]);
        let converted = workbook.convert_xlsx(|| Ok(())).unwrap();
        let mut xlsx: calamine::Xlsx<_> =
            calamine::open_workbook_from_rs(Cursor::new(converted)).unwrap();
        assert_eq!(xlsx.sheet_names(), ["Orders", "Stock"]);
        let amount = xlsx
            .worksheet_range("Orders")
            .unwrap()
            .get_value((1, 2))
            .cloned()
            .unwrap();
        match amount {
            calamine::Data::Float(value) if (value - 21.0).abs() < 0.001 => {}
            calamine::Data::Int(value) if value == 21 => {}
            other => panic!("{format:?}: Orders C2 converted to {other:?}, expected numeric 21"),
        }
        let converted_formula = xlsx
            .worksheet_formula("Orders")
            .unwrap()
            .get_value((1, 2))
            .cloned();
        assert_eq!(converted_formula.as_deref(), formula, "{format:?} formula");
        let stock = xlsx
            .worksheet_range("Stock")
            .unwrap()
            .get_value((1, 0))
            .cloned()
            .unwrap();
        assert_eq!(stock, calamine::Data::String("上海".to_owned()));
    }
}

#[test]
fn cancellation_and_invalid_format_leave_a_current_workbook_readable() {
    assert!(
        LegacyWorkbook::open(XLS.to_vec(), LegacyFormat::Xls, || Err(invalid(
            "Cancelled"
        )))
        .is_err()
    );
    assert!(LegacyWorkbook::open(ODS.to_vec(), LegacyFormat::Xlsb, || Ok(())).is_err());
    assert!(
        LegacyWorkbook::open(b"Damaged workbook".to_vec(), LegacyFormat::Ods, || Ok(())).is_err()
    );
    let mut workbook = LegacyWorkbook::open(XLSB.to_vec(), LegacyFormat::Xlsb, || Ok(())).unwrap();
    assert!(workbook.convert_xlsx(|| Err(invalid("Cancelled"))).is_err());
    assert!(workbook.convert_xlsx(|| Ok(())).is_ok());
}

#[test]
fn rejects_ods_expansion_before_allocating_a_cell_range() {
    let content = br#"<office:document-content><table:table><table:table-row table:number-rows-repeated="500001"><table:table-cell office:value="1"/></table:table-row></table:table></office:document-content>"#;
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    archive
        .start_file("content.xml", SimpleFileOptions::default())
        .unwrap();
    archive.write_all(content).unwrap();
    let bytes = archive.finish().unwrap().into_inner();
    let result = LegacyWorkbook::open(bytes, LegacyFormat::Ods, || Ok(()));
    assert!(matches!(result, Err(error) if error.message.contains("worksheet preview limits")));
}
