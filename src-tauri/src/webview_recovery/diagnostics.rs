//! Non-sensitive process and memory metrics appended to `webview-recovery.log`
//! when a WebView renderer exits. Never records tab titles, IDs, paths, or
//! user content.

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Instant;

use super::Description;

static STARTED_AT: OnceLock<Instant> = OnceLock::new();

pub(super) fn mark_started() {
    let _ = STARTED_AT.get_or_init(Instant::now);
}

fn uptime_seconds() -> u64 {
    STARTED_AT.get_or_init(Instant::now).elapsed().as_secs()
}

pub(super) fn format_termination_metrics(description: Option<&Description>) -> String {
    let mut parts = vec![format!("uptime_s={}", uptime_seconds())];

    #[cfg(target_os = "linux")]
    {
        if let Some(rss_mb) = read_linux_rss_mb() {
            parts.push(format!("rss_mb={rss_mb}"));
        }
        if let Some((mem_avail_pct, swap_free_pct)) = read_linux_meminfo_pcts() {
            parts.push(format!("mem_avail_pct={mem_avail_pct}"));
            if let Some(swap_pct) = swap_free_pct {
                parts.push(format!("swap_free_pct={swap_pct}"));
            }
        }
    }

    if let Some(summary) = summarize_description_kinds(description) {
        parts.push(summary);
    }

    parts.join(" ")
}

fn summarize_description_kinds(description: Option<&Description>) -> Option<String> {
    let desc = description?;
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for tab in &desc.tabs {
        *counts.entry(tab.kind.as_str()).or_insert(0) += 1;
    }
    if counts.is_empty() {
        return Some("tabs=0".to_owned());
    }
    let kinds = counts
        .into_iter()
        .map(|(kind, count)| {
            let safe: String = kind
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .take(24)
                .collect();
            let label = if safe.is_empty() { "other" } else { &safe };
            format!("{label}:{count}")
        })
        .collect::<Vec<_>>()
        .join(",");
    Some(format!("tabs={} kinds={kinds}", desc.tabs.len()))
}

#[cfg(target_os = "linux")]
fn read_linux_rss_mb() -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if page_size <= 0 {
        return None;
    }
    parse_linux_statm_rss_mb(&statm, page_size as u64)
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_statm_rss_mb(statm: &str, page_size: u64) -> Option<u64> {
    let rss_pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some((rss_pages.saturating_mul(page_size)) / (1024 * 1024))
}

#[cfg(target_os = "linux")]
fn read_linux_meminfo_pcts() -> Option<(u64, Option<u64>)> {
    let content = std::fs::read_to_string("/proc/meminfo").ok()?;
    parse_linux_meminfo_pcts(&content)
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_meminfo_pcts(meminfo: &str) -> Option<(u64, Option<u64>)> {
    let mut mem_total: Option<u64> = None;
    let mut mem_avail: Option<u64> = None;
    let mut swap_total: Option<u64> = None;
    let mut swap_free: Option<u64> = None;

    for line in meminfo.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(val) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        match key {
            "MemTotal:" => mem_total = Some(val),
            "MemAvailable:" => mem_avail = Some(val),
            "SwapTotal:" => swap_total = Some(val),
            "SwapFree:" => swap_free = Some(val),
            _ => {}
        }
    }

    let total = mem_total.filter(|&v| v > 0)?;
    let avail = mem_avail?;
    let mem_pct = avail.saturating_mul(100) / total;
    let swap_pct = match (swap_total, swap_free) {
        (Some(st), Some(sf)) if st > 0 => Some(sf.saturating_mul(100) / st),
        _ => None,
    };
    Some((mem_pct.min(100), swap_pct.map(|p| p.min(100))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webview_recovery::TabDescription;

    #[test]
    fn parses_linux_meminfo_and_statm_percentages() {
        let sample = "\
MemTotal:       32000000 kB
MemFree:          800000 kB
MemAvailable:    6400000 kB
SwapTotal:       2000000 kB
SwapFree:         400000 kB
";
        assert_eq!(parse_linux_meminfo_pcts(sample), Some((20, Some(20))));
        assert_eq!(
            parse_linux_statm_rss_mb("100000 65536 1000 1 0 1 0", 4096),
            Some(256)
        );
    }

    #[test]
    fn summarizes_tab_kinds_without_leaking_titles_or_ids() {
        let desc = Description {
            tabs: vec![
                TabDescription {
                    id: "secret-tab-id".into(),
                    kind: "terminal".into(),
                    title: "prod-db-root@10.0.0.1".into(),
                    saved_session_id: Some("sess-1".into()),
                    terminal_session_id: Some("pty-1".into()),
                },
                TabDescription {
                    id: "tab-2".into(),
                    kind: "file-viewer".into(),
                    title: "confidential.docx".into(),
                    saved_session_id: None,
                    terminal_session_id: None,
                },
                TabDescription {
                    id: "tab-3".into(),
                    kind: "terminal".into(),
                    title: "shell".into(),
                    saved_session_id: None,
                    terminal_session_id: None,
                },
            ],
            active_tab_id: Some("tab-2".into()),
        };
        let summary = summarize_description_kinds(Some(&desc)).expect("summary");
        assert_eq!(summary, "tabs=3 kinds=file-viewer:1,terminal:2");
        assert!(!summary.contains("secret"));
        assert!(!summary.contains("confidential"));
        assert!(!summary.contains("10.0.0.1"));
    }
}
