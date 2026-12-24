// Apple Screen Sharing (RFB 003.889) bidirectional clipboard helpers.
//
// macOS `screensharingd` only exposes NSPasteboard sync when the client echoes
// `RFB 003.889\n` and speaks Apple's control messages:
//   0x21 ViewerInfo       (C->S) advertises bit 20 (0x14) and bit 31 (0x1f)
//   0x15 AutoPasteboard   (C->S) selector=1 enables macOS pasteboard monitoring
//   0x14 MiscStatus       (S->C) cmd=2 announces that macOS pasteboard changed
//   0x0b ClipboardFetch   (C->S) requests the full macOS pasteboard payload
//   0x1f ClipboardSend    (both) 16-byte header + Z_SYNC_FLUSH zlib archive
//
// Important wire detail: macOS requires the zlib stream inside 0x1f to be
// sync-flushed (`Z_SYNC_FLUSH`) and NOT finished (`Z_FINISH`); a finished
// stream is silently ignored by `screensharingd`.

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

use crate::clipboard::ClipboardFormats;
use crate::limits::DecodeLimits;

pub const MSG_APPLE_CLIPBOARD_FETCH: u8 = 0x0b;
pub const MSG_APPLE_MISC_STATUS: u8 = 0x14;
pub const MSG_APPLE_AUTO_PASTEBOARD: u8 = 0x15;
pub const MSG_APPLE_CLIPBOARD_SEND: u8 = 0x1f;
pub const MSG_APPLE_VIEWER_INFO: u8 = 0x21;

pub const MISC_STATUS_CLIPBOARD_CHANGED: u16 = 2;

const UTI_UTF8_PLAIN_TEXT: &str = "public.utf8-plain-text";
const UTI_UTF16_PLAIN_TEXT: &str = "public.utf16-plain-text";
const UTI_UTF16_EXTERNAL_PLAIN_TEXT: &str = "public.utf16-external-plain-text";
const UTI_MAC_PLAIN_TEXT: &str = "com.apple.traditional-mac-plain-text";
const UTI_HTML: &str = "public.html";
const UTI_RTF: &str = "public.rtf";

const MAX_PASTEBOARD_ITEMS: u32 = 128;
const MAX_PASTEBOARD_ALIASES: u32 = 64;

/// Build the `0x21` ViewerInfo message with bit 20 (`0x14` MiscStatus) and
/// bit 31 (`0x1f` ClipboardSend) set in the 32-byte MSB-first command mask.
pub fn build_viewer_info() -> Vec<u8> {
    let mut mask = [0u8; 32];
    for bit in [0usize, 2, 3, 20, 31] {
        mask[bit / 8] |= 1u8 << (7 - (bit % 8));
    }
    let mut msg = Vec::with_capacity(4 + 0x3E);
    msg.push(MSG_APPLE_VIEWER_INFO);
    msg.push(0);
    msg.extend_from_slice(&0x003Eu16.to_be_bytes()); // msgSize
    msg.extend_from_slice(&1u16.to_be_bytes()); // msgVersion
    msg.extend_from_slice(&2u32.to_be_bytes()); // app_id (Screen Sharing)
    // app_ver = (6, 1, 0), os_ver = (15, 3, 0)
    for v in [6u32, 1, 0, 15, 3, 0] {
        msg.extend_from_slice(&v.to_be_bytes());
    }
    msg.extend_from_slice(&mask);
    msg
}

/// Build the `0x15` AutoPasteboard message (`selector = 1` start, `2` stop).
pub fn build_auto_pasteboard(enable: bool) -> [u8; 8] {
    let selector = if enable { 1 } else { 2 };
    [MSG_APPLE_AUTO_PASTEBOARD, 0, 0, selector, 0, 0, 0, 0]
}

/// Build the `0x0b` ClipboardFetch message requesting full pasteboard data.
pub fn build_clipboard_fetch() -> [u8; 8] {
    [MSG_APPLE_CLIPBOARD_FETCH, 0, 0, 0, 0, 0, 0, 0]
}

