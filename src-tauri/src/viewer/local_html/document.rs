//! HTML is parsed, not concatenated into srcdoc. Security response headers are
//! authoritative; a second meta CSP helps WebKit custom-protocol compatibility.
//! The bridge message protocol (`taomni-html-preview`) and injected placeholders
//! are unchanged from the migrated viewer implementation so existing clients
//! and QA observers keep working.
use super::context::PreviewContext;
use super::rewrite;
use crate::workspace::viewer_io::decode_text_bytes;
use tauri::utils::html2::{parse_doc, serialize_doc};

use super::context::csp;

#[cfg(test)]
mod tests;

pub(crate) fn document(bytes: &[u8], ctx: &PreviewContext) -> Result<Vec<u8>, String> {
    let (source, _, _) =
        decode_text_bytes(bytes, None).map_err(|error| format!("binary: {error}"))?;
    let document = parse_doc(source);
    // Meta refresh bypasses click mediation. Base can redirect relative URLs;
    // CSP already rejects it, and removing it also avoids engine differences.
    document.select("base, meta[http-equiv]").remove();
    if !ctx.allow_network {
        // Connection hints can run before page scripts, outside fetch/XHR.
        document
            .select("link[rel]")
            .nodes()
            .iter()
            .for_each(|node| {
                if node.attr("rel").is_some_and(|value| {
                    value.split_ascii_whitespace().any(|part| {
                        matches!(
                            part.to_ascii_lowercase().as_str(),
                            "preconnect" | "dns-prefetch" | "prefetch" | "prerender"
                        )
                    })
                }) {
                    node.remove_attr("href");
                }
            });
    }
    if !ctx.allow_scripts {
        document.select("script").remove();
        for node in document.select("*").nodes() {
            for attr in node.attrs() {
                let name = attr.name.local.as_ref();
                if name.starts_with("on") || name == "nonce" {
                    node.remove_attr(name);
                }
            }
        }
    }
    // Observe only the presentation dependencies declared by the local
    // document. Never convert an external reference into a native URL.
    for node in document.select("*").nodes() {
        for attribute in ["src", "poster", "background", "data"] {
            if let Some(value) = node.attr(attribute) {
                rewrite::reference(&value, ctx);
            }
        }
        if node
            .node_name()
            .is_some_and(|name| matches!(name.as_ref(), "a" | "link" | "image" | "use"))
            && let Some(value) = node.attr("href")
        {
            rewrite::reference(&value, ctx);
        }
        if let Some(value) = node.attr("srcset") {
            rewrite::srcset(&value, ctx);
        }
        if let Some(value) = node.attr("style") {
            rewrite::css(&value, ctx);
        }
    }
    for node in document.select("style").nodes() {
        rewrite::css(&node.text(), ctx);
    }
    let head = document.head().ok_or("binary: HTML document has no head")?;
    let bridge = document.tree.new_element("script");
    bridge.set_attr("nonce", &ctx.nonce);
    let script = include_str!("html_bridge.js")
        .replace(
            "__VIEWER_NETWORK_BRIDGE__",
            if ctx.allow_network {
                ""
            } else {
                include_str!("html_network_bridge.js")
            },
        )
        .replace(
            "__VIEWER_TOKEN__",
            &serde_json::to_string(&ctx.token).unwrap(),
        )
        .replace(
            "__VIEWER_ROOT__",
            &serde_json::to_string(ctx.url_root()).unwrap(),
        );
    bridge.set_text(script.as_str());
    head.prepend_child(&bridge);
    let meta = document.tree.new_element("meta");
    meta.set_attr("http-equiv", "Content-Security-Policy");
    meta.set_attr("content", &csp(ctx));
    head.prepend_child(&meta);
    let charset = document.tree.new_element("meta");
    charset.set_attr("charset", "utf-8");
    head.prepend_child(&charset);
    // Never retain a legacy charset after rewriting the response to UTF-8.
    for meta in document.select("meta[charset]").nodes().iter().skip(1) {
        meta.remove_attr("charset");
    }
    Ok(serialize_doc(&document))
}
