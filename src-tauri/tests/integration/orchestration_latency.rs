//! Additional question cohort after the original settlement and cancellation probes.
//! Only disposable Linux profiles and the local integration worker are eligible.
use super::{
    AuthenticatedPrincipal, Duration, Instant, OrchestrationClient, OrchestrationService, Path,
    percentile, read_rss_kb, remaining_worktrees, req,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

fn clock_ns(clock: libc::clockid_t) -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the output pointer is writable and valid for one timespec.
    assert_eq!(unsafe { libc::clock_gettime(clock, &mut ts) }, 0);
    assert!((0..1_000_000_000).contains(&ts.tv_nsec));
    u64::try_from(ts.tv_sec).unwrap() * 1_000_000_000 + ts.tv_nsec as u64
}

pub(super) fn now() -> u64 {
    // The worker records Python time.monotonic_ns() in the same Linux clock domain.
    clock_ns(libc::CLOCK_MONOTONIC)
}

fn elapsed(start: u64, end: u64) -> f64 {
    assert!(end > start, "missing or unordered monotonic observations");
    (end - start) as f64 / 1_000_000.0
}

fn distribution(mut samples: Vec<f64>) -> Value {
    assert!(samples.iter().all(|v| v.is_finite() && *v > 0.));
    samples.sort_by(f64::total_cmp);
    json!({
        "p50Ms": percentile(&samples, 0.50),
        "p95Ms": percentile(&samples, 0.95),
        "samplesMs": samples
    })
}

fn size(path: &Path) -> u64 {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        _ => panic!("unexpected SQLite file type or unreadable storage"),
    }
}

#[derive(Default)]
struct Footprint {
    sqlite_bytes: u64,
    wal_bytes: u64,
    core_rss_kb: u64,
    samples: usize,
}

impl Footprint {
    fn observe(&mut self, dir: &Path) {
        let db = size(&dir.join("orchestration.db"));
        assert!(db > 0);
        let wal = size(&dir.join("orchestration.db-wal"));
        let shm = size(&dir.join("orchestration.db-shm"));
        self.wal_bytes = self.wal_bytes.max(wal);
        self.sqlite_bytes = self.sqlite_bytes.max(db + wal + shm);
        self.core_rss_kb = self.core_rss_kb.max(read_rss_kb());
        self.samples += 1;
    }
}

struct Pending {
    submitted: u64,
    first_state: Option<u64>,
    approval: Option<(String, u64)>,
    answered: Option<(String, String, Value)>,
}

impl Pending {
    fn answer(
        &mut self,
        question: &Value,
        observed: u64,
        client: &OrchestrationClient,
        human: &AuthenticatedPrincipal,
    ) {
        let (dispatch, decision) = self.approval.as_ref().unwrap();
        assert_eq!(question["dispatchId"], dispatch.as_str());
        assert_eq!(question["status"], "open");
        let qid = question["id"].as_str().unwrap();
        assert!(!qid.is_empty() && self.answered.is_none());
        let body = question["body"].as_str().unwrap();
        let stamps: Vec<u64> = body
            .strip_prefix("timing:")
            .unwrap()
            .split(':')
            .map(|s| s.parse().unwrap())
            .collect();
        let [started, initial, executing, asked]: [u64; 4] = stamps.try_into().unwrap();
        let first = self.first_state.unwrap();
        assert!(self.submitted < started && started < initial && initial < *decision);
        assert!(
            first <= *decision && *decision < executing && executing < asked && asked < observed
        );
        let result = client.execute(
            human,
            req(
                &format!("timing-answer-{qid}"),
                "question.answer",
                json!({
                    "questionId":qid, "dispatchId":dispatch, "revision":question["revision"],
                    "body":"accept-latency-probe"
                }),
            ),
        );
        assert!(
            result.ok,
            "did not answer the original question: {result:?}"
        );
        let samples = json!({
            "workerStartMs": elapsed(self.submitted, started),
            "initialStatusMs": elapsed(self.submitted, initial),
            "firstActiveSnapshotMs": elapsed(self.submitted, first),
            "approvalToExecutionMs": elapsed(*decision, executing),
            "questionVisibleMs": elapsed(asked, observed)
        });
        self.answered = Some((qid.to_owned(), dispatch.clone(), samples));
    }
}

pub(super) struct Probe {
    run: String,
    tasks: BTreeMap<String, Pending>,
    metrics: Value,
}

impl Probe {
    pub(super) fn reopen(mut self, data: &Path, workers: usize) -> Value {
        let mut times = vec![];
        for index in 1..=3 {
            let at = Instant::now();
            let service = OrchestrationService::open_persistent(
                data,
                format!("timing-reopen-{workers}-{index}"),
            )
            .unwrap();
            let view = service.subscribe("main").unwrap();
            let measured = at.elapsed().as_secs_f64() * 1000.;
            service.unsubscribe(&view.subscription_id);
            assert_eq!(view.settings["activeSlots"], 0);
            assert!(
                view.runs
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|row| row["id"] == self.run && row["state"] == "settled")
            );
            for (task, entry) in &self.tasks {
                let (qid, dispatch, _) = entry.answered.as_ref().unwrap();
                assert!(
                    view.tasks
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|row| row["id"] == task.as_str()
                            && row["runId"] == self.run
                            && row["state"] == "completed")
                );
                assert!(
                    view.questions
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|row| row["id"] == qid.as_str()
                            && row["dispatchId"] == dispatch.as_str()
                            && row["status"] == "answered"
                            && row["answerBody"] == "accept-latency-probe")
                );
            }
            service.shutdown();
            times.push(measured);
        }
        self.metrics["reopenSnapshot"] = distribution(times);
        self.metrics
    }
}

