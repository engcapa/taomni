//! Opt-in Linux observations of the benchmark and its descendants. The only
//! exported data are aggregate RSS, counts, timings and the sampling phase.
//! The sum includes shared mappings once per process. It is not a PSS value.
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::Path,
    time::{Duration, Instant},
};

const PROCESSES: usize = 256;
const THREADS: usize = 4096;
const MAX_SAFE: u64 = (1 << 53) - 1;
#[path = "orchestration_process_interval.rs"]
mod interval;

const PHASES: [&str; 4] = ["baseline", "blocked", "settled", "reopened"];

fn invalid() -> io::Error {
    io::Error::other("incomplete benchmark process tree")
}

fn bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    fs::File::open(path)?.take(65537).read_to_end(&mut out)?;
    if out.len() > 65536 {
        return Err(invalid());
    }
    Ok(out)
}

fn decimal<T: std::str::FromStr>(s: &str) -> io::Result<T> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    s.parse().map_err(|_| invalid())
}

#[derive(Debug, Eq, PartialEq)]
struct Identity {
    parent: u32,
    start: u64,
}

fn identity(stat: &[u8], pid: u32) -> io::Result<Identity> {
    // Process names can contain whitespace, newlines, ')' and non-UTF8 bytes.
    if !stat.starts_with(format!("{pid} (").as_bytes()) {
        return Err(invalid());
    }
    let end = stat.iter().rposition(|&b| b == b')').ok_or_else(invalid)?;
    let tail = std::str::from_utf8(&stat[end + 1..]).map_err(|_| invalid())?;
    let mut fields = tail.split_ascii_whitespace();
    // Fields 3 (state), 4 (parent PID) and 22 (start ticks).
    if matches!(fields.next(), None | Some("Z" | "X" | "x")) {
        return Err(invalid());
    }
    Ok(Identity {
        parent: decimal(fields.next().ok_or_else(invalid)?)?,
        start: decimal(fields.nth(17).ok_or_else(invalid)?)?,
    })
}

fn rss(status: &[u8]) -> io::Result<u64> {
    let mut lines = status
        .split(|&b| b == b'\n')
        .filter_map(|s| s.strip_prefix(b"VmRSS:"));
    let line = std::str::from_utf8(lines.next().ok_or_else(invalid)?).map_err(|_| invalid())?;
    let mut fields = line.split_ascii_whitespace();
    let size: u64 = decimal(fields.next().ok_or_else(invalid)?)?;
    if !(1..=MAX_SAFE).contains(&size)
        || fields.next() != Some("kB")
        || fields.next().is_some()
        || lines.next().is_some()
    {
        return Err(invalid());
    }
    Ok(size)
}

struct Census {
    identities: BTreeMap<u32, Identity>,
    root_kb: u64,
    total_kb: u64,
}

fn census(proc: &Path, root: u32) -> io::Result<Census> {
    let mut stack = vec![(root, None)];
    let mut seen = BTreeSet::from([root]);
    let mut threads = 0usize;
    let mut result = Census {
        identities: BTreeMap::new(),
        root_kb: 0,
        total_kb: 0,
    };
    while let Some((pid, parent)) = stack.pop() {
        let dir = proc.join(pid.to_string());
        let original = identity(&bytes(&dir.join("stat"))?, pid)?;
        if parent.is_some_and(|p| p != original.parent) {
            return Err(invalid());
        }
        let size = rss(&bytes(&dir.join("status"))?)?;
        if pid == root {
            result.root_kb = size;
        }
        result.total_kb = result
            .total_kb
            .checked_add(size)
            .filter(|v| *v <= MAX_SAFE)
            .ok_or_else(invalid)?;
        // Children are listed per spawning thread, not just on the leader.
        let mut leader = false;
        for entry in fs::read_dir(dir.join("task"))? {
            let entry = entry?;
            threads += 1;
            if threads > THREADS || !entry.file_type()?.is_dir() {
                return Err(invalid());
            }
            let tid: u32 = decimal(entry.file_name().to_str().ok_or_else(invalid)?)?;
            leader |= tid == pid;
            let children = bytes(&entry.path().join("children"))?;
            for raw in std::str::from_utf8(&children)
                .map_err(|_| invalid())?
                .split_ascii_whitespace()
            {
                let child: u32 = decimal(raw)?;
                if child == 0 || seen.len() >= PROCESSES || !seen.insert(child) {
                    return Err(invalid());
                }
                stack.push((child, Some(pid)));
            }
        }
        if !leader || original != identity(&bytes(&dir.join("stat"))?, pid)? {
            return Err(invalid());
        }
        result.identities.insert(pid, original);
    }
    Ok(result)
}

