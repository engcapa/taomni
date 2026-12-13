use super::document_access::reject_profile_paths;
use super::paths::{ScopedRoot, absolute, display, file_name, io_error};
use std::ffi::OsStr;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tauri::Window;
use tauri_plugin_dialog::DialogExt;

const MAX_COPY_BYTES: usize = super::MAX_DOCUMENT_BYTES as usize;

pub(crate) fn validate(source: &Path, bytes: &[u8]) -> Result<(), String> {
    if super::is_owned_temp(source) {
        return Err("permission: Temporary documents are read-only".into());
    }
    if bytes.is_empty() || bytes.len() > MAX_COPY_BYTES {
        return Err("too_large: Document copies are limited to 512 MiB".into());
    }
    Ok(())
}

fn converted_extension(source: &Path, slug: &str) -> Option<&'static str> {
    let ext = source.extension()?.to_str()?.to_ascii_lowercase();
    match (slug, ext.as_str()) {
        ("taoffice-excel", "xls" | "xlsb" | "ods") => Some("xlsx"),
        ("taoffice-word", "doc" | "odt" | "rtf") => Some("docx"),
        ("taoffice-ppt", "ppt" | "odp") => Some("pptx"),
        _ => None,
    }
}

fn extension<'a>(
    source: &'a Path,
    slug: &str,
    output: Option<&'a str>,
) -> Result<&'a OsStr, String> {
    if let Some(output) = output {
        let drawio_source = slug == "taoffice-visio"
            && source
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("drawio"));
        if (drawio_source && output == "vsdx")
            || matches!(
                (slug, output),
                ("taoffice-video", "mp4" | "webm")
                    | ("taoffice-visio", "svg" | "pdf" | "drawio")
                    | ("taoffice-project", "xlsx" | "mpp")
                    | ("taoffice-image", "png" | "jpg")
                    | ("taoffice-word" | "taoffice-excel" | "taoffice-ppt", "pdf")
            )
        {
            return Ok(OsStr::new(output));
        }
        return Err("permission: The requested document copy format is unavailable".into());
    }
    let extension = source.extension().ok_or("Missing document extension")?;
    if slug == "taoffice-visio" && extension.eq_ignore_ascii_case("drawio") {
        return Ok(OsStr::new("drawio"));
    }
    if let Some(target) = converted_extension(source, slug) {
        return Ok(OsStr::new(target));
    }
    Ok(
        if slug == "taoffice-project" && extension.eq_ignore_ascii_case("mpx") {
            OsStr::new("xml")
        } else {
            extension
        },
    )
}