pub(super) async fn measure(
    client: &OrchestrationClient,
    human: &AuthenticatedPrincipal,
    repo: &Path,
    data: &Path,
    worktrees: &Path,
    workers: usize,
) -> Probe {
    let mut peak = Footprint::default();
    peak.observe(data);
    let wall = Instant::now();
    let cpu = clock_ns(libc::CLOCK_PROCESS_CPUTIME_ID);
    let created = client.execute(
        human,
        req(
            "timing-run",
            "run.create",
            json!({
                "projectId":repo.to_string_lossy(), "baseRef":"main",
                "objective":"Question timing", "leadAgent":"Claude Code"
            }),
        ),
    );
    assert!(created.ok, "{created:?}");
    let run = created.result.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut tasks = BTreeMap::new();
    for i in 0..workers {
        let submitted = now();
        let response = client.execute(human, req(&format!("timing-task-{i}"),"task.create",json!({
            "runId":run, "title":format!("Question timing {i}"), "agentId":"Claude Code",
            "requestedScope":["worktree:write"], "branch":format!("bench/timing-{workers}-{i}")
        })));
        assert!(response.ok, "{response:?}");
        let tid = response.result.unwrap()["taskId"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(
            tasks
                .insert(
                    tid,
                    Pending {
                        submitted,
                        first_state: None,
                        approval: None,
                        answered: None,
                    }
                )
                .is_none()
        );
    }
    let mut barrier = false;
    let mut dispatches = HashSet::new();
    let mut questions = HashSet::new();
    loop {
        assert!(
            wall.elapsed() < Duration::from_secs(60),
            "incomplete question cohort"
        );
        let view = client.subscribe("main").unwrap();
        let observed = now();
        client.unsubscribe(&view.subscription_id);
        peak.observe(data);
        let slots = view.settings["activeSlots"].as_u64().unwrap() as usize;
        assert!(slots <= workers);
        let rows = view.tasks.as_array().unwrap();
        let approvals: Vec<_> = view
            .approvals
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["runId"] == run && a["state"] == "open")
            .collect();
        let mut completed = 0;
        for (tid, task) in &mut tasks {
            let row = rows.iter().find(|row| row["id"] == tid.as_str()).unwrap();
            assert_eq!(row["runId"], run);
            if row["activeDispatchId"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
            {
                task.first_state.get_or_insert(observed);
            }
            if row["state"] == "completed" {
                assert!(task.answered.is_some());
                completed += 1;
            }
        }

        if !barrier && approvals.len() == workers && slots == workers {
            for approval in approvals {
                let tid = approval["taskId"].as_str().unwrap();
                let task = tasks.get_mut(tid).unwrap();
                let dispatch = approval["dispatchId"].as_str().unwrap();
                let aid = approval["id"].as_str().unwrap();
                assert!(task.first_state.is_some() && task.approval.is_none());
                assert!(
                    rows.iter()
                        .any(|row| row["id"] == tid && row["activeDispatchId"] == dispatch)
                );
                assert!(dispatches.insert(dispatch.to_owned()));
                let request = req(
                    &format!("timing-approve-{aid}"),
                    "approval.decide",
                    json!({
                        "approvalId": aid,
                        "expectedRevision": approval["revision"].as_str().unwrap().parse::<i64>().unwrap(),
                        "expectedOwnerLabel": approval["ownerLabel"], "previewHash": approval["previewHash"],
                        "decision":"allow"
                    }),
                );
                let decision = now();
                let result = client.execute(human, request);
                assert!(result.ok, "{result:?}");
                task.approval = Some((dispatch.to_owned(), decision));
            }
            barrier = true;
        }
        for q in view
            .questions
            .as_array()
            .unwrap()
            .iter()
            .filter(|q| q["status"] == "open")
        {
            let id = q["dispatchId"].as_str().unwrap();
            let row = rows.iter().find(|r| r["activeDispatchId"] == id).unwrap();
            let entry = tasks.get_mut(row["id"].as_str().unwrap()).unwrap();
            assert!(dispatches.contains(id));
            assert!(questions.insert(q["id"].as_str().unwrap().to_owned()));
            entry.answer(q, observed, client, human);
        }
        if completed == workers
            && slots == 0
            && view
                .runs
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["id"] == run && r["state"] == "settled")
            && remaining_worktrees(worktrees, &run) == 0
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(barrier);
    assert_eq!(dispatches.len(), workers);
    assert_eq!(questions.len(), workers);
    assert!(peak.wal_bytes > 0);
    let cpu_ms = elapsed(cpu, clock_ns(libc::CLOCK_PROCESS_CPUTIME_ID));
    let wall_ms = wall.elapsed().as_secs_f64() * 1000.;
    let samples: Vec<_> = tasks
        .values()
        .map(|task| &task.answered.as_ref().unwrap().2)
        .collect();
    let mut metrics = json!({
        "clock":"linux_monotonic", "provider":"isolated_fixture", "workers":workers,
        "peakSlots":workers, "questionsAnswered":questions.len(), "wallMs":wall_ms,
        "processCpuMs":cpu_ms, "processCpuPercent":100.0*cpu_ms/wall_ms,
        "sqlitePeakBytes":peak.sqlite_bytes, "walPeakBytes":peak.wal_bytes,
        "sampledPeakCoreRssKb":peak.core_rss_kb, "footprintSamples":peak.samples,
        "pollDelayMs":25, "observations":samples,
    });
    for (field, _) in samples.first().unwrap().as_object().unwrap() {
        metrics["latency"][field] = distribution(
            samples
                .iter()
                .map(|sample| sample[field].as_f64().unwrap())
                .collect(),
        );
    }
    Probe {
        run,
        tasks,
        metrics,
    }
}
