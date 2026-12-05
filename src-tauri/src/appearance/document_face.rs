use font_kit::handle::Handle;
use std::{fs::File, io::Read};

const LIMIT: usize = 96 * 1024 * 1024;

pub(super) fn read(family: &str) -> Result<Vec<u8>, String> {
    let Some(handle) = regular_face(family)? else {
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
    selected_face(bytes, index)
}

fn selected_face(bytes: Vec<u8>, index: u32) -> Result<Vec<u8>, String> {
    if bytes.len() > LIMIT {
        return Err("The system font exceeds 96 MiB".into());
    }
    if !bytes.starts_with(b"ttcf") && index == 0 {
        return Ok(bytes);
    }
    let face = write_fonts::read::FontRef::from_index(&bytes, index).map_err(|e| e.to_string())?;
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
fn regular_face(family: &str) -> Result<Option<Handle>, String> {
    use font_kit::{
        error::SelectionError, family_name::FamilyName, properties::Properties,
        source::SystemSource,
    };
    match SystemSource::new()
        .select_best_match(&[FamilyName::Title(family.into())], &Properties::new())
    {
        Ok(handle) => Ok(Some(handle)),
        Err(SelectionError::NotFound) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(windows)]
fn regular_face(name: &str) -> Result<Option<Handle>, String> {
    use dwrote::{FontCollection, FontStretch, FontStyle, FontWeight};

    // DirectWrite knows localized family names and can match a regular face
    // from metadata without loading each style's complete font collection.
    let collection = FontCollection::system();
    let error = |hr: i32| format!("DirectWrite font lookup failed ({hr:#x})");
    let Some(family) = collection
        .font_family_by_name(name.trim_start_matches('@'))
        .map_err(error)?
    else {
        return Ok(None);
    };
    let font = family
        .first_matching_font(FontWeight::Regular, FontStretch::Normal, FontStyle::Normal)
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
        assert!(selected_face(ttc.clone(), 2).is_err());
        let selected = selected_face(ttc, 1).unwrap();
        let face = FontRef::new(&selected).unwrap();
        assert_eq!(
            face.table_data(Tag::new(b"TEST")).unwrap().as_bytes(),
            b"two!"
        );
    }
}
