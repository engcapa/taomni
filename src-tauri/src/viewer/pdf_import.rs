use flate2::read::{DeflateDecoder, ZlibDecoder};
use pdf_extract::{
    ConvertToFmt, Document, MediaBox, Object, OutputDev, OutputError, PlainTextOutput, Transform,
    output_doc_page,
};
use std::fmt;
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

pub(crate) const MAX_PDF_INPUT_BYTES: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_PDF_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_PDF_PAGE_OUTPUT_BYTES: usize = 512 * 1024;
pub(crate) const MAX_PDF_PAGES: usize = 1_000;
pub(crate) const MAX_PDF_OBJECTS: usize = 50_000;
pub(crate) const MAX_PDF_STREAM_DECOMPRESSED_BYTES: u64 = 8 * 1024 * 1024;
pub(crate) const MAX_PDF_TOTAL_DECOMPRESSED_BYTES: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_PDF_FILTER_CHAIN: usize = 2;
pub(crate) const MAX_PDF_EXTRACT_DURATION: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug)]
pub(crate) struct PdfImportLimits {
    pub max_output_bytes: usize,
    pub max_page_output_bytes: usize,
    pub max_pages: usize,
    pub max_objects: usize,
    pub max_stream_decompressed_bytes: u64,
    pub max_total_decompressed_bytes: u64,
    pub max_duration: Duration,
}

impl Default for PdfImportLimits {
    fn default() -> Self {
        Self {
            max_output_bytes: MAX_PDF_OUTPUT_BYTES,
            max_page_output_bytes: MAX_PDF_PAGE_OUTPUT_BYTES,
            max_pages: MAX_PDF_PAGES,
            max_objects: MAX_PDF_OBJECTS,
            max_stream_decompressed_bytes: MAX_PDF_STREAM_DECOMPRESSED_BYTES,
            max_total_decompressed_bytes: MAX_PDF_TOTAL_DECOMPRESSED_BYTES,
            max_duration: MAX_PDF_EXTRACT_DURATION,
        }
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8], start: usize) -> Option<usize> {
    if needle.is_empty() || start + needle.len() > haystack.len() {
        return None;
    }
    haystack[start..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| start + offset)
}

fn bounded_flate_size(data: &[u8], max_bytes: u64) -> Result<u64, String> {
    let mut scratch = [0u8; 8192];
    // Try standard zlib wrapper first (PDF FlateDecode standard), then raw deflate if header differs.
    let mut total: u64 = 0;
    let mut zlib = ZlibDecoder::new(data);
    let mut zlib_ok = true;
    loop {
        match zlib.read(&mut scratch) {
            Ok(0) => break,
            Ok(n) => {
                total = total.saturating_add(n as u64);
                if total > max_bytes {
                    return Err(format!(
                        "too_large: PDF compressed stream exceeds {max_bytes} byte safety limit"
                    ));
                }
            }
            Err(_) => {
                zlib_ok = false;
                break;
            }
        }
    }
    if zlib_ok && total > 0 {
        return Ok(total);
    }

    let mut raw_total: u64 = 0;
    let mut raw = DeflateDecoder::new(data);
    loop {
        match raw.read(&mut scratch) {
            Ok(0) => break,
            Ok(n) => {
                raw_total = raw_total.saturating_add(n as u64);
                if raw_total > max_bytes {
                    return Err(format!(
                        "too_large: PDF compressed stream exceeds {max_bytes} byte safety limit"
                    ));
                }
            }
            Err(_) => return Ok(0),
        }
    }
    Ok(raw_total)
}

fn count_filter_names(dict_window: &[u8]) -> usize {
    let text = String::from_utf8_lossy(dict_window);
    let mut count = 0usize;
    for token in [
        "/FlateDecode",
        "/Fl",
        "/ASCII85Decode",
        "/A85",
        "/LZWDecode",
        "/LZW",
        "/RunLengthDecode",
        "/RL",
        "/ASCIIHexDecode",
        "/AHx",
    ] {
        count += text.matches(token).count();
    }
    count
}

