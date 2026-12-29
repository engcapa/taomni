//! Text-mode activation accepts only the document's real previous/next
//! anchor. No server-provided URL crosses into Core's loader.
use super::{Frame, VERSION};
use crate::worker_session::web::{direction, page};
use dom_query::Document;
use serde_json::json;

fn linked(html: &str, source: &str, target: &str) -> Option<&'static str> {
    let relation = direction(source, target)?;
    let to = page(target)?;
    let expected = to["url"].as_str()?.rsplit('/').next()?;
    let doc = Document::from(html);
    if !doc.select("base,meta[http-equiv='refresh' i]").is_empty() {
        return None;
    }
    doc.select("template,script,style,noscript,iframe,object,embed,form,svg,math,[hidden],[inert],[aria-hidden='true'],[style]").remove();
    // The static book has a desktop and a mobile copy. Both must agree.
    let mut found = 0;
    for link in doc.select("a[rel]").iter() {
        let rel = link.attr("rel")?;
        let tokens = rel.split_ascii_whitespace().collect::<Vec<_>>();
        if !tokens.contains(&relation) {
            continue;
        }
        found += 1;
        if found > 2
            || link
                .is("[onclick],[target],[download],[ping],[referrerpolicy],[aria-disabled='true']")
            || !(tokens.as_slice() == [relation] || tokens.as_slice() == [relation, "prefetch"])
        {
            return None;
        }
        let raw = link.attr("href")?;
        let name = raw.strip_prefix("./").unwrap_or(raw.as_ref());
        if name != expected {
            return None;
        }
    }
    (found > 0).then_some(relation)
}

pub(super) fn proof(frame: &Frame, html: &str, to: &str) -> Option<Vec<u8>> {
    let rel = linked(html, &frame.page_id, to)?;
    serde_json::to_vec(
        &json!({"version":VERSION,"review":frame.review,"pageId":frame.page_id,
        "targetPageId":to,"relation":rel,"bytes":frame.bytes,"sha256":frame.sha256}),
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    const FROM: &str = "rust-borrowing";
    const TO: &str = "rust-slices";
    const GOOD: &str = "<a rel='next prefetch' href='ch04-03-slices.html'>Next</a>";

    #[test]
    fn r386_activate_only_a_visible_adjacent_chapter_with_consistent_desktop_and_mobile_links() {
        assert_eq!(linked(GOOD, FROM, TO), Some("next"));
        let mobile = "<nav><a rel='next' href='./ch04-03-slices.html'>Continue</a></nav>";
        assert_eq!(linked(&format!("{GOOD}{mobile}"), FROM, TO), Some("next"));
        assert_eq!(linked(&format!("{GOOD}{mobile}{GOOD}"), FROM, TO), None);
        assert_eq!(
            linked(
                &format!("{GOOD}{}", mobile.replace("slices", "other")),
                FROM,
                TO
            ),
            None
        );
        assert_eq!(linked(GOOD, "rust-ownership", TO), None);
        assert_eq!(linked(GOOD, TO, FROM), None);
        assert_eq!(
            linked(
                "<a rel='prev' href='ch04-02-references-and-borrowing.html'>previous</a>",
                TO,
                FROM
            ),
            Some("prev")
        );
    }

    #[test]
    fn r386_changed_href_base_script_hidden_container_and_ambiguous_relations_never_navigate() {
        for prefix in [
            "<base href='https://other.invalid/'>",
            "<meta http-equiv='Refresh' content='0'>",
            "<div hidden>",
            "<div inert>",
            "<template>",
            "<section aria-hidden='true'>",
            "<form>",
            "<div style='opacity:0'>",
        ] {
            assert!(
                linked(&format!("{prefix}{GOOD}"), FROM, TO).is_none(),
                "{prefix}"
            );
        }
        for attr in [
            "onclick='follow()'",
            "target='_blank'",
            "download",
            "aria-disabled='true'",
            "ping='/other'",
        ] {
            assert!(linked(&GOOD.replace("<a ", &format!("<a {attr} ")), FROM, TO).is_none());
        }
        for path in [
            "/book/ch04-03-slices.html",
            "../ch04-03-slices.html",
            "ch04-03-slices.html?x",
            "ch04-03-slices.html#x",
            "//other.invalid/ch04-03-slices.html",
            "javascript:void(0)",
            "data:text/plain,a",
            "%2e/ch04-03-slices.html",
        ] {
            assert!(linked(&GOOD.replace("ch04-03-slices.html", path), FROM, TO).is_none());
        }
        assert!(linked(&GOOD.replace("next prefetch", "prev next"), FROM, TO).is_none());
    }

    #[test]
    #[ignore = "Pure parsing of the four links in a local Rust documentation component"]
    fn offline_book_navigation_matches_the_catalog_in_both_directions() {
        let root = std::path::PathBuf::from(
            std::env::var_os("TAOMNI_QA_RUST_BOOK").expect("local book fixture"),
        );
        for (from, to, rel) in [
            ("rust-ownership", FROM, "next"),
            (FROM, "rust-ownership", "prev"),
            (FROM, TO, "next"),
            (TO, FROM, "prev"),
        ] {
            let source = page(from).unwrap();
            let name = source["url"].as_str().unwrap().rsplit('/').next().unwrap();
            let html = std::fs::read_to_string(root.join(name)).unwrap();
            assert_eq!(linked(&html, from, to), Some(rel));
        }
    }
}
