//! Convert a legacy workbook (XLS/XLSB/ODS, already parsed by calamine for
//! preview) into a minimal XLSX package so the file can open in GridCraft
//! through the same path as a native .xlsx workbook. Cell values, cached
//! results and formulas are preserved; legacy styling is not carried over.

use std::{
    collections::{BTreeMap, HashMap},
    io::{Cursor, Write},
};

use calamine::Data;
use taomni_plugin_api::RpcError;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::{EagerSheet, LegacyFile, LegacyWorkbook};
use crate::workbook_package::{MAX_COLUMNS, MAX_ROWS, invalid};

const MAX_CONVERT_CELLS: usize = 1_000_000;
const MAIN_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CONTENT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

type CellKey = (u32, u32);
type ConvertedCell = (Data, Option<String>);

impl LegacyWorkbook {
    pub(crate) fn convert_xlsx(
        &mut self,
        mut check_current: impl FnMut() -> Result<(), RpcError>,
    ) -> Result<Vec<u8>, RpcError> {
        let mut shared: Vec<String> = Vec::new();
        let mut shared_ids: HashMap<String, usize> = HashMap::new();
        let mut shared_refs: u64 = 0;
        let mut sheets_xml: Vec<String> = Vec::new();
        let mut total_cells: usize = 0;
        for name in self.sheets.clone() {
            let cells = self.collect_sheet(&name, &mut check_current)?;
            total_cells += cells.len();
            if total_cells > MAX_CONVERT_CELLS {
                return Err(invalid("limits"));
            }
            check_current()?;
            sheets_xml.push(sheet_xml(
                &cells,
                &mut shared,
                &mut shared_ids,
                &mut shared_refs,
            ));
        }
        let shared_xml = shared_strings_xml(&shared, shared_refs);
        write_package(&self.sheets, &sheets_xml, &shared_xml)
    }

    fn collect_sheet(
        &mut self,
        name: &str,
        check_current: &mut impl FnMut() -> Result<(), RpcError>,
    ) -> Result<BTreeMap<CellKey, ConvertedCell>, RpcError> {
        match &mut self.file {
            LegacyFile::Xlsb(file) => {
                let mut cells: BTreeMap<CellKey, ConvertedCell> = BTreeMap::new();
                let mut reader = file.worksheet_cells_reader(name).map_err(invalid)?;
                let mut scanned = 0usize;
                while let Some(cell) = reader.next_cell().map_err(invalid)? {
                    if scanned.is_multiple_of(128) {
                        check_current()?;
                    }
                    scanned += 1;
                    let (row, column) = cell.get_position();
                    if row >= MAX_ROWS || column >= MAX_COLUMNS {
                        return Err(invalid("Worksheet cell is outside the Excel range"));
                    }
                    if cells
                        .insert((row, column), (cell.get_value().clone().into(), None))
                        .is_some()
                    {
                        return Err(invalid("Worksheet contains duplicate cell entries"));
                    }
                }
                drop(reader);
                let mut reader = file.worksheet_cells_reader(name).map_err(invalid)?;
                while let Ok(Some(formula)) = reader.next_formula() {
                    if scanned.is_multiple_of(128) {
                        check_current()?;
                    }
                    scanned += 1;
                    let (row, column) = formula.get_position();
                    let entry = cells
                        .entry((row, column))
                        .or_insert_with(|| (calamine::Data::Empty, None));
                    entry.1 = Some(formula.get_value().clone());
                }
                Ok(cells)
            }
            LegacyFile::Xls(_) | LegacyFile::Ods(_) => {
                let sheet = match &mut self.file {
                    LegacyFile::Xls(file) => EagerSheet::load(file, name)?,
                    LegacyFile::Ods(file) => EagerSheet::load(file, name)?,
                    LegacyFile::Xlsb(_) => unreachable!("handled by the streaming reader"),
                };
                Ok(collect_eager(&sheet))
            }
        }
    }
}

fn collect_eager(sheet: &EagerSheet) -> BTreeMap<CellKey, ConvertedCell> {
    // calamine Range::cells() yields positions relative to the range start.
    let mut cells: BTreeMap<CellKey, ConvertedCell> = BTreeMap::new();
    let (value_row, value_column) = sheet.values.start().unwrap_or_default();
    for (row, column, value) in sheet.values.cells() {
        cells.insert(
            (row as u32 + value_row, column as u32 + value_column),
            (value.clone(), None),
        );
    }
    let (formula_row, formula_column) = sheet.formulas.start().unwrap_or_default();
    for (row, column, formula) in sheet.formulas.cells() {
        cells
            .entry((row as u32 + formula_row, column as u32 + formula_column))
            .or_insert_with(|| (Data::Empty, None))
            .1 = Some(formula.clone());
    }
    cells.retain(|_, (value, formula)| !matches!(value, Data::Empty) || formula.is_some());
    cells
}

