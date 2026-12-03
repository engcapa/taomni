use quick_xml::{Reader, events::Event};
use std::io::Cursor;

const MAX_DRAWIO_BYTES: usize = super::MAX_DOCUMENT_BYTES as usize;

/// The signed editor checks the expanded graph, while the core verifies the
/// XML envelope and keeps original saves tied to the draw.io file format.
pub(super) fn verify_drawio(bytes: &[u8]) -> Result<(), String> {
    const INVALID: &str = "read_only: Cannot verify the draw.io file envelope";
    if bytes.is_empty() || bytes.len() > MAX_DRAWIO_BYTES {
        return Err(INVALID.into());
    }
    let xml = std::str::from_utf8(bytes).map_err(|_| INVALID)?;
    let mut reader = Reader::from_str(xml);
    let mut depth = 0usize;
    let mut root = false;
    loop {
        let event = reader.read_event().map_err(|_| INVALID)?;
        match event {
            Event::Start(ref node) | Event::Empty(ref node) => {
                if depth == 0 {
                    if root || !matches!(node.name().as_ref(), b"mxfile" | b"mxGraphModel") {
                        return Err(INVALID.into());
                    }
                    root = true;
                }
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                }
            }
            Event::End(_) => depth = depth.checked_sub(1).ok_or(INVALID)?,
            Event::Text(text) if depth == 0 && !text.iter().all(u8::is_ascii_whitespace) => {
                return Err(INVALID.into());
            }
            Event::DocType(_) | Event::PI(_) => return Err(INVALID.into()),
            Event::CData(_) | Event::GeneralRef(_) if depth == 0 => return Err(INVALID.into()),
            Event::Eof => {
                return if root && depth == 0 {
                    Ok(())
                } else {
                    Err(INVALID.into())
                };
            }
            _ => {}
        }
    }
}

pub(super) fn verify_vsdx(bytes: &[u8]) -> Result<(), String> {
    const INVALID: &str = "format: The Visio export is not a VSDX package";
    let archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| INVALID)?;
    if [
        "[Content_Types].xml",
        "_rels/.rels",
        "visio/document.xml",
        "visio/pages/pages.xml",
    ]
    .iter()
    .all(|name| archive.index_for_name(name).is_some())
    {
        Ok(())
    } else {
        Err(INVALID.into())
    }
}
