//! A one-document, script-free text browser. stdin is the only source.
//! There is no URL loader, cookie jar, JS engine, CSS or subresource fetch.
use crate::worker_session::web::{page, public_name};
use dom_query::Document;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    process::ExitCode,
};

mod link;

const MAX: usize = 512 * 1024;
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Frame {
    version: String,
    review: String,
    page_id: String,
    target_page_id: Option<String>,
    bytes: usize,
    sha256: String,
}

fn outline(page: &Value, html: &str) -> Option<(Vec<Value>, bool)> {
    if html.contains(['\0', '\u{fffd}']) {
        return None;
    }
    let doc = Document::from(html);
    doc.select("template,script,style,noscript,iframe,object,embed,form,svg,math,nav,aside,footer,[hidden],[inert],[aria-hidden='true'],[style]").remove();
    if doc.select("main").length() != 1 {
        return None;
    }
    // mdBook puts the whole chapter's summary on the final section
    // page. Only that exact terminal sibling may delimit this outline.
    let mut summary = false;
    let (root, section, eligible) = match doc.select("main h1").length() {
        1 => ("h1", "h2", "main h1, main h2, main h3"),
        0 => {
            let roots = doc.select("main h2");
            match roots.length() {
                1 => {}
                2 if page["id"] == "rust-slices" => {
                    let end = roots.iter().nth(1)?;
                    if end.attr("id").as_deref() != Some("summary")
                        || end.text().trim() != "Summary"
                    {
                        return None;
                    }
                    summary = true;
                }
                _ => return None,
            }
            ("h2", "h3", "main h2, main h3, main h4")
        }
        _ => return None,
    };
    let nodes = doc.select(eligible);
    let mut limited = false;
    let mut headings = Vec::new();
    for (i, h) in nodes.iter().enumerate() {
        if summary && i != 0 && h.is(root) {
            break;
        }
        if i >= 24 {
            limited = true;
            break;
        }
        let level = if h.is(root) {
            1
        } else if h.is(section) {
            2
        } else {
            3
        };
        let text = h
            .text()
            .split_ascii_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if (i == 0) != (level == 1)
            || !public_name(&text)
            || (i == 0 && text != page["heading"].as_str()?)
        {
            return None;
        }
        headings.push(json!({"level":level,"text":text}));
    }
    (!headings.is_empty()).then_some((headings, limited))
}

fn snapshot(input: &[u8]) -> Option<Vec<u8>> {
    let split = input.iter().take(512).position(|b| *b == b'\n')?;
    let frame: Frame = serde_json::from_slice(&input[..split]).ok()?;
    let bytes = &input[split + 1..];
    let id = uuid::Uuid::parse_str(&frame.review).ok()?;
    if id.is_nil()
        || id.to_string() != frame.review
        || frame.version != VERSION
        || bytes.len() != frame.bytes
        || !(1..=MAX).contains(&frame.bytes)
        || hex::encode(Sha256::digest(bytes)) != frame.sha256
    {
        return None;
    }
    let item = page(&frame.page_id)?;
    let html = std::str::from_utf8(bytes).ok()?;
    let (headings, limited) = outline(&item, html)?;
    if let Some(target) = &frame.target_page_id {
        return link::proof(&frame, html, target);
    }
    serde_json::to_vec(
        &json!({"review":frame.review,"pageId":frame.page_id,"bytes":frame.bytes,
        "sha256":frame.sha256,"headings":headings,"limited":limited,"version":VERSION}),
    )
    .ok()
}

