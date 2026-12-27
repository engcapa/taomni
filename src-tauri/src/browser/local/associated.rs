//! Only declarative, presentation-type dependencies discovered while serving
//! an already authorized document or stylesheet. Never a directory listing,
//! renderer-provided path list or source of network authority.
use std::{collections::BTreeSet, sync::Mutex};
const MAX: usize = 512;
#[derive(Debug, Default)]
pub(crate) struct Associated(Mutex<BTreeSet<String>>);
impl Associated {
    pub(super) fn allows(&self, path: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(path)
    }
    pub(super) fn observe(&self, from: &str, reference: &str) {
        let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if known.len() >= MAX {
            return;
        }
        if let Some(path) = relative(from, reference) {
            known.insert(path);
        }
    }
}
fn relative(from: &str, reference: &str) -> Option<String> {
    let value = reference.trim().split(['?', '#']).next()?;
    if value.is_empty()
        || value.len() > 2048
        || value.starts_with('/')
        || value.contains(['\\', ':'])
    {
        return None;
    }
    let mut base = from.split('/').collect::<Vec<_>>();
    base.pop();
    for raw in value.split('/') {
        if raw.is_empty() {
            return None;
        }
        if raw == "." {
            continue;
        }
        if raw == ".." {
            base.pop()?;
            continue;
        }
        base.push(raw);
    }
    let raw = base.join("/");
    let path = urlencoding::decode(&raw).ok()?.into_owned();
    if path.len() > 2048
        || path.split('/').count() != base.len()
        || path
            .split('/')
            .any(|p| p.is_empty() || p.starts_with('.') || p.trim_end() != p)
        || crate::viewer::paths::safe_relative(&path).is_err()
    {
        return None;
    }
    let ext = std::path::Path::new(&path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "html"
            | "htm"
            | "css"
            | "js"
            | "mjs"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "avif"
            | "svg"
            | "ico"
            | "bmp"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "mp3"
            | "wav"
            | "ogg"
            | "mp4"
            | "webm"
            | "vtt"
    ) {
        return None;
    }
    Some(path)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relative_declared_assets_are_bounded_to_the_document_tree() {
        assert_eq!(
            relative("docs/index.html", "../media/a%20b.png?v=1").as_deref(),
            Some("media/a b.png")
        );
        for value in [
            "notes.txt",
            "/theme.css",
            "../../logo.png",
            "https://example.test/logo.png",
            "../.build/theme.css",
            "pics%2Foutside.png",
        ] {
            assert_eq!(relative("docs/index.html", value), None);
        }
        let a = Associated::default();
        for i in 0..MAX + 3 {
            a.observe("index.html", &format!("file{i}.css"))
        }
        assert!(a.allows("file0.css"));
        assert!(!a.allows(&format!("file{MAX}.css")));
    }
}
