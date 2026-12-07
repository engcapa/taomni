use font_kit::handle::Handle;
use std::{fs::File, io::Read};
use write_fonts::read::{FontRef, TableProvider, tables::os2::SelectionFlags};

const LIMIT: usize = 96 * 1024 * 1024;

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DocumentFontStyle {
    #[default]
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

impl DocumentFontStyle {
    fn bold(self) -> bool {
        matches!(self, Self::Bold | Self::BoldItalic)
    }

    fn italic(self) -> bool {
        matches!(self, Self::Italic | Self::BoldItalic)
    }

    fn matches(self, face: &FontRef<'_>) -> bool {
        use write_fonts::read::tables::head::MacStyle;
        let (bold, italic) = if let Ok(os2) = face.os2() {
            (
                os2.us_weight_class() >= 600 || os2.fs_selection().contains(SelectionFlags::BOLD),
                os2.fs_selection()
                    .intersects(SelectionFlags::ITALIC | SelectionFlags::OBLIQUE),
            )
        } else if let Ok(head) = face.head() {
            let style = head.mac_style();
            (
                style.contains(MacStyle::BOLD),
                style.contains(MacStyle::ITALIC),
            )
        } else {
            return false;
        };
        self.bold() == bold && self.italic() == italic
    }
}

pub(super) fn read(family: &str, style: DocumentFontStyle) -> Result<Vec<u8>, String> {
    let Some(handle) = system_face(family, style)? else {
        return Ok(Vec::new());
    };
    let (bytes, index) = match handle {
        Handle::Path { path, font_index } => {
            let file = File::open(path).map_err(|error| error.to_string())?;
            let size = file.metadata().map_err(|error| error.to_string())?.len();
            if size > LIMIT as u64 {
                return Err("The system font exceeds 96 MiB".into());
            }
            let mut bytes = Vec::with_capacity(size as usize);
            file.take(LIMIT as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            (bytes, font_index)
        }
        Handle::Memory { bytes, font_index } => {
            if bytes.len() > LIMIT {
                return Err("The system font exceeds 96 MiB".into());
            }
            (std::sync::Arc::unwrap_or_clone(bytes), font_index)
        }
    };
    selected_face(bytes, index, style)
}

fn selected_face(bytes: Vec<u8>, index: u32, style: DocumentFontStyle) -> Result<Vec<u8>, String> {
    if bytes.len() > LIMIT {
        return Err("The system font exceeds 96 MiB".into());
    }
    let collection = bytes.starts_with(b"ttcf");
    if !collection && index == 0 && style == DocumentFontStyle::Regular {
        return Ok(bytes);
    }
    let face = FontRef::from_index(&bytes, index).map_err(|e| e.to_string())?;
    // OS selection can return the closest available match. Only send installed
    // styled faces so the engine can retain its usual fallback when one is absent.
    if style != DocumentFontStyle::Regular && !style.matches(&face) {
        return Ok(Vec::new());
    }
    if !collection && index == 0 {
        return Ok(bytes);
    }
    let records = face.table_directory().table_records();
    let length = records
        .iter()
        .try_fold(12 + records.len() * 16, |n, record| {
            n.checked_add((record.length() as usize).next_multiple_of(4))
        });
    if length.is_none_or(|n| n > LIMIT) {
        return Err("The selected font exceeds 96 MiB".into());
    }
    Ok(write_fonts::FontBuilder::new()
        .copy_missing_tables(face)
        .build())
}

#[cfg(not(windows))]
fn system_face(family: &str, style: DocumentFontStyle) -> Result<Option<Handle>, String> {
    use font_kit::{
        error::SelectionError,
        family_name::FamilyName,
        properties::{Properties, Style, Weight},
        source::SystemSource,
    };
    let mut properties = Properties::new();
    if style.bold() {
        properties.weight(Weight::BOLD);
    }
    if style.italic() {
        properties.style(Style::Italic);
    }
    match SystemSource::new().select_best_match(&[FamilyName::Title(family.into())], &properties) {
        Ok(handle) => Ok(Some(handle)),
        Err(SelectionError::NotFound) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(windows)]
fn system_face(name: &str, style: DocumentFontStyle) -> Result<Option<Handle>, String> {
    use dwrote::{FontCollection, FontStretch, FontStyle, FontWeight};

    // DirectWrite knows localized family names and can match a styled face
    // from metadata without loading each style's complete font collection.
    let collection = FontCollection::system();
    let error = |hr: i32| format!("DirectWrite font lookup failed ({hr:#x})");
    let Some(family) = collection
        .font_family_by_name(name.trim_start_matches('@'))
        .map_err(error)?
    else {
        return Ok(None);
    };
    let weight = if style.bold() {
        FontWeight::Bold
    } else {
        FontWeight::Regular
    };
    let slant = if style.italic() {
        FontStyle::Italic
    } else {
        FontStyle::Normal
    };
    let font = family
        .first_matching_font(weight, FontStretch::Normal, slant)
        .map_err(error)?;
    let face = font.create_font_face();
    let files = face.files().map_err(error)?;
    let [file] = files.as_slice() else {
        return Ok(None);
    };
    Ok(Some(Handle::Path {
        path: file.font_file_path().map_err(error)?,
        font_index: face.get_index(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use write_fonts::{
        FontBuilder,
        read::{FontRef, types::Tag},
        tables::os2::Os2,
    };

    #[test]
    fn collection_uses_the_os_face_index_and_retains_its_tables() {
        let mut ttc = b"ttcf\0\x01\0\0\0\0\0\x02\0\0\0\x14\0\0\0\x34".to_vec();
        for (offset, text) in [(20usize, b"one!"), (52usize, b"two!")] {
            let mut sfnt = FontBuilder::new()
                .add_raw(Tag::new(b"TEST"), text.as_slice())
                .build();
            let table = u32::from_be_bytes(sfnt[20..24].try_into().unwrap()) + offset as u32;
            sfnt[20..24].copy_from_slice(&table.to_be_bytes());
            assert_eq!(ttc.len(), offset);
            ttc.extend(sfnt);
        }
        assert!(selected_face(ttc.clone(), 2, DocumentFontStyle::Regular).is_err());
        let selected = selected_face(ttc, 1, DocumentFontStyle::Regular).unwrap();
        let face = FontRef::new(&selected).unwrap();
        assert_eq!(
            face.table_data(Tag::new(b"TEST")).unwrap().as_bytes(),
            b"two!"
        );
    }

    #[test]
    fn rejects_font_matches_that_would_return_the_wrong_weight_or_slant() {
        let regular = Os2 {
            us_weight_class: 400,
            ..Os2::default()
        };
        let bold_italic = Os2 {
            us_weight_class: 700,
            fs_selection: SelectionFlags::BOLD | SelectionFlags::ITALIC,
            ..Os2::default()
        };
        let regular = FontBuilder::new().add_table(&regular).unwrap().build();
        let bold_italic = FontBuilder::new().add_table(&bold_italic).unwrap().build();
        assert!(
            selected_face(regular.clone(), 0, DocumentFontStyle::Bold)
                .unwrap()
                .is_empty()
        );
        assert!(
            selected_face(regular, 0, DocumentFontStyle::Italic)
                .unwrap()
                .is_empty()
        );
        assert!(
            selected_face(bold_italic.clone(), 0, DocumentFontStyle::Bold)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            selected_face(bold_italic.clone(), 0, DocumentFontStyle::BoldItalic).unwrap(),
            bold_italic
        );
    }
}