/// Pre-scan raw PDF streams BEFORE `lopdf::Document::load_mem` parses compressed
/// object streams (`ObjStm`) so Flate zip bombs cannot trigger unbounded allocations.
fn precheck_raw_pdf_streams(bytes: &[u8], limits: PdfImportLimits) -> Result<(), String> {
    let mut cursor = 0usize;
    let mut total_decompressed: u64 = 0;
    let mut stream_count = 0usize;

    while let Some(pos) = find_bytes(bytes, b"stream", cursor) {
        // Ensure "stream" is a standalone keyword followed by LF or CRLF (not "endstream").
        let preceded_by_ident = pos > 0 && bytes[pos - 1].is_ascii_alphabetic();
        let after = pos + 6;
        let payload_start =
            if bytes.get(after) == Some(&b'\r') && bytes.get(after + 1) == Some(&b'\n') {
                Some(after + 2)
            } else if bytes.get(after) == Some(&b'\n') {
                Some(after + 1)
            } else {
                None
            };
        let Some(start) = payload_start.filter(|_| !preceded_by_ident) else {
            cursor = after;
            continue;
        };

        let Some(end_pos) = find_bytes(bytes, b"endstream", start) else {
            break;
        };
        stream_count += 1;
        if stream_count > limits.max_objects {
            return Err("too_large: PDF contains too many streams".into());
        }

        let dict_start = pos.saturating_sub(1024);
        let dict_window = &bytes[dict_start..pos];
        if count_filter_names(dict_window) > MAX_PDF_FILTER_CHAIN {
            return Err("too_large: PDF uses unsupported nested compression filters".into());
        }

        let payload = trim_stream_eol(&bytes[start..end_pos]);
        let mentions_flate = find_bytes(dict_window, b"/FlateDecode", 0).is_some()
            || find_bytes(dict_window, b"/Fl", 0).is_some();
        let looks_zlib = payload.len() >= 2
            && (payload[0] & 0x0f) == 8
            && (((u16::from(payload[0]) << 8) | u16::from(payload[1])) % 31 == 0);

        if mentions_flate || looks_zlib {
            let remaining = limits
                .max_total_decompressed_bytes
                .saturating_sub(total_decompressed);
            let stream_cap = limits.max_stream_decompressed_bytes.min(remaining);
            let expanded = bounded_flate_size(payload, stream_cap)?;
            total_decompressed = total_decompressed.saturating_add(expanded);
            if total_decompressed > limits.max_total_decompressed_bytes {
                return Err(format!(
                    "too_large: PDF decompressed content exceeds {} byte safety limit",
                    limits.max_total_decompressed_bytes
                ));
            }
        }
        cursor = end_pos + 9;
    }

    Ok(())
}

fn trim_stream_eol(mut payload: &[u8]) -> &[u8] {
    if let Some(stripped) = payload.strip_suffix(b"\r\n") {
        payload = stripped;
    } else if let Some(stripped) = payload.strip_suffix(b"\n") {
        payload = stripped;
    } else if let Some(stripped) = payload.strip_suffix(b"\r") {
        payload = stripped;
    }
    payload
}

fn validate_loaded_document(doc: &Document, limits: PdfImportLimits) -> Result<(), String> {
    if doc.is_encrypted() {
        return Err("Encrypted PDF cannot be imported".into());
    }
    if doc.objects.len() > limits.max_objects {
        return Err(format!(
            "too_large: PDF object count exceeds {} limit",
            limits.max_objects
        ));
    }
    let mut total_decompressed: u64 = 0;
    for object in doc.objects.values() {
        let Object::Stream(stream) = object else {
            continue;
        };
        let filters = stream.filters().unwrap_or_default();
        if filters.len() > MAX_PDF_FILTER_CHAIN {
            return Err("too_large: PDF stream filter chain exceeds safety limit".into());
        }
        if filters
            .iter()
            .any(|name| name.eq_ignore_ascii_case(b"FlateDecode") || *name == b"Fl")
        {
            let remaining = limits
                .max_total_decompressed_bytes
                .saturating_sub(total_decompressed);
            let stream_cap = limits.max_stream_decompressed_bytes.min(remaining);
            let expanded = bounded_flate_size(&stream.content, stream_cap)?;
            total_decompressed = total_decompressed.saturating_add(expanded);
            if total_decompressed > limits.max_total_decompressed_bytes {
                return Err(format!(
                    "too_large: PDF decompressed content exceeds {} byte safety limit",
                    limits.max_total_decompressed_bytes
                ));
            }
        }
    }
    Ok(())
}

struct BoundedTextBuffer {
    output: String,
    page_bytes: usize,
    max_page_bytes: usize,
    max_total_bytes: usize,
    limit_error: Option<String>,
}

impl BoundedTextBuffer {
    fn new(max_page_bytes: usize, max_total_bytes: usize) -> Self {
        Self {
            output: String::new(),
            page_bytes: 0,
            max_page_bytes,
            max_total_bytes,
            limit_error: None,
        }
    }

    fn start_page(&mut self) {
        self.page_bytes = 0;
    }
}