fn push_lp_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), String> {
    let len = u32::try_from(bytes.len())
        .map_err(|_| "Apple pasteboard field exceeds RFB length limit".to_string())?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

fn deflate_sync_flush(raw: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    let mut compressor = Compress::new(Compression::default(), true);
    let mut out = Vec::with_capacity(raw.len().min(65536) + 64);
    let mut chunk = [0u8; 8192];
    let mut offset = 0usize;
    loop {
        let before_in = compressor.total_in();
        let before_out = compressor.total_out();
        let status = compressor
            .compress(&raw[offset..], &mut chunk, FlushCompress::Sync)
            .map_err(|e| format!("Apple clipboard deflate: {e}"))?;
        let consumed = (compressor.total_in() - before_in) as usize;
        let produced = (compressor.total_out() - before_out) as usize;
        offset += consumed;
        if out.len().checked_add(produced).is_none_or(|n| n > max_out) {
            return Err("Apple clipboard compressed payload exceeds configured limit".into());
        }
        out.extend_from_slice(&chunk[..produced]);
        if offset >= raw.len() && (produced < chunk.len() || status == Status::StreamEnd) {
            if out.ends_with(&[0, 0, 0xff, 0xff]) {
                break;
            }
            if consumed == 0 && produced == 0 {
                break;
            }
        }
    }
    Ok(out)
}

fn inflate_sync_flush(payload: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut decoder = Decompress::new(true);
    let mut decoded = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let before_in = decoder.total_in();
        let before_out = decoder.total_out();
        let status = decoder
            .decompress(
                &payload[before_in as usize..],
                &mut chunk,
                FlushDecompress::Sync,
            )
            .map_err(|e| format!("Apple clipboard inflate: {e}"))?;
        let n = (decoder.total_out() - before_out) as usize;
        if decoded
            .len()
            .checked_add(n)
            .is_none_or(|size| size > max_bytes)
        {
            return Err("Apple clipboard decompressed body exceeds configured limit".into());
        }
        decoded.extend_from_slice(&chunk[..n]);
        let consumed = decoder.total_in() as usize;
        if status == Status::StreamEnd {
            return Ok(decoded);
        }
        if n == 0 && decoder.total_in() == before_in {
            if consumed == payload.len() && payload.ends_with(&[0, 0, 0xff, 0xff]) {
                return Ok(decoded);
            }
            return Err("Apple clipboard inflate: incomplete deflate stream".into());
        }
    }
}

/// Build a complete `0x1f` ClipboardSend message for macOS `screensharingd`.
/// Returns `Ok(None)` when `formats` contains no non-empty clipboard payload.
pub fn build_clipboard_send(
    formats: &ClipboardFormats,
    limits: &DecodeLimits,
) -> Result<Option<Vec<u8>>, String> {
    let mut items: Vec<(&str, &[u8])> = Vec::with_capacity(3);
    if let Some(text) = formats.text.as_deref()
        && !text.is_empty()
    {
        items.push((UTI_UTF8_PLAIN_TEXT, text.as_bytes()));
    }
    if let Some(html) = formats.html.as_deref()
        && !html.is_empty()
    {
        items.push((UTI_HTML, html.as_bytes()));
    }
    if let Some(rtf) = formats.rtf.as_deref()
        && !rtf.is_empty()
    {
        items.push((UTI_RTF, rtf.as_bytes()));
    }
    if items.is_empty() {
        return Ok(None);
    }

    let mut raw = Vec::new();
    raw.extend_from_slice(&(items.len() as u32).to_be_bytes());
    for (uti, data) in items {
        limits
            .clipboard_bytes(data.len())
            .map_err(|e| e.to_string())?;
        push_lp_bytes(&mut raw, uti.as_bytes())?;
        raw.extend_from_slice(&0u32.to_be_bytes()); // reserved
        raw.extend_from_slice(&0u32.to_be_bytes()); // alias_count
        push_lp_bytes(&mut raw, data)?;
    }
    if raw.len() > limits.max_clipboard_decompressed_bytes {
        return Err("Apple clipboard payload exceeds configured limit".into());
    }

    let compressed = deflate_sync_flush(&raw, limits.max_clipboard_decompressed_bytes)?;
    let uncomp_len = u32::try_from(raw.len())
        .map_err(|_| "Apple clipboard uncompressed length overflow".to_string())?;
    let comp_len = u32::try_from(compressed.len())
        .map_err(|_| "Apple clipboard compressed length overflow".to_string())?;

    let mut msg = Vec::with_capacity(16 + compressed.len());
    msg.extend_from_slice(&[MSG_APPLE_CLIPBOARD_SEND, 0, 0, 0]);
    msg.extend_from_slice(&0u32.to_be_bytes()); // reserved
    msg.extend_from_slice(&uncomp_len.to_be_bytes());
    msg.extend_from_slice(&comp_len.to_be_bytes());
    msg.extend_from_slice(&compressed);
    Ok(Some(msg))
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn u32(&mut self) -> Result<u32, String> {
        let end = self
            .pos
            .checked_add(4)
            .ok_or_else(|| "Apple pasteboard cursor overflow".to_string())?;
        let slice = self
            .buf
            .get(self.pos..end)
            .ok_or_else(|| "truncated Apple pasteboard integer".to_string())?;
        self.pos = end;
        Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }

    fn lp_bytes(&mut self, max_len: usize) -> Result<&'a [u8], String> {
        let len = self.u32()? as usize;
        if len > max_len {
            return Err("Apple pasteboard field exceeds configured limit".into());
        }
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| "Apple pasteboard field length overflow".to_string())?;
        let slice = self
            .buf
            .get(self.pos..end)
            .ok_or_else(|| "truncated Apple pasteboard field".to_string())?;
        self.pos = end;
        Ok(slice)
    }
}

