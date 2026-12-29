//! Discover local dependencies in declared markup and stylesheets. The
//! association set validates paths. No resource receives a rewritten URL.
use super::context::PreviewContext;
use regex::Regex;
use std::sync::OnceLock;

pub(super) fn reference(value: &str, ctx: &PreviewContext) {
    if let Some((set, from)) = &ctx.associated {
        set.observe(from, value);
    }
}

pub(super) fn css(source: &str, ctx: &PreviewContext) {
    if ctx.associated.is_none() {
        return;
    }
    static URLS: OnceLock<Regex> = OnceLock::new();
    static IMPORTS: OnceLock<Regex> = OnceLock::new();
    let urls = URLS.get_or_init(|| {
        Regex::new(r#"(?is)url\(\s*(?:"([^"\\]*)"|'([^'\\]*)'|([^)'"\\]*))\s*\)"#).unwrap()
    });
    let imports = IMPORTS
        .get_or_init(|| Regex::new(r#"(?is)@import\s+(?:"([^"\\]*)"|'([^'\\]*)')"#).unwrap());
    for pattern in [urls, imports] {
        for captures in pattern.captures_iter(source) {
            if let Some(value) = captures.iter().skip(1).flatten().next() {
                reference(value.as_str(), ctx);
            }
        }
    }
}

pub(super) fn srcset(value: &str, ctx: &PreviewContext) {
    if ctx.associated.is_none() {
        return;
    }
    // A candidate URL is one non-space token. A comma inside it (notably
    // a data URL) must never be interpreted as another relative asset.
    let mut rest = value;
    while !rest.is_empty() {
        rest = rest.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
        let end = rest
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(rest.len());
        let (source, descriptors) = rest.split_at(end);
        if !source.is_empty() {
            reference(source.trim_end_matches(','), ctx);
        }
        rest = if source.ends_with(',') {
            descriptors
        } else {
            descriptors.split_once(',').map_or("", |(_, next)| next)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::local_html::associated::Associated;
    use std::sync::Arc;

    fn document() -> (PreviewContext, Arc<Associated>) {
        let mut ctx = PreviewContext::new("0123456789abcdef0123456789abcdef", "nonce", false);
        let assets = Arc::new(Associated::default());
        ctx.associated = Some((assets.clone(), "docs/report.html".into()));
        (ctx, assets)
    }

    #[test]
    fn absolute_external_reserved_and_credential_bearing_references_never_grant_files() {
        let (ctx, assets) = document();
        for address in [
            "https://example.com/picture.png",
            "http://user:pass@example.com/picture.png",
            "//example.com/picture.png",
            "http://taomni-preview.localhost/picture.png",
            "http://tauri.localhost/picture.png",
            "data:image/png;base64,AA",
            "blob:abc",
            "#anchor",
        ] {
            reference(address, &ctx);
            assert!(!assets.allows(address));
        }
        assert!(!assets.allows("picture.png"));
        assert!(!assets.allows("docs/picture.png"));
    }

    #[test]
    fn css_relative_assets_are_scoped_to_the_declaring_sheet_and_never_remote_bases() {
        let (ctx, assets) = document();
        css(
            r#"@import "theme.css"; @import url('https://example.com/a.css');
            body{background:url('../assets/logo.png?v=2')} p{src:url(font.woff2)}
            div{background:url(https://user:password@example.org/secret.jpg)}"#,
            &ctx,
        );
        assert!(assets.allows("docs/theme.css"));
        assert!(assets.allows("assets/logo.png"));
        assert!(assets.allows("docs/font.woff2"));
        assert!(!assets.allows("docs/a.css"));
        assert!(!assets.allows("docs/secret.jpg"));
    }

    #[test]
    fn srcset_observes_local_candidates_without_granting_data_or_remote_fragments() {
        let (ctx, assets) = document();
        srcset("a.png 1x, ../b.png 2x, https://example.com/c.png 3x", &ctx);
        srcset(
            "first.png 1x,data:image/png;base64,not-a-file.png 2x, last.png 3x",
            &ctx,
        );
        assert!(assets.allows("docs/first.png"));
        assert!(assets.allows("docs/last.png"));
        assert!(assets.allows("docs/a.png"));
        assert!(assets.allows("b.png"));
        assert!(!assets.allows("docs/c.png"));
        assert!(!assets.allows("docs/not-a-file.png"));
    }
}