impl fmt::Write for BoundedTextBuffer {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.limit_error.is_some() {
            return Err(fmt::Error);
        }
        let added = s.len();
        if self.page_bytes.saturating_add(added) > self.max_page_bytes {
            self.limit_error = Some(format!(
                "too_large: PDF page text exceeds {} byte limit",
                self.max_page_bytes
            ));
            return Err(fmt::Error);
        }
        if self.output.len().saturating_add(added) > self.max_total_bytes {
            self.limit_error = Some(format!(
                "too_large: PDF extracted text exceeds {} byte limit",
                self.max_total_bytes
            ));
            return Err(fmt::Error);
        }
        self.output.push_str(s);
        self.page_bytes += added;
        Ok(())
    }
}

impl<'a> ConvertToFmt for &'a mut BoundedTextBuffer {
    type Writer = &'a mut BoundedTextBuffer;

    fn convert(self) -> Self::Writer {
        self
    }
}

struct BoundedOutputDev<'a> {
    inner: PlainTextOutput<&'a mut BoundedTextBuffer>,
    started: Instant,
    max_duration: Duration,
    ops: usize,
    timeout_error: Option<String>,
}

impl<'a> BoundedOutputDev<'a> {
    fn new(buffer: &'a mut BoundedTextBuffer, started: Instant, max_duration: Duration) -> Self {
        Self {
            inner: PlainTextOutput::new(buffer),
            started,
            max_duration,
            ops: 0,
            timeout_error: None,
        }
    }

    fn check_deadline(&mut self) -> Result<(), OutputError> {
        self.ops = self.ops.wrapping_add(1);
        if self.ops.is_multiple_of(256) && self.started.elapsed() > self.max_duration {
            self.timeout_error = Some("PDF import timed out".into());
            return Err(OutputError::FormatError(fmt::Error));
        }
        Ok(())
    }
}

impl OutputDev for BoundedOutputDev<'_> {
    fn begin_page(
        &mut self,
        page_num: u32,
        media_box: &MediaBox,
        art_box: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        self.check_deadline()?;
        self.inner.begin_page(page_num, media_box, art_box)
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        self.inner.end_page()
    }

    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        spacing: f64,
        font_size: f64,
        char: &str,
    ) -> Result<(), OutputError> {
        self.check_deadline()?;
        self.inner
            .output_character(trm, width, spacing, font_size, char)
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        self.check_deadline()?;
        self.inner.begin_word()
    }

    fn end_word(&mut self) -> Result<(), OutputError> {
        self.inner.end_word()
    }

    fn end_line(&mut self) -> Result<(), OutputError> {
        self.inner.end_line()
    }
}

pub(crate) fn extract_pdf_text_bounded(
    bytes: &[u8],
    limits: PdfImportLimits,
) -> Result<String, String> {
    if !bytes.starts_with(b"%PDF-") {
        return Err("Invalid PDF".into());
    }
    let started = Instant::now();
    precheck_raw_pdf_streams(bytes, limits)?;
    if started.elapsed() > limits.max_duration {
        return Err("PDF import timed out".into());
    }

    let outcome = catch_unwind(AssertUnwindSafe(move || -> Result<String, String> {
        let doc = Document::load_mem(bytes).map_err(|err| format!("Invalid PDF: {err}"))?;
        validate_loaded_document(&doc, limits)?;

        let pages = doc.get_pages();
        if pages.len() > limits.max_pages {
            return Err(format!(
                "too_large: PDF exceeds maximum {} pages for import",
                limits.max_pages
            ));
        }

        let mut buffer =
            BoundedTextBuffer::new(limits.max_page_output_bytes, limits.max_output_bytes);
        for (&page_num, _) in &pages {
            if started.elapsed() > limits.max_duration {
                return Err("PDF import timed out".into());
            }
            buffer.start_page();
            let mut dev = BoundedOutputDev::new(&mut buffer, started, limits.max_duration);
            let page_res = output_doc_page(&doc, &mut dev, page_num);
            let timeout_err = dev.timeout_error.take();
            drop(dev);
            if let Some(err) = timeout_err {
                return Err(err);
            }
            if let Some(err) = buffer.limit_error.take() {
                return Err(err);
            }
            page_res.map_err(|err| err.to_string())?;
        }
        Ok(buffer.output)
    }));

    match outcome {
        Ok(result) => result,
        Err(_) => Err("Failed to parse malformed PDF".into()),
    }
}