fn column_letters(mut column: u32) -> String {
    let mut letters = String::new();
    loop {
        letters.push(char::from_digit(column % 26 + 10, 36).unwrap_or('A'));
        column /= 26;
        if column == 0 {
            break;
        }
        column -= 1;
    }
    letters.chars().rev().collect()
}

fn cell_ref(row: u32, column: u32) -> String {
    format!("{}{}", column_letters(column), row + 1)
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_attr(text: &str) -> String {
    escape_text(text).replace('"', "&quot;")
}

fn sheet_ref_name(name: &str) -> String {
    if !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    {
        name.to_owned()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// Translate one ODS bracketed reference body such as `.B2`, `$Sheet1.$B$2`
/// or `.B2:.B5` into A1 notation.
fn translate_ref(body: &str) -> String {
    body.split(':')
        .map(|part| {
            let segments: Vec<&str> = part
                .split('.')
                .filter(|segment| !segment.is_empty())
                .collect();
            match segments.as_slice() {
                [cell] => cell.to_string(),
                [sheet, cell] => {
                    let sheet = sheet.trim_start_matches('$').trim_matches('\'');
                    format!("{}!{}", sheet_ref_name(sheet), cell)
                }
                _ => part.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(":")
}

fn normalize_formula(raw: &str) -> String {
    let stripped = raw
        .strip_prefix("of:=")
        .or_else(|| raw.strip_prefix("oooc:="))
        .unwrap_or(raw);
    let stripped = stripped.strip_prefix('=').unwrap_or(stripped);
    let mut out = String::with_capacity(stripped.len());
    let mut chars = stripped.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '[' {
            let mut inner = String::new();
            let mut closed = false;
            for inner_char in chars.by_ref() {
                if inner_char == ']' {
                    closed = true;
                    break;
                }
                inner.push(inner_char);
            }
            if closed {
                out.push_str(&translate_ref(&inner));
            } else {
                out.push('[');
                out.push_str(&inner);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn shared_id(
    text: &str,
    shared: &mut Vec<String>,
    ids: &mut HashMap<String, usize>,
    refs: &mut u64,
) -> usize {
    *refs += 1;
    if let Some(id) = ids.get(text) {
        return *id;
    }
    let id = shared.len();
    shared.push(text.to_owned());
    ids.insert(text.to_owned(), id);
    id
}

fn number_text(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn cell_xml(
    row: u32,
    column: u32,
    data: &Data,
    formula: &Option<String>,
    shared: &mut Vec<String>,
    ids: &mut HashMap<String, usize>,
    refs: &mut u64,
) -> String {
    let reference = cell_ref(row, column);
    let is_formula = formula.is_some();
    let (kind, body) = match data {
        Data::Empty => (None, String::from("<v>0</v>")),
        Data::Int(value) => (None, format!("<v>{value}</v>")),
        Data::Float(value) => (None, format!("<v>{}</v>", number_text(*value))),
        Data::Bool(value) => (Some("b"), format!("<v>{}</v>", if *value { 1 } else { 0 })),
        Data::DateTime(value) => (None, format!("<v>{}</v>", number_text(value.as_f64()))),
        Data::Error(error) => (
            Some("e"),
            format!("<v>{}</v>", escape_text(&error.to_string())),
        ),
        Data::String(value) | Data::DateTimeIso(value) | Data::DurationIso(value) => {
            if is_formula {
                (Some("str"), format!("<v>{}</v>", escape_text(value)))
            } else {
                let id = shared_id(value, shared, ids, refs);
                (Some("s"), format!("<v>{id}</v>"))
            }
        }
    };
    let kind_attr = kind.map_or_else(String::new, |kind| format!(" t=\"{kind}\""));
    let formula_xml = formula.as_ref().map_or_else(String::new, |formula| {
        format!("<f>{}</f>", escape_text(&normalize_formula(formula)))
    });
    format!("<c r=\"{reference}\"{kind_attr}>{formula_xml}{body}</c>")
}

fn sheet_xml(
    cells: &BTreeMap<CellKey, ConvertedCell>,
    shared: &mut Vec<String>,
    ids: &mut HashMap<String, usize>,
    refs: &mut u64,
) -> String {
    let mut rows_xml = String::new();
    let mut current_row: Option<u32> = None;
    let mut row_cells = String::new();
    let (mut max_row, mut max_column) = (0u32, 0u32);
    for ((row, column), (data, formula)) in cells {
        max_row = max_row.max(*row);
        max_column = max_column.max(*column);
        if current_row != Some(*row) {
            if let Some(previous) = current_row {
                rows_xml.push_str(&format!("<row r=\"{}\">{row_cells}</row>", previous + 1));
                row_cells.clear();
            }
            current_row = Some(*row);
        }
        row_cells.push_str(&cell_xml(*row, *column, data, formula, shared, ids, refs));
    }
    if let Some(previous) = current_row {
        rows_xml.push_str(&format!("<row r=\"{}\">{row_cells}</row>", previous + 1));
    }
    let dimension = format!("A1:{}", cell_ref(max_row, max_column));
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <worksheet xmlns=\"{MAIN_NS}\" xmlns:r=\"{REL_NS}\">\
         <dimension ref=\"{dimension}\"/><sheetData>{rows_xml}</sheetData></worksheet>"
    )
}

fn shared_strings_xml(shared: &[String], refs: u64) -> String {
    let items: String = shared
        .iter()
        .map(|text| {
            format!(
                "<si><t xml:space=\"preserve\">{}</t></si>",
                escape_text(text)
            )
        })
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <sst xmlns=\"{MAIN_NS}\" count=\"{refs}\" uniqueCount=\"{}\">{items}</sst>",
        shared.len()
    )
}

fn styles_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <styleSheet xmlns=\"{MAIN_NS}\">\
         <fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>\
         <fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill>\
         <fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border/></borders>\
         <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
         <cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/></cellXfs></styleSheet>"
    )
}

fn write_package(
    sheets: &[String],
    sheets_xml: &[String],
    shared_xml: &str,
) -> Result<Vec<u8>, RpcError> {
    let styles = styles_xml();
    let mut overrides = String::from(
        "<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>",
    );
    for index in 1..=sheets.len() {
        overrides.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{index}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        ));
    }
    overrides.push_str(
        "<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
         <Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml\"/>",
    );
    let content_types = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <Types xmlns=\"{CONTENT_NS}\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>{overrides}</Types>"
    );
    let sheet_entries: String = sheets
        .iter()
        .enumerate()
        .map(|(index, name)| {
            format!(
                "<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>",
                escape_attr(name),
                index + 1,
                index + 1
            )
        })
        .collect();
    let workbook_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <workbook xmlns=\"{MAIN_NS}\" xmlns:r=\"{REL_NS}\"><sheets>{sheet_entries}</sheets></workbook>"
    );
    let mut rels = String::new();
    for index in 1..=sheets.len() {
        rels.push_str(&format!(
            "<Relationship Id=\"rId{index}\" Type=\"{REL_NS}/worksheet\" Target=\"worksheets/sheet{index}.xml\"/>"
        ));
    }
    rels.push_str(&format!(
        "<Relationship Id=\"rId{}\" Type=\"{REL_NS}/styles\" Target=\"styles.xml\"/>\
         <Relationship Id=\"rId{}\" Type=\"{REL_NS}/sharedStrings\" Target=\"sharedStrings.xml\"/>",
        sheets.len() + 1,
        sheets.len() + 2
    ));
    let workbook_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <Relationships xmlns=\"{PKG_REL_NS}\">{rels}</Relationships>"
    );
    let root_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <Relationships xmlns=\"{PKG_REL_NS}\">\
         <Relationship Id=\"rId1\" Type=\"{REL_NS}/officeDocument\" Target=\"xl/workbook.xml\"/>\
         </Relationships>"
    );

    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut parts: Vec<(String, &str)> = vec![
        ("[Content_Types].xml".to_owned(), content_types.as_str()),
        ("_rels/.rels".to_owned(), root_rels.as_str()),
        ("xl/workbook.xml".to_owned(), workbook_xml.as_str()),
        (
            "xl/_rels/workbook.xml.rels".to_owned(),
            workbook_rels.as_str(),
        ),
        ("xl/sharedStrings.xml".to_owned(), shared_xml),
        ("xl/styles.xml".to_owned(), styles.as_str()),
    ];
    for (index, xml) in sheets_xml.iter().enumerate() {
        parts.push((
            format!("xl/worksheets/sheet{}.xml", index + 1),
            xml.as_str(),
        ));
    }
    for (name, xml) in parts {
        archive.start_file(name, options).map_err(invalid)?;
        archive.write_all(xml.as_bytes()).map_err(invalid)?;
    }
    Ok(archive.finish().map_err(invalid)?.into_inner())
}