fn is_windows_reserved_device_stem(stem: &str) -> bool {
    let base = stem.split('.').next().unwrap_or("");
    matches!(
        base.to_ascii_lowercase().as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

pub(crate) fn validate_pdf_export_name(
    source: &Path,
    slug: &str,
    output: Option<&str>,
    pdf_export_name: &str,
) -> Result<String, String> {
    if slug != "taoffice-pdf" || output.is_some() {
        return Err("permission: PDF export names are only allowed for native PDF exports".into());
    }
    if pdf_export_name.is_empty()
        || pdf_export_name.len() > 200
        || pdf_export_name.ends_with([' ', '.'])
        || pdf_export_name.starts_with(char::is_whitespace)
    {
        return Err("permission: Invalid PDF export name".into());
    }
    let validated = file_name(pdf_export_name)?;
    let path = Path::new(validated);
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        return Err("permission: PDF export name must end with .pdf".into());
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim();
    if stem.is_empty() || is_windows_reserved_device_stem(stem) {
        return Err("permission: Invalid PDF export name".into());
    }
    if let Some(source_name) = source.file_name().and_then(|n| n.to_str())
        && validated.eq_ignore_ascii_case(source_name)
    {
        return Err("permission: PDF export name must differ from the source document".into());
    }
    Ok(validated.to_string())
}

fn suggested_name(
    source: &Path,
    slug: &str,
    output: Option<&str>,
    pdf_export_name: Option<&str>,
) -> Result<String, String> {
    if let Some(export_name) = pdf_export_name {
        return validate_pdf_export_name(source, slug, output, export_name);
    }
    let base = source
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or("Missing document name")?;
    let extension = extension(source, slug, output)?
        .to_str()
        .ok_or("Missing document extension")?;
    Ok(format!("{base} - copy.{extension}"))
}

pub(crate) fn select_destination(
    window: &Window,
    source: &Path,
    slug: &str,
    output: Option<&str>,
    pdf_export_name: Option<&str>,
) -> Result<Option<String>, String> {
    let name = suggested_name(source, slug, output, pdf_export_name)?;
    let expected = extension(source, slug, output)?;
    let parent = source.parent().ok_or("Missing document directory")?;
    let converted = converted_extension(source, slug).filter(|_| output.is_none());
    let dialog = window
        .dialog()
        .file()
        .set_parent(window)
        .set_title("Save as")
        .set_directory(parent)
        .set_file_name(name);
    let dialog = match converted {
        Some(ext) => dialog.add_filter(ext.to_ascii_uppercase(), &[ext]),
        None => dialog,
    };
    let selected = dialog.blocking_save_file();
    selected
        .map(|file| {
            let path = file.into_path().map_err(|error| error.to_string())?;
            if (slug == "taoffice-visio" || converted.is_some()) && path.extension().is_none() {
                Ok(display(&path.with_extension(expected)))
            } else {
                Ok(display(&path))
            }
        })
        .transpose()
}

pub(crate) fn write(
    source: &Path,
    slug: &str,
    selected: &str,
    protected: &[&Path],
    bytes: &[u8],
    output: Option<&str>,
) -> Result<String, String> {
    validate(source, bytes)?;
    let selected = Path::new(selected);
    let name = selected
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Missing copy name")?;
    let name = file_name(name)?;
    let expected = extension(source, slug, output)?;
    if !selected
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(expected))
    {
        return Err(format!(
            "permission: Save with the .{} extension",
            expected.to_string_lossy()
        ));
    }
    if output.is_none() && converted_extension(source, slug).is_some() {
        super::document_commit::verify_converted_copy(slug, selected, bytes)?;
    }
    if slug == "taoffice-visio" {
        if expected == "drawio" {
            super::document_xml::DocumentXml::Drawio.verify(bytes)?;
        } else if output == Some("vsdx") {
            super::document_diagram::verify_vsdx(bytes)?;
        }
    }
    if output == Some("pdf")
        && matches!(slug, "taoffice-word" | "taoffice-excel" | "taoffice-ppt")
        && (!bytes.starts_with(b"%PDF-")
            || !bytes[bytes.len().saturating_sub(1024)..]
                .windows(5)
                .any(|window| window == b"%%EOF"))
    {
        return Err("format: The editor did not return a valid PDF".into());
    }
    let parent = selected
        .parent()
        .and_then(|path| path.to_str())
        .ok_or("Missing copy directory")?;
    let parent: PathBuf = absolute(parent)?;
    reject_profile_paths(protected, &parent)?;
    let parent = ScopedRoot::new(&parent)?;
    let mut staging = tempfile::Builder::new()
        .prefix(".taomni-document-")
        .tempfile_in(&parent.path)
        .map_err(|error| io_error("stage document copy", error))?;
    staging
        .write_all(bytes)
        .and_then(|()| staging.as_file().sync_all())
        .map_err(|error| io_error("write document copy", error))?;
    let output = parent.path.join(name);
    staging.persist_noclobber(&output).map_err(|failure| {
        if failure.error.kind() == io::ErrorKind::AlreadyExists {
            "conflict: A file with this name already exists. Choose a new name.".into()
        } else {
            io_error("publish document copy", failure.error)
        }
    })?;
    Ok(display(&output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn authorizes_pdf_exports_from_craft_and_checks_the_pdf_envelope() {
        let root = tempfile::tempdir().unwrap();
        for (slug, ext) in [
            ("taoffice-word", "docx"),
            ("taoffice-excel", "xlsx"),
            ("taoffice-ppt", "pptx"),
        ] {
            let source = root.path().join(format!("input.{ext}"));
            let output = root.path().join(format!("{ext}-export.pdf"));
            let target = output.to_str().unwrap();
            fs::write(&source, b"original").unwrap();
            assert_eq!(
                suggested_name(&source, slug, Some("pdf"), None).unwrap(),
                "input - copy.pdf"
            );
            assert!(
                write(
                    &source,
                    slug,
                    target,
                    &[],
                    b"%PDF-1.7 truncated",
                    Some("pdf")
                )
                .is_err()
            );
            assert!(!output.exists());
            let bytes = b"%PDF-1.7\n%%EOF\n";
            write(&source, slug, target, &[], bytes, Some("pdf")).unwrap();
            assert_eq!(fs::read(&output).unwrap(), bytes);
            assert_eq!(fs::read(&source).unwrap(), b"original");
        }
    }

    #[test]
    fn only_visio_can_select_a_drawio_copy() {
        for name in ["layout.vsd", "layout.VSDX"] {
            let source = Path::new(name);
            assert_eq!(
                suggested_name(source, "taoffice-visio", Some("drawio"), None).unwrap(),
                "layout - copy.drawio"
            );
            assert!(suggested_name(source, "taoffice-pdf", Some("drawio"), None).is_err());
        }
    }

    #[test]
    fn drawio_copies_default_to_drawio_and_only_export_verified_vsdx() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("route.DRAWIO");
        let contents = b"<mxGraphModel><root/></mxGraphModel>";
        fs::write(&source, contents).unwrap();
        let slug = "taoffice-visio";
        assert_eq!(
            suggested_name(&source, slug, None, None).unwrap(),
            "route - copy.drawio"
        );
        assert_eq!(
            suggested_name(&source, slug, Some("vsdx"), None).unwrap(),
            "route - copy.vsdx"
        );
        assert!(suggested_name(Path::new("old.vsd"), slug, Some("vsdx"), None).is_err());
        let path = root.path().join("copy.vsdx");
        let destination = path.to_str().unwrap();
        assert!(write(&source, slug, destination, &[], contents, None).is_err());
        assert!(write(&source, slug, destination, &[], contents, Some("vsdx")).is_err());
        assert!(!path.exists());
        let path = root.path().join("copy.drawio");
        write(&source, slug, path.to_str().unwrap(), &[], contents, None).unwrap();
        assert_eq!(fs::read(source).unwrap(), contents);
        assert_eq!(fs::read(path).unwrap(), contents);
    }

    #[test]
    fn publishes_a_copy_and_preserves_existing_source_and_destinations() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("report.pdf");
        let copy = root.path().join("report - copy.pdf");
        let config = root.path().join("app-profile");
        fs::create_dir(&config).unwrap();
        fs::write(&original, b"original").unwrap();
        let protected = [config.as_path()];
        let slug = "taoffice-pdf";
        assert_eq!(
            suggested_name(&original, slug, None, None).unwrap(),
            "report - copy.pdf"
        );
        assert!(
            write(
                &original,
                slug,
                original.to_str().unwrap(),
                &protected,
                b"other",
                None,
            )
            .is_err()
        );
        assert!(
            write(
                &original,
                slug,
                config.join("copy.pdf").to_str().unwrap(),
                &protected,
                b"bytes",
                None,
            )
            .is_err()
        );
        assert!(!config.join("copy.pdf").exists());
        assert!(
            write(
                &original,
                slug,
                copy.to_str().unwrap(),
                &protected,
                b"bytes",
                None,
            )
            .is_ok()
        );
        assert!(
            write(
                &original,
                slug,
                copy.to_str().unwrap(),
                &protected,
                b"replacement",
                None,
            )
            .is_err()
        );
        assert_eq!(fs::read(&original).unwrap(), b"original");
        assert_eq!(fs::read(&copy).unwrap(), b"bytes");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 3);
    }

    #[test]
    fn project_copies_require_the_selected_format_and_preserve_the_source() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("plan.MPX");
        let valid = root.path().join("plan - copy.xml");
        let invalid = root.path().join("other.mpp");
        fs::write(&source, b"original").unwrap();
        let slug = "taoffice-project";
        assert_eq!(
            suggested_name(&source, slug, None, None).unwrap(),
            "plan - copy.xml"
        );
        assert!(write(&source, slug, invalid.to_str().unwrap(), &[], b"xml", None).is_err());
        assert!(!invalid.exists());
        write(&source, slug, valid.to_str().unwrap(), &[], b"xml", None).unwrap();
        for (extension, bytes) in [
            ("xlsx", b"PK\x03\x04".as_slice()),
            ("mpp", b"\xd0\xcf".as_slice()),
        ] {
            let selected = root.path().join(format!("schedule.{extension}"));
            assert_eq!(
                suggested_name(&source, slug, Some(extension), None).unwrap(),
                format!("plan - copy.{extension}")
            );
            write(
                &source,
                slug,
                selected.to_str().unwrap(),
                &[],
                bytes,
                Some(extension),
            )
            .unwrap();
            assert_eq!(fs::read(selected).unwrap(), bytes);
            assert!(suggested_name(&source, "taoffice-word", Some(extension), None).is_err());
        }
        assert_eq!(fs::read(&source).unwrap(), b"original");
        assert_eq!(fs::read(&valid).unwrap(), b"xml");
    }

    #[test]
    fn legacy_copies_require_the_matching_office_package_and_keep_the_original() {
        let root = tempfile::tempdir().unwrap();
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../qa-ui-auto-tests/fixtures/taoffice");
        for (slug, extensions, modern, fixture) in [
            (
                "taoffice-word",
                "DOC odt Rtf",
                "docx",
                "planning-notes.docx",
            ),
            ("taoffice-excel", "XLS xlsb Ods", "xlsx", "quarterly.xlsx"),
            ("taoffice-ppt", "PPT oDp", "pptx", "ppt-review.pptx"),
        ] {
            let bytes = fs::read(fixtures.join(fixture)).unwrap();
            for ext in extensions.split_whitespace() {
                let source = root.path().join(format!("notes.v2.{ext}"));
                let target = root.path().join(format!("notes-{ext}.{modern}"));
                let invalid = root.path().join(format!("duplicate.{ext}"));
                let path = target.to_str().unwrap();
                fs::write(&source, b"legacy document").unwrap();
                assert_eq!(
                    suggested_name(&source, slug, None, None).unwrap(),
                    format!("notes.v2 - copy.{modern}")
                );
                assert!(
                    write(&source, slug, invalid.to_str().unwrap(), &[], &bytes, None).is_err()
                );
                assert!(write(&source, slug, path, &[], b"not a package", None).is_err());
                assert!(!invalid.exists() && !target.exists());
                assert!(suggested_name(&source, slug, Some("rtf"), None).is_err());
                assert_eq!(
                    suggested_name(&source, slug, Some("pdf"), None).unwrap(),
                    "notes.v2 - copy.pdf"
                );
                write(&source, slug, path, &[], &bytes, None).unwrap();
                assert!(write(&source, slug, path, &[], &bytes, None).is_err());
                assert_eq!(fs::read(&source).unwrap(), b"legacy document");
                assert_eq!(fs::read(&target).unwrap(), bytes);
            }
        }
    }

    #[test]
    fn legacy_presentations_suggest_pptx_and_reject_the_input_extension() {
        let root = tempfile::tempdir().unwrap();
        for extension in ["PPT", "oDp"] {
            let source = root.path().join(format!("review.{extension}"));
            fs::write(&source, b"original").unwrap();
            assert_eq!(
                suggested_name(&source, "taoffice-ppt", None, None).unwrap(),
                "review - copy.pptx"
            );
            assert!(
                write(
                    &source,
                    "taoffice-ppt",
                    source.to_str().unwrap(),
                    &[],
                    b"converted",
                    None
                )
                .is_err()
            );
            assert_eq!(fs::read(source).unwrap(), b"original");
        }
    }

    #[test]
    fn a_visio_export_saves_only_the_requested_pdf_or_svg_copy() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("plan.vsdx");
        fs::write(&source, b"diagram").unwrap();
        let slug = "taoffice-visio";
        for ext in ["svg", "pdf"] {
            let filename = suggested_name(&source, slug, Some(ext), None).unwrap();
            assert_eq!(filename, format!("plan - copy.{ext}"));
            let output = root.path().join(filename);
            let path = output.to_str().unwrap();
            assert!(
                write(
                    &source,
                    slug,
                    source.to_str().unwrap(),
                    &[],
                    b"export",
                    Some(ext)
                )
                .is_err()
            );
            write(&source, slug, path, &[], b"export", Some(ext)).unwrap();
            assert!(write(&source, slug, path, &[], b"replacement", Some(ext)).is_err());
            assert_eq!(fs::read(output).unwrap(), b"export");
        }
        assert!(suggested_name(&source, slug, Some("png"), None).is_err());
        assert!(suggested_name(&source, "taoffice-video", Some("pdf"), None).is_err());
        assert_eq!(fs::read(source).unwrap(), b"diagram");
    }

    #[test]
    fn a_media_transcode_saves_only_to_the_authorized_output_extension() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("recording.avi");
        let target = root.path().join("review.webm");
        fs::write(&source, b"source").unwrap();
        assert_eq!(
            suggested_name(&source, "taoffice-video", Some("webm"), None).unwrap(),
            "recording - copy.webm"
        );
        assert!(suggested_name(&source, "taoffice-video", Some("mov"), None).is_err());
        assert!(suggested_name(&source, "taoffice-ppt", Some("webm"), None).is_err());
        assert!(
            write(
                &source,
                "taoffice-video",
                target.to_str().unwrap(),
                &[],
                b"encoded",
                Some("mp4")
            )
            .is_err()
        );
        write(
            &source,
            "taoffice-video",
            target.to_str().unwrap(),
            &[],
            b"encoded",
            Some("webm"),
        )
        .unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"source");
        assert_eq!(fs::read(&target).unwrap(), b"encoded");
    }

    #[test]
    fn image_edits_can_publish_png_and_jpeg_copies() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("photo.jpg");
        fs::write(&source, b"original photo").unwrap();
        for extension in ["png", "jpg"] {
            let name = suggested_name(&source, "taoffice-image", Some(extension), None).unwrap();
            assert_eq!(name, format!("photo - copy.{extension}"));
            let destination = root.path().join(name);
            let result = write(
                &source,
                "taoffice-image",
                destination.to_str().unwrap(),
                &[],
                b"edited photo",
                Some(extension),
            );
            assert!(result.is_ok());
            assert_eq!(fs::read(destination).unwrap(), b"edited photo");
        }
        assert!(suggested_name(&source, "taoffice-image", Some("webp"), None).is_err());
        assert_eq!(fs::read(source).unwrap(), b"original photo");
    }

    #[test]
    fn validates_distinct_pdf_export_suggested_names_and_rejects_unsafe_inputs() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Report.pdf");
        fs::write(&source, b"%PDF-1.7\n%%EOF\n").unwrap();

        assert_eq!(
            suggested_name(&source, "taoffice-pdf", None, Some("Report (page 1).pdf")).unwrap(),
            "Report (page 1).pdf"
        );
        assert_eq!(
            suggested_name(&source, "taoffice-pdf", None, Some("Report (page 2).pdf")).unwrap(),
            "Report (page 2).pdf"
        );
        assert_eq!(
            suggested_name(&source, "taoffice-pdf", None, None).unwrap(),
            "Report - copy.pdf"
        );

        for invalid in [
            "report.pdf",
            "REPORT.PDF",
            "../escape.pdf",
            "dir/part.pdf",
            "dir\\part.pdf",
            "C:part.pdf",
            "bad\nname.pdf",
            "CON.pdf",
            "nul.pdf",
            "COM1.pdf",
            "LPT9.extra.pdf",
            ".pdf",
            "part.exe",
            "trailing .pdf ",
            "",
        ] {
            assert!(
                suggested_name(&source, "taoffice-pdf", None, Some(invalid)).is_err(),
                "expected invalid pdfExportName {invalid:?} to fail"
            );
        }
        assert!(suggested_name(&source, "taoffice-word", None, Some("part.pdf")).is_err());
        assert!(suggested_name(&source, "taoffice-pdf", Some("pdf"), Some("part.pdf")).is_err());
    }
}
