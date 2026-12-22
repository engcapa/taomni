//! Display and final-name policy shared by every native download transport.
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

const MAX_CHARS: usize = 160;
const MAX_BYTES: usize = 255;

fn forbidden(c: char) -> bool {
    c.is_control()
        || c.general_category() == GeneralCategory::Format
        || matches!(
            c,
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\u{2028}' | '\u{2029}'
        )
}
fn reserved(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p).is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

pub(crate) fn safe_selected_filename(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.ends_with([' ', '.'])
        && name.len() <= MAX_BYTES
        && !name.chars().any(forbidden)
        && !reserved(name)
        && !{
            let lower = name.to_ascii_lowercase();
            lower.starts_with(".taomni-") && lower.ends_with(".part")
        }
}

fn bounded(text: &str, chars: usize, bytes: usize) -> String {
    let mut left = bytes;
    text.chars()
        .take(chars)
        .take_while(|c| {
            if c.len_utf8() > left {
                return false;
            }
            left -= c.len_utf8();
            true
        })
        .collect()
}

pub fn sanitize_download_filename(raw: &str) -> String {
    let raw = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let collected: String = raw.chars().filter(|c| !forbidden(*c)).collect();
    let mut name = collected.trim_matches([' ', '.']).to_owned();
    if name.is_empty() {
        return "download".into();
    }
    if reserved(&name) {
        name.insert(0, '_');
    }
    if name.len() <= MAX_BYTES && name.chars().count() <= MAX_CHARS {
        return name;
    }
    let (base, ext) = name
        .rsplit_once('.')
        .filter(|(_, e)| e.chars().count() <= 16)
        .map_or((name.as_str(), String::new()), |(b, e)| {
            (b, format!(".{e}"))
        });
    let mut cut = bounded(base, MAX_CHARS - ext.chars().count(), MAX_BYTES - ext.len());
    cut.truncate(cut.trim_end_matches([' ', '.']).len());
    cut += &ext;
    cut
}

fn active_name(name: &str) -> bool {
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    matches!(
        ext,
        "exe"
            | "dll"
            | "com"
            | "msi"
            | "msp"
            | "msix"
            | "appx"
            | "scr"
            | "pif"
            | "cpl"
            | "lnk"
            | "url"
            | "bat"
            | "cmd"
            | "ps1"
            | "psm1"
            | "vbs"
            | "vbe"
            | "js"
            | "jse"
            | "wsf"
            | "wsh"
            | "hta"
            | "reg"
            | "jar"
            | "sh"
            | "bash"
            | "zsh"
            | "command"
            | "desktop"
            | "app"
            | "appimage"
            | "dmg"
            | "pkg"
            | "deb"
            | "rpm"
            | "apk"
            | "html"
            | "htm"
            | "xhtml"
            | "svg"
            | "svgz"
            | "docm"
            | "xlsm"
            | "pptm"
            | "workflow"
            | "scpt"
    )
}
pub(crate) fn download_risk(
    suggestion: &str,
    selected: &str,
    mime: Option<&str>,
) -> Option<&'static str> {
    let mime = mime
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if active_name(&suggestion.to_ascii_lowercase())
        || active_name(&selected.to_ascii_lowercase())
        || matches!(
            mime.as_str(),
            "application/x-msdownload"
                | "application/vnd.microsoft.portable-executable"
                | "application/x-executable"
                | "application/x-dosexec"
                | "application/x-sh"
                | "application/x-shellscript"
                | "application/x-bat"
                | "application/javascript"
                | "text/javascript"
                | "application/x-desktop"
                | "application/x-apple-diskimage"
                | "application/java-archive"
                | "text/html"
                | "application/xhtml+xml"
                | "image/svg+xml"
        )
    {
        return Some("download-active-content");
    }
    let permitted: &[&str] = match mime.as_str() {
        "application/pdf" => &["pdf"],
        "image/jpeg" => &["jpg", "jpeg", "jpe"],
        "image/png" => &["png"],
        "image/gif" => &["gif"],
        "image/webp" => &["webp"],
        "application/zip" => &["zip"],
        "application/json" => &["json"],
        "audio/mpeg" => &["mp3"],
        "video/mp4" => &["mp4", "m4v"],
        "application/gzip" => &["gz", "tgz"],
        _ => return None,
    };
    [suggestion, selected]
        .into_iter()
        .any(|name| {
            !name.rsplit_once('.').is_some_and(|(_, ext)| {
                permitted
                    .iter()
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            })
        })
        .then_some("download-type-mismatch")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn international_names_are_safe_before_and_after_the_picker() {
        assert_eq!(
            sanitize_download_filename("表\u{202e}格\u{200b}.pdf"),
            "表格.pdf"
        );
        assert_eq!(sanitize_download_filename("COM¹.txt"), "_COM¹.txt");
        let name = sanitize_download_filename(&format!("{}.pdf", "文".repeat(200)));
        assert!(name.ends_with(".pdf") && name.len() <= 255 && name.chars().count() <= 160);
        for bad in [
            "bad:stream",
            "表\u{2066}格.txt",
            "document.",
            "NUL .txt",
            "CONOUT$",
            "x/y",
        ] {
            assert!(!safe_selected_filename(bad), "{bad}");
        }
        assert!(safe_selected_filename("合同（最终）.pdf"));
    }
    #[test]
    fn risk_includes_suggested_type_even_if_a_user_renames_it() {
        assert_eq!(
            download_risk("setup.EXE", "notes.txt", None),
            Some("download-active-content")
        );
        assert_eq!(
            download_risk("a.pdf", "a.txt", Some("application/pdf; charset=utf-8")),
            Some("download-type-mismatch")
        );
        assert_eq!(
            download_risk("a.pdf", "a.pdf", Some("application/pdf")),
            None
        );
        assert_eq!(
            download_risk("blob.bin", "blob.bin", Some("application/octet-stream")),
            None
        );
    }
}