fn stable(
    mut read: impl FnMut() -> io::Result<Census>,
    min_children: usize,
) -> io::Result<(Census, u8)> {
    for attempt in 1..=3 {
        if let Ok(before) = read()
            && let Ok(after) = read()
            && before.identities == after.identities
            && after.identities.len() > min_children
        {
            return Ok((after, attempt));
        }
        if attempt < 3 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    Err(invalid())
}

pub(super) fn enabled() -> bool {
    let Some(mode) = std::env::var_os("TAOMNI_PERF_PROCESS_TREE") else {
        return false;
    };
    assert!(mode == "1", "invalid process tree sampling mode");
    true
}

pub(super) fn interval_enabled(with_tree: bool) -> bool {
    let Some(mode) = std::env::var_os("TAOMNI_PERF_PROCESS_TREE_INTERVAL") else {
        return false;
    };
    assert!(
        with_tree && mode == "1",
        "invalid process tree interval mode"
    );
    true
}

pub(super) struct Sampler {
    workers: usize,
    samples: Vec<Value>,
    peak: u64,
    interval: Option<interval::Sampler>,
}

impl Sampler {
    pub(super) fn new(workers: usize) -> Self {
        Self {
            workers,
            samples: Vec::new(),
            peak: 0,
            interval: None,
        }
    }

    pub(super) fn with_interval(mut self) -> Self {
        assert!(self.samples.is_empty() && self.interval.is_none());
        self.interval = Some(interval::Sampler::new());
        self
    }

    pub(super) fn observe(&mut self, phase: &str) -> io::Result<()> {
        self.capture(phase, || census(Path::new("/proc"), std::process::id()))
    }

    fn capture(&mut self, phase: &str, read: impl FnMut() -> io::Result<Census>) -> io::Result<()> {
        if PHASES.get(self.samples.len()) != Some(&phase) {
            return Err(invalid());
        }
        if phase == "reopened"
            && let Some(probe) = &mut self.interval
        {
            probe.stop_before_reopen();
        }
        let start = Instant::now();
        let min = if phase == "blocked" { self.workers } else { 0 };
        let (sample, attempts) = stable(read, min)?;
        let end = Instant::now();
        self.peak = self.peak.max(sample.total_kb);
        self.samples.push(json!({
            "phase":phase, "workers":self.workers, "attempts":attempts,
            "walkUs":end.duration_since(start).as_micros().max(1) as u64,
            "descendants":sample.identities.len() - 1,
            "coreRssKb":sample.root_kb, "descendantRssKb":sample.total_kb - sample.root_kb,
            "totalRssKb":sample.total_kb,
        }));
        if let Some(probe) = &mut self.interval {
            probe.endpoint(phase, start, end);
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Value {
        assert_eq!(self.samples.len(), PHASES.len());
        let mut report = json!({"samples": self.samples, "sampledPeakRssKb": self.peak});
        if let Some(interval) = self.interval {
            report["interval"] = interval.finish(self.peak);
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(dir: &Path, pid: u32, ppid: u32, kb: u64, children: &str) {
        let task = dir.join(pid.to_string());
        let threads = task.join("task").join(pid.to_string());
        fs::create_dir_all(&threads).unwrap();
        let stat = format!(
            "{pid} (hidden )\n ) S {ppid} {}1234 10 80\n",
            "0 ".repeat(17)
        );
        fs::write(task.join("stat"), stat).unwrap();
        fs::write(
            task.join("status"),
            format!("Name:\thidden\nVmRSS:\t{kb} kB\n"),
        )
        .unwrap();
        fs::write(threads.join("children"), children).unwrap();
    }

    #[test]
    fn r2356_sums_descendants_of_all_threads_and_only_emits_aggregates() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        node(root, 11111, 0, 12, "");
        node(root, 22222, 11111, 21, "33333 ");
        node(root, 33333, 22222, 40, "");
        let second = root.join("11111/task/44444");
        fs::create_dir(&second).unwrap();
        fs::write(second.join("children"), "22222 ").unwrap();
        let mut probe = Sampler::new(1);
        assert!(probe.capture("blocked", || census(root, 11111)).is_err());
        for phase in PHASES {
            node(root, 11111, 0, if phase == "settled" { 45 } else { 12 }, "");
            probe.capture(phase, || census(root, 11111)).unwrap();
        }
        let output = probe.finish();
        let first = &output["samples"][0];
        assert_eq!(first["totalRssKb"], 73);
        assert_eq!(first["descendantRssKb"], 61);
        assert_eq!(first["descendants"], 2);
        assert_eq!(first["attempts"], 1);
        assert_eq!(output["sampledPeakRssKb"], 106);
        for private in ["11111", "22222", "33333", "44444", "hidden", "1234"] {
            let mut scrubbed = output.clone();
            for s in scrubbed["samples"].as_array_mut().unwrap() {
                s.as_object_mut().unwrap().remove("walkUs");
            }
            assert!(!scrubbed.to_string().contains(private));
        }
    }

    #[test]
    fn r2356_refuses_duplicate_cycles_changed_parents_or_incomplete_process_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        node(root, 1, 0, 23, "2");
        assert!(census(root, 1).is_err());
        node(root, 2, 42, 21, "");
        assert!(census(root, 1).is_err());
        for children in ["2 2", "1", "-1", "../dir", "0", "2 3"] {
            node(root, 2, 1, 21, "");
            node(root, 1, 0, 10, children);
            assert!(census(root, 1).is_err());
        }
        node(root, 1, 0, MAX_SAFE, "2");
        assert!(census(root, 1).is_err());
        node(root, 1, 0, 1, "2");
        node(root, 2, 1, 1, "1");
        assert!(census(root, 1).is_err());
        node(root, 2, 1, 1, "");
        fs::remove_file(root.join("2/task/2/children")).unwrap();
        assert!(census(root, 1).is_err());
    }

    #[test]
    fn r2356_requires_stable_members_before_recording_the_second_snapshot() {
        let mut pass = 0;
        let mut sample = |start, total| {
            pass += 1;
            Ok(Census {
                identities: BTreeMap::from([(1, Identity { parent: 0, start })]),
                root_kb: total,
                total_kb: total,
            })
        };
        let mut attempts = [(1, 90), (2, 10), (3, 20), (3, 30)].into_iter();
        let (result, count) = stable(
            || {
                let (start, total) = attempts.next().unwrap();
                sample(start, total)
            },
            0,
        )
        .unwrap();
        assert_eq!((result.total_kb, count), (30, 2));
        assert!(stable(|| sample(1, 12), 1).is_err());
        assert_eq!(pass, 10);
    }

    #[test]
    fn r2356_rejects_malformed_status_missing_ticks_and_zombies() {
        let stat = [
            b"7 (comm)\xff\n)) S 9 ".as_slice(),
            "1 ".repeat(17).as_bytes(),
            b"92 14",
        ]
        .concat();
        assert_eq!(
            identity(&stat, 7).unwrap(),
            Identity {
                parent: 9,
                start: 92
            }
        );
        assert!(identity(&stat, 8).is_err());
        assert!(identity(b"7 (comm) S 7 1", 7).is_err());
        assert!(identity(b"7 (comm) Z 7 1", 7).is_err());
        for status in [
            "",
            "VmRSS: 0 kB",
            "VmRSS: 1 MB",
            "VmRSS: 5 kB\nVmRSS: 5 kB",
            "VmRSS: 4 kB x",
        ] {
            assert!(rss(status.as_bytes()).is_err());
        }
    }
}
