//! Opt-in periodic observations, not an exact high-water mark. Observe only
//! the original benchmark process tree, never unrelated host processes.
use super::{Census, PHASES, census, stable};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const POLL_DELAY_US: u64 = 100_000;
const MAX_OBSERVATIONS: usize = 2048;

fn offset(origin: Instant, at: Instant) -> u64 {
    u64::try_from(at.duration_since(origin).as_micros()).unwrap()
}

struct Observation {
    start: u64,
    end: u64,
    // Never include the private census identities, even after successful
    // stable observation. Store only the bounded aggregate.
    reading: Option<(u8, usize, u64, u64)>,
}

struct Trace {
    observations: Vec<Observation>,
    truncated: bool,
}

struct Runner {
    stop: Sender<()>,
    thread: Option<JoinHandle<Trace>>,
}

impl Runner {
    fn start(origin: Instant, root: u32) -> Self {
        Self::bounded(origin, root, MAX_OBSERVATIONS, POLL_DELAY_US)
    }

    fn bounded(origin: Instant, root: u32, limit: usize, delay_us: u64) -> Self {
        Self::with_reader(origin, limit, delay_us, move || {
            census(Path::new("/proc"), root)
        })
    }

    fn with_reader(
        origin: Instant,
        limit: usize,
        delay_us: u64,
        mut read: impl FnMut() -> std::io::Result<Census> + Send + 'static,
    ) -> Self {
        assert!(limit > 0 && limit <= MAX_OBSERVATIONS && delay_us > 0);
        let (stop, receive) = mpsc::channel();
        let thread = thread::spawn(move || {
            let mut trace = Trace {
                observations: Vec::new(),
                truncated: false,
            };
            while let Err(RecvTimeoutError::Timeout) =
                receive.recv_timeout(Duration::from_micros(delay_us))
            {
                let start = offset(origin, Instant::now());
                let reading = stable(&mut read, 0).ok().map(|(tree, attempts)| {
                    (
                        attempts,
                        tree.identities.len() - 1,
                        tree.root_kb,
                        tree.total_kb,
                    )
                });
                let end = offset(origin, Instant::now()).max(start + 1);
                trace.observations.push(Observation {
                    start,
                    end,
                    reading,
                });
                if trace.observations.len() == limit {
                    // Stop walking at the cap rather than silently replacing
                    // old samples or manufacturing a complete series.
                    trace.truncated = true;
                    break;
                }
            }
            trace
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }

    fn finish(mut self) -> Trace {
        let _ = self.stop.send(());
        self.thread.take().unwrap().join().unwrap()
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        // Also stop on any early endpoint failure/unwind. No background
        // census survives into another cohort.
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(super) struct Sampler {
    origin: Instant,
    endpoints: Vec<Value>,
    runner: Option<Runner>,
    trace: Option<Trace>,
    start: u64,
    end: u64,
}

impl Sampler {
    pub(super) fn new() -> Self {
        Self {
            origin: Instant::now(),
            endpoints: Vec::new(),
            runner: None,
            trace: None,
            start: 0,
            end: 0,
        }
    }

    pub(super) fn stop_before_reopen(&mut self) {
        assert_eq!(self.endpoints.len(), 3);
        self.trace = Some(self.runner.take().unwrap().finish());
        let last_end = self
            .trace
            .as_ref()
            .unwrap()
            .observations
            .last()
            .map_or(self.start, |s| s.end);
        self.end = offset(self.origin, Instant::now()).max(last_end);
    }

    pub(super) fn endpoint(&mut self, phase: &str, start: Instant, end: Instant) {
        assert_eq!(PHASES.get(self.endpoints.len()), Some(&phase));
        let start = offset(self.origin, start);
        let end = offset(self.origin, end).max(start + 1);
        self.endpoints
            .push(json!({"phase":phase,"startUs":start,"endUs":end}));
        if phase == "baseline" {
            self.start = offset(self.origin, Instant::now()).max(end);
            self.runner = Some(Runner::start(self.origin, std::process::id()));
        }
    }

    pub(super) fn finish(self, endpoint_peak: u64) -> Value {
        assert_eq!(self.endpoints.len(), PHASES.len());
        let trace = self.trace.unwrap();
        report(self.endpoints, self.start, self.end, trace, endpoint_peak)
    }
}

fn report(endpoints: Vec<Value>, start: u64, end: u64, trace: Trace, endpoint_peak: u64) -> Value {
    let mut peak = None;
    let mut successful = 0;
    let observations: Vec<_> = trace
        .observations
        .into_iter()
        .map(|sample| {
            let mut value = json!({
                "startUs":sample.start, "endUs":sample.end, "status":"unavailable",
            });
            if let Some((attempts, descendants, root, total)) = sample.reading {
                successful += 1;
                peak = Some(peak.map_or(total, |previous: u64| previous.max(total)));
                value["status"] = json!("sampled");
                value["attempts"] = json!(attempts);
                value["descendants"] = json!(descendants);
                value["coreRssKb"] = json!(root);
                value["descendantRssKb"] = json!(total - root);
                value["totalRssKb"] = json!(total);
            }
            value
        })
        .collect();
    json!({
        "platform":"Linux", "source":"proc_vmrss_stable_tree",
        "clock":"monotonic_elapsed_us",
        "uncertainty":"sampled_nonatomic_shared_rss",
        "pollDelayUs":POLL_DELAY_US, "maxObservations":MAX_OBSERVATIONS,
        "startUs":start, "endUs":end, "endpointOffsets":endpoints,
        "observations":observations, "successful":successful,
        "missed":observations.len() - successful, "truncated":trace.truncated,
        "intervalPeakRssKb":peak,
        "combinedSampledPeakRssKb":endpoint_peak.max(peak.unwrap_or(0)),
    })
}

#[cfg(test)]
#[path = "orchestration_process_interval_tests.rs"]
mod tests;