pub(super) fn run(args: &[String]) -> ExitCode {
    if !args.is_empty()
        || std::env::var_os("HOME").as_deref() != Some(std::ffi::OsStr::new("/tmp/browser"))
        || std::env::current_dir().ok().as_deref() != Some(std::path::Path::new("/tmp/browser"))
        || !std::fs::read_dir(".").is_ok_and(|mut it| it.next().is_none())
    {
        return ExitCode::FAILURE;
    }
    let mut data = Vec::new();
    if std::io::stdin()
        .take((MAX + 513) as u64)
        .read_to_end(&mut data)
        .is_err()
    {
        return ExitCode::FAILURE;
    }
    if let Some(reply) = snapshot(&data)
        && reply.len() <= 16 * 1024
        && std::io::stdout().write_all(&reply).is_ok()
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn envelope(html: &str) -> Vec<u8> {
        let meta = json!({"version":VERSION,"review":"90000000-0000-4000-8000-000000000001",
            "pageId":"rust-slices","bytes":html.len(),"sha256":hex::encode(Sha256::digest(html.as_bytes()))});
        format!("{meta}\n{html}").into_bytes()
    }

    #[test]
    #[ignore = "Pure parsing unit with the optional local Rust documentation component"]
    fn offline_book_chapters_match_the_approved_table() {
        let root = std::path::PathBuf::from(
            std::env::var_os("TAOMNI_QA_RUST_BOOK").expect("local book fixture"),
        );
        for id in ["rust-ownership", "rust-borrowing", "rust-slices"] {
            let entry = page(id).unwrap();
            let name = entry["url"].as_str().unwrap().rsplit('/').next().unwrap();
            let html = std::fs::read_to_string(root.join(name)).unwrap();
            assert!(html.len() <= MAX);
            let (headings, limited) =
                outline(&entry, &html).unwrap_or_else(|| panic!("missing outline for {id}"));
            assert!(!limited);
            assert_eq!(headings[0]["level"], 1);
            assert_eq!(headings[0]["text"], entry["heading"]);
            assert!(headings.iter().any(|item| item["level"] == 2));
        }
    }

    #[test]
    fn r376_mdbook_top_level_heading_is_normalized_and_only_one_chapter_is_allowed() {
        let page = page("rust-slices").unwrap();
        let html = "<main><h2><a>The Slice Type</a></h2><h3>Outer</h3><h4>Inner</h4></main>";
        let (headings, limited) = outline(&page, html).unwrap();
        assert!(!limited);
        assert_eq!(headings,json!([{"level":1,"text":"The Slice Type"},{"level":2,"text":"Outer"},{"level":3,"text":"Inner"}]).as_array().unwrap().clone());
        let end = "<h2 id='summary'>Summary</h2><h3>Separate Chapter</h3></main>";
        let (chapter, limited) = outline(&page, &html.replace("</main>", end)).unwrap();
        assert_eq!(chapter, headings);
        assert!(!limited);
        assert!(
            outline(
                &page,
                &html.replace("</main>", &end.replace("Summary", "Unrelated"))
            )
            .is_none()
        );
        for bad in [
            "<h2>The Slice Type</h2><h2>Other</h2>",
            "<h3>The Slice Type</h3>",
            "<h3>Hidden</h3><h2>The Slice Type</h2>",
        ] {
            assert!(outline(&page, &format!("<main>{bad}</main>")).is_none());
        }
    }

    #[test]
    fn r376_inert_html_outline_omits_external_content_controls_attributes_and_body_text() {
        let html = r#"<h1>Outside</h1><main><h1><a href="/off">The Slice Type</a></h1>
          <script>avoid()</script><iframe src="file:///"><h2>Hidden</h2></iframe>
          <aside><h2>Hidden</h2></aside><h2 hidden>Hidden</h2><h2 style="display:none">Hidden</h2>
          <h2 aria-hidden="true">Hidden</h2><form><h2>Hidden</h2></form><p>A private value</p>
          <h2 id="second"><a href="https://unrelated.invalid/">One   &amp; two</a></h2><h3>Third</h3></main>"#;
        let out = snapshot(&envelope(html)).unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            v["headings"],
            json!([{"level":1,"text":"The Slice Type"},{"level":2,"text":"One & two"},{"level":3,"text":"Third"}])
        );
        assert_eq!(v["limited"], false);
        for secret in [
            "file:",
            "href",
            "Hidden",
            "avoid",
            "private",
            "unrelated",
            "Outside",
        ] {
            assert!(!std::str::from_utf8(&out).unwrap().contains(secret));
        }
    }
    #[test]
    fn r376_different_page_invalid_controls_forged_length_and_mismatched_digest_are_rejected() {
        let header = "<main><h1>The Slice Type</h1>";
        for html in [
            "<main><h1>Login</h1></main>",
            "<main></main>",
            "<main><h1>The Slice Type</h1><h1>Other</h1></main>",
            "<main><h1>The Slice Type</h1><h2>hidden\u{202e}name</h2></main>",
            "<main><h1>The Slice Type</h1><h2>https://other.invalid/</h2></main>",
            "<main><h1>The Slice Type</h1></main><main></main>",
        ] {
            assert!(snapshot(&envelope(html)).is_none());
        }
        let mut request = envelope(header);
        request.push(b' ');
        assert!(snapshot(&request).is_none());
        request.pop();
        *request.last_mut().unwrap() = b' ';
        assert!(snapshot(&request).is_none());
        assert!(snapshot(&envelope(&"x".repeat(MAX + 1))).is_none());
    }
    #[test]
    fn r376_truncation_is_reported_only_if_more_eligible_headings_exist() {
        for more in [false, true] {
            let html = format!(
                "<main><h1>The Slice Type</h1>{}</main>",
                "<h2>Section</h2>".repeat(if more { 24 } else { 23 })
            );
            let reply: Value =
                serde_json::from_slice(&snapshot(&envelope(&html)).unwrap()).unwrap();
            assert_eq!(reply["headings"].as_array().unwrap().len(), 24);
            assert_eq!(reply["limited"], more);
        }
    }
}
