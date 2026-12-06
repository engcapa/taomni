use std::io::Cursor;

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
