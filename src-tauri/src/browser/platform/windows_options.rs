//! Pure WebView2 route options, unit-tested on every build host.
/// Fixed browser arguments for a route. Direct mode never consults system or
/// environment proxies; proxy routes send every target (including loopback)
/// through the explicit proxy.
pub(super) fn browser_arguments(proxy_url: Option<&str>) -> String {
    let mut arguments = String::from("--disable-features=msWebOOUI,msPdfOOUI");
    match proxy_url {
        Some(proxy) => {
            arguments.push_str(" --proxy-server=");
            arguments.push_str(proxy);
            // Chromium bypasses loopback by default; an explicit route must
            // also govern loopback targets (the Linux forwarder behaves so).
            arguments.push_str(" --proxy-bypass-list=<-loopback>");
        }
        None => arguments.push_str(" --no-proxy-server"),
    }
    arguments
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neither_route_disables_system_reputation_or_adds_an_implicit_proxy_fallback() {
        let direct = browser_arguments(None);
        let proxied = browser_arguments(Some("http://127.0.0.1:28370"));
        for value in [&direct, &proxied] {
            assert!(!value.to_ascii_lowercase().contains("smartscreen"));
        }
        assert!(direct.split_whitespace().any(|s| s == "--no-proxy-server"));
        assert!(!direct.contains("--proxy-server="));
        assert!(!proxied.contains("--no-proxy-server"));
        assert!(
            proxied
                .split_whitespace()
                .any(|s| s == "--proxy-server=http://127.0.0.1:28370")
        );
        assert!(proxied.contains("--proxy-bypass-list=<-loopback>"));
    }
}
