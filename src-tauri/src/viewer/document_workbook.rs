use super::BytesData;
use super::document_access::reject_profile_paths;
use super::paths::{absolute, display, file_name};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::Window;
use tauri_plugin_dialog::DialogExt;

#[derive(Debug, Serialize)]
pub(crate) struct DocumentWorkbook {
    name: String,
    #[serde(flatten)]
    content: BytesData,
}

pub(crate) fn pack(workbook: DocumentWorkbook) -> Result<Vec<u8>, String> {
    let info = serde_json::json!({"name": workbook.name, "mime": workbook.content.mime});
    super::document_commit::pack_info(&info, &workbook.content.bytes)
}

pub(crate) fn choose(window: &Window, document: &Path) -> Result<Option<PathBuf>, String> {
    let directory = document.parent().ok_or("Missing document directory")?;
    window
        .dialog()
        .file()
        .set_parent(window)
        .set_title("Select Excel project workbook")
        .set_directory(directory)
        .add_filter("Excel workbook", &["xlsx"])
        .blocking_pick_file()
        .map(|file| file.into_path().map_err(|error| error.to_string()))
        .transpose()
}

pub(crate) fn read(
    selected: &Path,
    protected: &[&Path],
    limit: u64,
) -> Result<DocumentWorkbook, String> {
    let selected = absolute(&display(selected))?;
    reject_profile_paths(protected, &selected)?;
    let name = selected
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Missing workbook name")?;
    let name = file_name(name)?;
    if !selected
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xlsx"))
    {
        return Err("format: Select an Excel workbook (.xlsx)".into());
    }
    let content = super::read_with_limit(&display(&selected), limit)?;
    if !content.bytes.starts_with(b"PK\x03\x04") {
        return Err("format: The file is not an Excel workbook".into());
    }
    Ok(DocumentWorkbook {
        name: name.into(),
        content,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workbook_selection_checks_extension_package_and_private_roots() {
        let directory = tempfile::tempdir().unwrap();
        let workbook = directory.path().join("schedule.XLSX");
        let fixture = include_bytes!("../../../qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx");
        std::fs::write(&workbook, fixture).unwrap();
        assert_eq!(
            read(&workbook, &[], 128 << 20)
                .unwrap()
                .content
                .bytes
                .as_slice(),
            fixture
        );
        assert!(read(&workbook, &[directory.path()], 128 << 20).is_err());
        let disguised = workbook.with_extension("xlsm");
        std::fs::write(&disguised, fixture).unwrap();
        assert!(read(&disguised, &[], 128 << 20).is_err());
        std::fs::write(&workbook, b"invalid").unwrap();
        assert!(read(&workbook, &[], 128 << 20).is_err());
    }
}
