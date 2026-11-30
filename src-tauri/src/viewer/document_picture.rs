use super::BytesData;
use super::document_access::reject_profile_paths;
use super::paths::{absolute, display, file_name};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::Window;
use tauri_plugin_dialog::DialogExt;

const MAX_PICTURE_BYTES: u64 = 8 * 1024 * 1024;
const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg"];

#[derive(Debug, Serialize)]
pub(crate) struct DocumentPicture {
    name: String,
    #[serde(flatten)]
    content: BytesData,
}

pub(crate) fn choose(window: &Window, document: &Path) -> Result<Option<PathBuf>, String> {
    let directory = document.parent().ok_or("Missing document directory")?;
    window
        .dialog()
        .file()
        .set_parent(window)
        .set_title("Select file to open")
        .set_directory(directory)
        .add_filter("PNG or JPEG", EXTENSIONS)
        .blocking_pick_file()
        .map(|file| file.into_path().map_err(|error| error.to_string()))
        .transpose()
}

pub(crate) fn read(selected: &Path, protected: &[&Path]) -> Result<DocumentPicture, String> {
    let selected = absolute(&display(selected))?;
    reject_profile_paths(protected, &selected)?;
    let name = selected
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Missing picture name")?;
    let name = file_name(name)?;
    let extension = selected.extension().and_then(|value| value.to_str());
    let mime = match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        _ => return Err("permission: Select a PNG or JPEG picture".into()),
    };
    let mut content = super::read_bytes(&display(&selected), Some(MAX_PICTURE_BYTES))?;
    let matches = match mime {
        "image/png" => content.bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        _ => content.bytes.starts_with(&[0xff, 0xd8, 0xff]),
    };
    if !matches {
        return Err("format: The file is not a valid PNG or JPEG picture".into());
    }
    content.mime = mime.into();
    Ok(DocumentPicture {
        name: name.into(),
        content,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_readback_requires_the_expected_type_and_respects_private_roots() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("presentation.PNG");
        let png =
            include_bytes!("../../../qa-ui-auto-tests/fixtures/taoffice/ppt-insert-picture.png");
        std::fs::write(&path, png).unwrap();
        let picture = read(&path, &[]).unwrap();
        assert_eq!(picture.name, "presentation.PNG");
        assert_eq!(picture.content.mime, "image/png");
        assert_eq!(picture.content.bytes.as_slice(), png.as_slice());
        assert!(read(&path, &[folder.path()]).is_err());
        std::fs::write(&path, b"not a picture").unwrap();
        assert!(read(&path, &[]).unwrap_err().starts_with("format:"));
    }
}