fn decode_utf16(bytes: &[u8], default_be: bool) -> String {
    let (be, data) = if bytes.starts_with(&[0xfe, 0xff]) {
        (true, &bytes[2..])
    } else if bytes.starts_with(&[0xff, 0xfe]) {
        (false, &bytes[2..])
    } else {
        (default_be, bytes)
    };
    let units: Vec<u16> = data
        .chunks_exact(2)
        .map(|pair| {
            if be {
                u16::from_be_bytes([pair[0], pair[1]])
            } else {
                u16::from_le_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

/// Parse an incoming `0x1f` ClipboardSend body from macOS `screensharingd`.
pub fn parse_clipboard_send(
    promise: u8,
    uncomp_len: u32,
    compressed: &[u8],
    limits: &DecodeLimits,
) -> Result<Option<ClipboardFormats>, String> {
    if promise != 0 || uncomp_len == 0 || compressed.is_empty() {
        return Ok(None);
    }
    if (uncomp_len as usize) > limits.max_clipboard_decompressed_bytes {
        return Err("Apple clipboard uncompressed size exceeds configured limit".into());
    }
    let raw = inflate_sync_flush(compressed, limits.max_clipboard_decompressed_bytes)?;
    if raw.is_empty() {
        return Ok(None);
    }

    let mut cursor = Cursor { buf: &raw, pos: 0 };
    let item_count = cursor.u32()?;
    if item_count > MAX_PASTEBOARD_ITEMS {
        return Err("Apple pasteboard item count exceeds limit".into());
    }

    let mut utf8_text: Option<String> = None;
    let mut utf16_text: Option<String> = None;
    let mut mac_text: Option<String> = None;
    let mut html: Option<String> = None;
    let mut rtf: Option<String> = None;

    for _ in 0..item_count {
        let uti_bytes = cursor.lp_bytes(4096)?;
        let uti = String::from_utf8_lossy(uti_bytes);
        let _reserved = cursor.u32()?;
        let alias_count = cursor.u32()?;
        if alias_count > MAX_PASTEBOARD_ALIASES {
            return Err("Apple pasteboard alias count exceeds limit".into());
        }
        for _ in 0..alias_count {
            let _name = cursor.lp_bytes(4096)?;
            let _val = cursor.lp_bytes(4096)?;
        }
        let data = cursor.lp_bytes(limits.max_clipboard_format_bytes)?;
        if data.is_empty() {
            continue;
        }
        match uti.as_ref() {
            UTI_UTF8_PLAIN_TEXT if utf8_text.is_none() => {
                utf8_text = Some(String::from_utf8_lossy(data).into_owned());
            }
            UTI_UTF16_EXTERNAL_PLAIN_TEXT | UTI_UTF16_PLAIN_TEXT if utf16_text.is_none() => {
                utf16_text = Some(decode_utf16(data, true));
            }
            UTI_MAC_PLAIN_TEXT if mac_text.is_none() => {
                mac_text = Some(data.iter().map(|&b| b as char).collect());
            }
            UTI_HTML if html.is_none() => {
                html = Some(String::from_utf8_lossy(data).into_owned());
            }
            UTI_RTF if rtf.is_none() => {
                rtf = Some(String::from_utf8_lossy(data).into_owned());
            }
            _ => {}
        }
    }

    let text = utf8_text.or(utf16_text).or(mac_text);
    if text.is_none() && html.is_none() && rtf.is_none() {
        return Ok(None);
    }
    Ok(Some(ClipboardFormats { text, html, rtf }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_info_sets_misc_status_and_clipboard_bits() {
        let msg = build_viewer_info();
        assert_eq!(msg.len(), 4 + 0x3E);
        assert_eq!(msg[0], MSG_APPLE_VIEWER_INFO);
        assert_eq!(u16::from_be_bytes([msg[2], msg[3]]), 0x003E);
        let mask = &msg[msg.len() - 32..];
        // Bit 20 (0x14) -> byte 2, bit 3 from MSB (0x08)
        assert_ne!(mask[20 / 8] & (1 << (7 - (20 % 8))), 0);
        // Bit 31 (0x1f) -> byte 3, bit 0 from LSB (0x01)
        assert_ne!(mask[31 / 8] & (1 << (7 - (31 % 8))), 0);
    }

    #[test]
    fn clipboard_send_roundtrips_utf8_html_and_rtf_with_sync_flush() {
        let input = ClipboardFormats {
            text: Some("Hello 你好 🚀".into()),
            html: Some("<b>Hello</b>".into()),
            rtf: Some("{\\rtf1 Hello}".into()),
        };
        let limits = DecodeLimits::default();
        let wire = build_clipboard_send(&input, &limits).unwrap().unwrap();
        assert_eq!(wire[0], MSG_APPLE_CLIPBOARD_SEND);
        assert_eq!(wire[2], 0); // promise = 0
        let uncomp_len = u32::from_be_bytes([wire[8], wire[9], wire[10], wire[11]]);
        let comp_len = u32::from_be_bytes([wire[12], wire[13], wire[14], wire[15]]) as usize;
        let payload = &wire[16..];
        assert_eq!(payload.len(), comp_len);
        // Must end with Z_SYNC_FLUSH marker, not a finished zlib trailer.
        assert!(payload.ends_with(&[0, 0, 0xff, 0xff]));

        let decoded = parse_clipboard_send(0, uncomp_len, payload, &limits)
            .unwrap()
            .unwrap();
        assert_eq!(decoded.text.as_deref(), Some("Hello 你好 🚀"));
        assert_eq!(decoded.html.as_deref(), Some("<b>Hello</b>"));
        assert_eq!(decoded.rtf.as_deref(), Some("{\\rtf1 Hello}"));
    }

    #[test]
    fn empty_or_promise_clipboard_returns_none() {
        let limits = DecodeLimits::default();
        assert!(
            build_clipboard_send(&ClipboardFormats::default(), &limits)
                .unwrap()
                .is_none()
        );
        assert!(
            parse_clipboard_send(1, 10, &[0x78, 0x9c], &limits)
                .unwrap()
                .is_none()
        );
        assert!(
            parse_clipboard_send(0, 0, &[0x78, 0x9c], &limits)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn parses_utf16_and_latin1_fallbacks() {
        let limits = DecodeLimits::default();
        let mut raw = Vec::new();
        raw.extend_from_slice(&2u32.to_be_bytes());
        // Item 1: mac traditional latin-1
        push_lp_bytes(&mut raw, UTI_MAC_PLAIN_TEXT.as_bytes()).unwrap();
        raw.extend_from_slice(&0u32.to_be_bytes());
        raw.extend_from_slice(&0u32.to_be_bytes());
        push_lp_bytes(&mut raw, &[b'c', b'a', b'f', 0xe9]).unwrap();
        // Item 2: UTF-16-BE
        push_lp_bytes(&mut raw, UTI_UTF16_PLAIN_TEXT.as_bytes()).unwrap();
        raw.extend_from_slice(&0u32.to_be_bytes());
        raw.extend_from_slice(&0u32.to_be_bytes());
        let utf16_be: Vec<u8> = "你好".encode_utf16().flat_map(u16::to_be_bytes).collect();
        push_lp_bytes(&mut raw, &utf16_be).unwrap();

        let compressed = deflate_sync_flush(&raw, limits.max_clipboard_decompressed_bytes).unwrap();
        let parsed = parse_clipboard_send(0, raw.len() as u32, &compressed, &limits)
            .unwrap()
            .unwrap();
        // UTF-16 takes precedence over traditional mac latin-1.
        assert_eq!(parsed.text.as_deref(), Some("你好"));
    }

    #[test]
    fn rejects_oversized_uncompressed_length() {
        let mut limits = DecodeLimits::default();
        limits.max_clipboard_decompressed_bytes = 64;
        assert!(parse_clipboard_send(0, 128, &[0x78, 0x9c], &limits).is_err());
    }
}
