use std::{
    collections::HashSet,
    io::{Cursor, Read, Seek, sink},
    panic::{AssertUnwindSafe, catch_unwind},
};

use calamine::{Ods, Range, Reader, SheetType, SheetVisible, Xls, Xlsb, open_workbook_from_rs};
use serde::Deserialize;
use taomni_plugin_api::RpcError;
use zip::ZipArchive;

use crate::workbook_package::{MAX_ENTRY_BYTES, MAX_EXPANDED_BYTES, Source, invalid};

mod legacy_convert;
mod ods_budget;
mod xls_budget;
mod xlsb_budget;

const MAX_EAGER_CELLS: usize = 500_000;
const MAX_EAGER_TEXT: usize = 16 * 1024 * 1024;
const MAX_PARTS: usize = 4096;
const MAX_SHEETS: usize = 256;
const OPEN_ERROR: &str =
    "This file could not be read as a legacy workbook. Check the format, encryption or damage.";

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LegacyFormat {
    Xls,
    Xlsb,
    Ods,
}

enum LegacyFile {
    Xls(Xls<Cursor<Vec<u8>>>),
    Xlsb(Xlsb<Cursor<Vec<u8>>>),
    Ods(Ods<Cursor<Vec<u8>>>),
}

pub(crate) struct LegacyWorkbook {
    file: LegacyFile,
    sheets: Vec<String>,
}

struct EagerSheet {
    values: Range<calamine::Data>,
    formulas: Range<String>,
}

fn decode<T>(operation: impl FnOnce() -> Result<T, RpcError>) -> Result<T, RpcError> {
    catch_unwind(AssertUnwindSafe(operation)).unwrap_or_else(|_| Err(invalid(OPEN_ERROR)))
}

fn check_package<'a>(bytes: &'a [u8]) -> Result<Source<'a>, RpcError> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid(OPEN_ERROR))?;
    let mut compressed_total = 0u64;
    let mut expanded_total = 0u64;
    if zip.len() > MAX_PARTS {
        return Err(invalid("The workbook contains too many parts"));
    }
    let mut names = HashSet::new();
    for index in 0..zip.len() {
        let part = zip.by_index_raw(index).map_err(invalid)?;
        let name = part.name().map_err(invalid)?.into_owned();
        if part.encrypted() || !names.insert(name.clone()) {
            return Err(invalid(
                "The workbook contains an encrypted or duplicate part",
            ));
        }
        let size = part.size();
        let compressed = part.compressed_size();
        compressed_total = compressed_total.saturating_add(compressed);
        expanded_total = expanded_total.saturating_add(size);
        if (size > MAX_ENTRY_BYTES && !name.starts_with("xl/media/"))
            || expanded_total > MAX_EXPANDED_BYTES + bytes.len() as u64
            || compressed_total > bytes.len() as u64
        {
            return Err(invalid("The workbook exceeds the expanded size limit"));
        }
    }
    Ok(zip)
}

fn visible_sheets<R: Read + Seek>(reader: &impl Reader<R>) -> Result<Vec<String>, RpcError> {
    let sheets: Vec<String> = reader
        .sheets_metadata()
        .iter()
        .filter(|sheet| sheet.typ == SheetType::WorkSheet && sheet.visible == SheetVisible::Visible)
        .map(|sheet| sheet.name.clone())
        .collect();
    if sheets.is_empty() || sheets.len() > MAX_SHEETS || sheets.iter().any(|name| name.len() > 256)
    {
        return Err(invalid("The workbook has no supported visible worksheets"));
    }
    Ok(sheets)
}

fn checked_archive<'a>(
    bytes: &'a [u8],
    check_current: &mut impl FnMut() -> Result<(), RpcError>,
) -> Result<Source<'a>, RpcError> {
    let mut package = check_package(bytes)?;
    for index in 0..package.len() {
        check_current()?;
        let part = package.by_index(index).map_err(invalid)?;
        let size = part.size();
        let read = std::io::copy(&mut part.take(size + 1), &mut sink()).map_err(invalid)?;
        if read != size {
            return Err(invalid(
                "The workbook part does not match its expanded size",
            ));
        }
    }
    Ok(package)
}

impl LegacyWorkbook {
    pub(crate) fn open(
        bytes: Vec<u8>,
        format: LegacyFormat,
        check_current: impl FnMut() -> Result<(), RpcError>,
    ) -> Result<Self, RpcError> {
        let mut check_current = check_current;
        decode(|| {
            let (file, sheets) = match format {
                LegacyFormat::Xls => {
                    let bytes = xls_budget::checked_container(&bytes, &mut check_current)?;
                    let file = open_workbook_from_rs(Cursor::new(bytes)).map_err(invalid)?;
                    let sheets = visible_sheets(&file)?;
                    (LegacyFile::Xls(file), sheets)
                }
                LegacyFormat::Xlsb => {
                    let prepared = xlsb_budget::checked_parts(
                        &mut checked_archive(&bytes, &mut check_current)?,
                        &mut check_current,
                    )?;
                    let file = open_workbook_from_rs(Cursor::new(prepared.unwrap_or(bytes)))
                        .map_err(|_| invalid(OPEN_ERROR))?;
                    let sheets = visible_sheets(&file)?;
                    (LegacyFile::Xlsb(file), sheets)
                }
                LegacyFormat::Ods => {
                    ods_budget::check(
                        &mut checked_archive(&bytes, &mut check_current)?,
                        &mut check_current,
                    )?;
                    let file = open_workbook_from_rs(Cursor::new(bytes))
                        .map_err(|_| invalid(OPEN_ERROR))?;
                    let sheets = visible_sheets(&file)?;
                    (LegacyFile::Ods(file), sheets)
                }
            };
            check_current()?;
            Ok(Self { file, sheets })
        })
    }

    #[allow(dead_code)]
    pub(crate) fn sheets(&self) -> &[String] {
        &self.sheets
    }
}

impl EagerSheet {
    fn load<R: Read + Seek>(file: &mut impl Reader<R>, name: &str) -> Result<Self, RpcError> {
        let values = file
            .worksheet_range(name)
            .map_err(|_| invalid(OPEN_ERROR))?;
        let formulas = file
            .worksheet_formula(name)
            .map_err(|_| invalid(OPEN_ERROR))?;
        Ok(Self { values, formulas })
    }
}

#[cfg(test)]
mod tests;
