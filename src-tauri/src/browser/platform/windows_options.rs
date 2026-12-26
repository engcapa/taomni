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

#[cfg(any(windows, test))]
pub(super) fn map_fixture(arguments: &mut String, port: &str) {
    if let Ok(port @ 1024..) = port.parse::<u16>() {
        arguments.push_str(&format!(
            " --host-resolver-rules=\"MAP browser.taomni.test:{port} 127.0.0.1:{port}\""
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixture_dns_is_restricted_to_one_unprivileged_port() {
        let mut args = browser_arguments(None);
        for invalid in ["", "0", "443", "65536", "9000, MAP * localhost"] {
            map_fixture(&mut args, invalid);
            assert_eq!(args, browser_arguments(None));
        }
        map_fixture(&mut args, "50001");
        assert!(args.ends_with("MAP browser.taomni.test:50001 127.0.0.1:50001\""));
    }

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