pub(crate) fn import_pdf_file(path: &str) -> Result<String, String> {
    let data = super::read_bytes(path, Some(MAX_PDF_INPUT_BYTES))?;
    extract_pdf_text_bounded(&data.bytes, PdfImportLimits::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;

    fn build_minimal_pdf(page_streams: &[(&[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = vec![0usize];

        let push_obj = |out: &mut Vec<u8>, offsets: &mut Vec<usize>, id: usize, body: &[u8]| {
            offsets.push(out.len());
            out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };

        // 1: Catalog, 2: Pages, 3: Font
        push_obj(
            &mut out,
            &mut offsets,
            1,
            b"<< /Type /Catalog /Pages 2 0 R >>",
        );
        let kid_refs: String = (0..page_streams.len())
            .map(|idx| format!("{} 0 R", 4 + idx * 2))
            .collect::<Vec<_>>()
            .join(" ");
        push_obj(
            &mut out,
            &mut offsets,
            2,
            format!(
                "<< /Type /Pages /Kids [{kid_refs}] /Count {} >>",
                page_streams.len()
            )
            .as_bytes(),
        );
        push_obj(
            &mut out,
            &mut offsets,
            3,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        );

        for (idx, (raw_stream, compress)) in page_streams.iter().enumerate() {
            let page_id = 4 + idx * 2;
            let content_id = page_id + 1;
            push_obj(
                &mut out,
                &mut offsets,
                page_id,
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>"
                )
                .as_bytes(),
            );
            let payload = if *compress {
                let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
                enc.write_all(raw_stream).unwrap();
                enc.finish().unwrap()
            } else {
                raw_stream.to_vec()
            };
            let mut stream_obj = Vec::new();
            let filter = if *compress {
                " /Filter /FlateDecode"
            } else {
                ""
            };
            stream_obj.extend_from_slice(
                format!("<< /Length {}{filter} >>\nstream\n", payload.len()).as_bytes(),
            );
            stream_obj.extend_from_slice(&payload);
            stream_obj.extend_from_slice(b"\nendstream");
            push_obj(&mut out, &mut offsets, content_id, &stream_obj);
        }

        let xref_pos = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes(),
        );
        for off in &offsets[1..] {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
                offsets.len()
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn extracts_valid_pdf_text_within_limits() {
        let pdf = build_minimal_pdf(&[(b"BT /F1 12 Tf 72 720 Td (Hello Taomni PDF) Tj ET", false)]);
        let text = extract_pdf_text_bounded(&pdf, PdfImportLimits::default()).unwrap();
        assert!(text.contains("Hello Taomni PDF"), "got: {text:?}");
    }

    #[test]
    fn rejects_flate_zip_bomb_before_full_decompression() {
        // Highly compressible stream expanding past a small configured stream cap.
        let bomb_payload = vec![b'A'; 256 * 1024];
        let pdf = build_minimal_pdf(&[(&bomb_payload, true)]);
        let limits = PdfImportLimits {
            max_stream_decompressed_bytes: 32 * 1024,
            max_total_decompressed_bytes: 64 * 1024,
            ..Default::default()
        };
        let err = extract_pdf_text_bounded(&pdf, limits).unwrap_err();
        assert!(err.contains("too_large"), "unexpected error: {err}");

        // Process remains completely healthy after rejecting a compressed bomb.
        let good = build_minimal_pdf(&[(b"BT /F1 12 Tf 72 720 Td (Recovered OK) Tj ET", false)]);
        let ok = extract_pdf_text_bounded(&good, PdfImportLimits::default()).unwrap();
        assert!(ok.contains("Recovered OK"));
    }

    #[test]
    fn enforces_per_page_and_total_output_byte_caps() {
        let long_text = "X".repeat(200);
        let stream = format!("BT /F1 12 Tf 72 720 Td ({long_text}) Tj ET");
        let pdf = build_minimal_pdf(&[(stream.as_bytes(), false), (stream.as_bytes(), false)]);

        let page_err = extract_pdf_text_bounded(
            &pdf,
            PdfImportLimits {
                max_page_output_bytes: 120,
                max_output_bytes: 1024,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(
            page_err.contains("too_large"),
            "unexpected error: {page_err}"
        );

        let total_err = extract_pdf_text_bounded(
            &pdf,
            PdfImportLimits {
                max_page_output_bytes: 500,
                max_output_bytes: 250,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(
            total_err.contains("too_large"),
            "unexpected error: {total_err}"
        );
    }

    #[test]
    fn rejects_non_pdf_and_malformed_pdf_without_panicking() {
        assert!(extract_pdf_text_bounded(b"not a pdf", PdfImportLimits::default()).is_err());
        assert!(
            extract_pdf_text_bounded(
                b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\n%%EOF",
                PdfImportLimits::default()
            )
            .is_err()
        );
    }
}
