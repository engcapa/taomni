use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::Receiver,
};

struct Pulse {
    child: Child,
    output: Receiver<String>,
    reader: Option<JoinHandle<()>>,
}

impl Pulse {
    fn new() -> Self {
        // mmap rather than a heap allocation retained by the allocator.
        // Every page is touched and the reply precedes measurement.
        let code = r#"
import mmap, sys
print("ready", flush=True)
area = None
for line in sys.stdin:
    if line.strip() == "allocate":
        area = mmap.mmap(-1, 48 * 1024 * 1024)
        for i in range(0, len(area), 4096):
            area[i] = 1
        print("allocated", flush=True)
    elif line.strip() == "release":
        area.close()
        area = None
        print("released", flush=True)
    else:
        break
"#;
        let mut child = Command::new("python3")
            .args(["-u", "-c", code])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (send, output) = mpsc::channel();
        let reader = thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let pulse = Self {
            child,
            output,
            reader: Some(reader),
        };
        pulse.expect("ready");
        pulse
    }

    fn expect(&self, message: &str) {
        assert_eq!(
            self.output.recv_timeout(Duration::from_secs(3)).unwrap(),
            message
        );
    }

    fn send(&mut self, command: &str, reply: &str) {
        let input = self.child.stdin.as_mut().unwrap();
        writeln!(input, "{command}").unwrap();
        input.flush().unwrap();
        self.expect(reply);
    }

    fn rss(&self, read: fn(u32) -> std::io::Result<Census>) -> u64 {
        stable(|| read(self.child.id()), 0).unwrap().0.total_kb
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

fn real_tree(pid: u32) -> std::io::Result<Census> {
    census(Path::new("/proc"), pid)
}

fn real_leaf(pid: u32) -> std::io::Result<Census> {
    // Isolated actual RSS/memory component test, not proof of enumeration.
    // The disposable program does not spawn descendants. Unlike the full
    // tree test this works when a sandbox omits per-thread children files.
    use super::super::{bytes, identity, invalid, rss};
    let dir = Path::new("/proc").join(pid.to_string());
    let original = identity(&bytes(&dir.join("stat"))?, pid)?;
    let size = rss(&bytes(&dir.join("status"))?)?;
    if original != identity(&bytes(&dir.join("stat"))?, pid)? {
        return Err(invalid());
    }
    Ok(Census {
        identities: std::collections::BTreeMap::from([(pid, original)]),
        root_kb: size,
        total_kb: size,
    })
}

fn pulse_samples(read: fn(u32) -> std::io::Result<Census>, scope: &str) {
    let mut pulse = Pulse::new();
    let baseline = pulse.rss(read);
    let origin = Instant::now();
    // All three bounded walks are completed while the pages are held.
    // The capacity is deliberately smaller than the production limit to
    // make this deterministic without any full benchmark or long sleep.
    pulse.send("allocate", "allocated");
    let pid = pulse.child.id();
    let mut runner = Runner::with_reader(origin, 3, 50_000, move || read(pid));
    let trace = runner.thread.take().unwrap().join().unwrap();
    pulse.send("release", "released");
    let settled = pulse.rss(read);
    let end = offset(origin, Instant::now());
    let output = report(Vec::new(), 0, end, trace, baseline.max(settled));
    let peak = output["intervalPeakRssKb"].as_u64().unwrap();
    assert_eq!(output["successful"], 3);
    assert_eq!(output["missed"], 0);
    assert!(peak >= baseline.max(settled) + 32 * 1024);
    assert_eq!(output["combinedSampledPeakRssKb"], peak);
    println!("disposable {scope} RSS KiB: before={baseline} sampled={peak} after={settled}");
}

#[test]
fn r3036_real_disposable_process_tree_peak_between_endpoint_observations() {
    // Required on the supported hosted Linux tree census environment.
    // No fallback if its actual kernel inventory is incomplete.
    pulse_samples(real_tree, "tree");
}

#[test]
fn r3036_real_leaf_rss_and_periodic_clock_component_only() {
    pulse_samples(real_leaf, "leaf component");
}

#[test]
fn r3037_unavailable_walks_and_capacity_truncation_are_not_zero_readings() {
    let origin = Instant::now();
    // PID outside Linux's valid process range, no unrelated process probe.
    let mut runner = Runner::bounded(origin, u32::MAX, 2, 1_000);
    let trace = runner.thread.take().unwrap().join().unwrap();
    let output = report(Vec::new(), 0, offset(origin, Instant::now()), trace, 23);
    assert_eq!(output["successful"], 0);
    assert_eq!(output["missed"], 2);
    assert_eq!(output["truncated"], true);
    assert!(output["intervalPeakRssKb"].is_null());
    assert_eq!(output["combinedSampledPeakRssKb"], 23);
    for observation in output["observations"].as_array().unwrap() {
        assert_eq!(observation["status"], "unavailable");
        assert!(observation.get("totalRssKb").is_none());
        assert!(observation["endUs"].as_u64() > observation["startUs"].as_u64());
    }
}

#[test]
fn r3038_normal_stop_and_four_endpoint_offsets_leave_no_active_sampler() {
    let origin = Instant::now();
    let pulse = Pulse::new();
    let runner = Runner::start(origin, pulse.child.id());
    let trace = runner.finish();
    assert!(!trace.truncated);
    assert!(trace.observations.len() < MAX_OBSERVATIONS);

    let mut probe = super::super::Sampler::new(1).with_interval();
    let mut tick = 1;
    for phase in PHASES {
        probe
            .capture(phase, || {
                tick += 1;
                Ok(super::super::Census {
                    identities: std::collections::BTreeMap::from([
                        (
                            1,
                            super::super::Identity {
                                parent: 0,
                                start: 1,
                            },
                        ),
                        (
                            2,
                            super::super::Identity {
                                parent: 1,
                                start: 2,
                            },
                        ),
                    ]),
                    root_kb: 10,
                    total_kb: 40,
                })
            })
            .unwrap();
        // Also exercise the idle boundaries under the actual timer.
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(tick, 9);
    let output = probe.finish();
    assert_eq!(output["sampledPeakRssKb"], 40);
    let interval = &output["interval"];
    assert!(!interval["truncated"].as_bool().unwrap());
    let offsets = interval["endpointOffsets"].as_array().unwrap();
    for (i, phase) in PHASES.into_iter().enumerate() {
        assert_eq!(offsets[i]["phase"], phase);
        assert!(offsets[i]["endUs"].as_u64() > offsets[i]["startUs"].as_u64());
        if i > 0 {
            assert!(offsets[i]["startUs"].as_u64() >= offsets[i - 1]["endUs"].as_u64());
        }
    }
    assert!(interval["startUs"].as_u64() >= offsets[0]["endUs"].as_u64());
    assert!(interval["endUs"].as_u64() <= offsets[3]["startUs"].as_u64());
}
