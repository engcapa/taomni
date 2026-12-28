//! Production Automation Background Loop: host-verified Cron scheduling + active GitHub PR
//! Watch polling + proxy-aware HTTP fetcher (CR-12 / §10.1, T10–T11 / TASK-21b).

use super::automation_rt::{TriggerFireOutcome, canonicalize_dst_cron_slot_utc_sec};
use super::contract::{ErrorCode, OrchestrationError};
use super::service::OrchestrationService;
use super::store::{OrchestrationStore, now_ms};
use rusqlite::OptionalExtension;
use serde_json::Value;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::sync::Notify;

#[derive(Debug, Clone)]
pub struct HostTriggerConditions {
    pub active_run_exists: bool,
    pub credentials_ok: bool,
    pub budget_ok: bool,
}

impl OrchestrationStore {
    /// Authoritatively compute overlap, credential, and budget conditions on the host —
    /// never trusting client-supplied booleans (CR-12).
    pub fn evaluate_trigger_host_conditions(
        &self,
        trigger_id: &str,
        vault_locked: bool,
    ) -> Result<HostTriggerConditions, OrchestrationError> {
        self.evaluate_trigger_host_conditions_at(trigger_id, vault_locked, now_ms())
    }

    pub(super) fn evaluate_trigger_host_conditions_at(
        &self,
        trigger_id: &str,
        vault_locked: bool,
        now: i64,
    ) -> Result<HostTriggerConditions, OrchestrationError> {
        let row: Option<(String, String, String, String)> = self
            .conn
            .query_row(
                "SELECT project_id, kind, config_json, owner FROM automation_triggers WHERE id = ?1",
                [trigger_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(|e| super::scheduler::store_err("lookup trigger project", e))?;
        let Some((project_id, kind, cfg_raw, owner)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.triggerNotFound",
            ));
        };
        let cfg: Value = serde_json::from_str(&cfg_raw).unwrap_or(Value::Null);
        let active_run_exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE project_id = ?1 AND state = 'active')",
                [&project_id],
                |r| r.get(0),
            )
            .map_err(|e| super::scheduler::store_err("verify project overlap", e))?;
        let scope_key = format!("trigger:{trigger_id}");
        let budget_scope = cfg["budgetScopeKey"].as_str().unwrap_or(&scope_key);
        let estimate = cfg["estimatedTurnNano"]
            .as_str()
            .and_then(|n| n.parse::<u128>().ok())
            .filter(|n| *n > 0 && *n <= 999_999_999_999_999_999);
        let agent = cfg["leadAgent"].as_str().unwrap_or_default();
        let mode = cfg["turnMode"].as_str();
        let bounded = mode == Some("reserve")
            || (mode == Some("strict") && super::run_budget::supports_cap(agent));
        let valid = match super::automation_budget::template_valid(
            self,
            trigger_id,
            &owner,
            &project_id,
            &cfg,
        ) {
            Ok(()) => true,
            Err(e) if e.code == ErrorCode::ScopeDenied => false,
            Err(e) => return Err(e),
        };
        let budget_ok =
            if let Some(estimate) = estimate.filter(|_| !vault_locked && bounded && valid) {
                self.automation_budget_available(budget_scope, &scope_key, agent, estimate, now)?
            } else {
                false
            };
        // R3-12: Verify real credential availability instead of merely checking `!vault_locked`!
        let mut credentials_ok = !vault_locked;
        if credentials_ok && kind == "webhook" {
            credentials_ok = cfg
                .get("secretRef")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
        }
        // A settings marker is not a credential or a Vault lease. Until
        // an adapter proves an explicit required credential, block the template.
        credentials_ok &= super::automation_rt::explicit_credentials_proven(&cfg);
        Ok(HostTriggerConditions {
            active_run_exists,
            credentials_ok,
            budget_ok,
        })
    }
}

const CRON_LIMITS: [(i8, i8); 5] = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 6)];

/// Parse a deliberately bounded five-field cron grammar. Steps start at the
/// field or range minimum, including 1-indexed month and day-of-month.
fn cron_part(part: &str, min: i8, max: i8) -> Option<(i8, i8, i8)> {
    let (base, step) = match part.split_once('/') {
        Some((base, n)) => (
            base,
            n.parse::<i8>()
                .ok()
                .filter(|n| *n > 0 && *n <= max - min + 1)?,
        ),
        None => (part, 1),
    };
    let (lo, hi) = if base == "*" {
        (min, max)
    } else if let Some((lo, hi)) = base.split_once('-') {
        (lo.parse().ok()?, hi.parse().ok()?)
    } else {
        if part.contains('/') {
            return None;
        }
        let v = base.parse().ok()?;
        (v, v)
    };
    (lo >= min && hi <= max && lo <= hi).then_some((lo, hi, step))
}

pub(super) fn valid_schedule(schedule: &str, zone: &str) -> bool {
    let fields = schedule.split_whitespace().collect::<Vec<_>>();
    schedule.len() <= 256
        && fields.len() == 5
        && jiff::tz::TimeZone::get(zone).is_ok()
        && fields
            .iter()
            .zip(CRON_LIMITS)
            .all(|(field, (min, max))| field.split(',').all(|p| cron_part(p, min, max).is_some()))
}
fn cron_field_matches(field: &str, value: i8, min: i8, max: i8) -> bool {
    field.split(',').any(|p| {
        cron_part(p, min, max)
            .is_some_and(|(lo, hi, step)| value >= lo && value <= hi && (value - lo) % step == 0)
    })
}

/// Evaluate whether `schedule` is due at `now_ms` in `iana_tz`, returning the canonical DST-safe
/// UTC slot second when due.
pub fn evaluate_cron_due_slot(schedule: &str, iana_tz: &str, now_ms: i64) -> Option<i64> {
    let fields: Vec<&str> = schedule.split_whitespace().collect();
    if !valid_schedule(schedule, iana_tz) {
        return None;
    }
    let tz = jiff::tz::TimeZone::get(iana_tz).ok()?;
    let ts = jiff::Timestamp::from_millisecond(now_ms).ok()?;
    let zoned = ts.to_zoned(tz);
    let min = zoned.minute();
    let hour = zoned.hour();
    let dom = zoned.day();
    let month = zoned.month();
    let dow = zoned.weekday().to_sunday_zero_offset();
    let dom_match = cron_field_matches(fields[2], dom, 1, 31);
    let dow_match = cron_field_matches(fields[4], dow, 0, 6);
    let day_match = if fields[2] == "*" || fields[4] == "*" {
        dom_match && dow_match
    } else {
        dom_match || dow_match
    };
    if cron_field_matches(fields[0], min, 0, 59)
        && cron_field_matches(fields[1], hour, 0, 23)
        && cron_field_matches(fields[3], month, 1, 12)
        && day_match
    {
        canonicalize_dst_cron_slot_utc_sec(iana_tz, zoned.year(), month, dom, hour, min).ok()
    } else {
        None
    }
}

/// Actively poll one GitHub-compatible PR endpoint (loopback or `https://api.github.com`)
/// and construct an authoritative `PrPollSnapshot` without trusting any client input (CR-12).
pub use super::pr_poll::poll_github_pr_snapshot;

/// Run one host-side Cron + PR Watch sweep synchronously/asynchronously (usable by both the
/// production background thread and deterministic integration tests).
pub async fn run_automation_sweep_once(
    service: &Arc<OrchestrationService>,
    http: &reqwest::Client,
    pr_api_base_override: Option<&str>,
    clock: impl Fn() -> i64,
) -> (Vec<(String, TriggerFireOutcome)>, usize) {
    let mut fired = Vec::new();
    let cron_ids: Vec<String> = service
        .with_store(|s| {
            let mut stmt = s
                .conn
                .prepare("SELECT id FROM automation_triggers WHERE kind='cron' AND enabled=1")
                .map_err(|e| e.to_string())?;
            let ids = stmt
                .query_map([], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?;
            Ok(ids)
        })
        .unwrap_or_default();
    for tid in cron_ids {
        if let Ok(Some(outcome))=service.commit(|s|{
            // Re-read the live template and enabled bit inside the same writer
            // transaction which consumes its slot. No stale sweep snapshot.
            let row:Option<(String,String)>=s.conn.query_row(
                "SELECT timezone,schedule FROM automation_triggers WHERE id=?1 AND kind='cron' AND enabled=1",
                [&tid],|r|Ok((r.get(0)?,r.get(1)?)),
            ).optional().map_err(|e|super::scheduler::store_err("refresh cron template",e))?;
            let Some((zone,schedule))=row else{return Ok(None);};
            let now = clock();
            let due=evaluate_cron_due_slot(&schedule,&zone,now);
            s.expire_blocked_cron_slot(&tid,due,now)?;
            let Some(slot)=due else{return Ok(None);};
            let now = clock().max(now);
            let cond=s.evaluate_trigger_host_conditions_at(&tid,service.is_vault_locked(),now)?;
            let now = clock().max(now);
            if evaluate_cron_due_slot(&schedule,&zone,now) != Some(slot) {
                // The credential/budget lookup may have crossed the slot
                // boundary; do not start a missed occurrence.
                return Ok(None);
            }
            let latest=s.evaluate_trigger_host_conditions_at(&tid,service.is_vault_locked(),now)?;
            let now=clock().max(now);
            if evaluate_cron_due_slot(&schedule,&zone,now) != Some(slot) {
                return Ok(None);
            }
            s.fire_cron_trigger(&tid,slot,latest.active_run_exists,
                cond.credentials_ok && latest.credentials_ok,cond.budget_ok && latest.budget_ok,now).map(Some)
        }){
            fired.push((tid,outcome));
        }
    }

    let polled = super::pr_poll::sweep(service, http, pr_api_base_override, clock()).await;
    (fired, polled)
}

pub struct AutomationLoopHandle {
    stop: Arc<AtomicBool>,
    wake: Arc<Notify>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl AutomationLoopHandle {
    pub fn start(service: Arc<OrchestrationService>) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(Notify::new());
        let stop_bg = stop.clone();
        let wake_bg = wake.clone();
        let handle = std::thread::Builder::new()
            .name("fleet-automation".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let Ok(http) = reqwest::Client::builder()
                        .no_proxy()
                        .redirect(reqwest::redirect::Policy::none())
                        .timeout(Duration::from_secs(10))
                        .build() else { return };
                    let mut interval = tokio::time::interval(Duration::from_secs(15));
                    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    // Wait first interval so startup stays snappy and non-blocking.
                    interval.tick().await;
                    while !stop_bg.load(Ordering::Acquire) && !service.is_frozen() {
                        tokio::select! {
                            _ = wake_bg.notified() => {}
                            _ = interval.tick() => {
                                tokio::select! {
                                    _ = wake_bg.notified() => {},
                                    _ = run_automation_sweep_once(&service, &http, None, now_ms) => {},
                                }
                            }
                        }
                    }
                });
            })
            .map_err(|e| format!("failed to spawn automation loop thread: {e}"))?;
        Ok(Self {
            stop,
            wake,
            thread: Mutex::new(Some(handle)),
        })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.wake.notify_one();
        if let Ok(mut guard) = self.thread.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for AutomationLoopHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::automation_rt::TriggerRegistration;
    use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};
    use axum::{Json, Router, routing::get};
    use serde_json::json;

    #[tokio::test]
    async fn cr12_host_verifies_cron_conditions_and_actively_polls_loopback_pr() {
        let svc = Arc::new(OrchestrationService::open_in_memory("gen-auto").unwrap());
        let now = 1_767_225_600_000i64; // 2026-01-01T00:00:00Z

        // Register cron trigger `* * * * *` (always due at any minute).
        svc.commit(|s| {
            s.register_automation_trigger(
                &TriggerRegistration {
                    id: "cron-host".into(),
                    kind: "cron".into(),
                    owner: "human".into(),
                    project_id: "proj-auto".into(),
                    timezone: "UTC".into(),
                    schedule: "* * * * *".into(),
                    template_objective: "Nightly check".into(),
                    lead_agent: "Claude Code".into(),
                    base_ref: "main".into(),
                    required_credential_key: None,
                },
                now,
            )
        })
        .unwrap();

        // Vault locked on host -> trigger blocked with BlockedCredentials even if no client flag passed!
        svc.on_vault_locked(now).unwrap();
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let (fired_locked, _) = run_automation_sweep_once(&svc, &http, None, || now).await;
        assert_eq!(fired_locked[0].1, TriggerFireOutcome::BlockedCredentials);

        // Unlock vault -> host fires cron slot once AND creates an executable Task (not an empty Run!);
        // immediate second sweep deduplicates!
        svc.on_vault_unlocked();
        let (unfunded, _) = run_automation_sweep_once(&svc, &http, None, || now).await;
        assert_eq!(unfunded[0].1, TriggerFireOutcome::BlockedBudget);
        svc.commit(|s| {
            s.set_budget_policy("trigger:cron-host",1_000,None,now)?;
            s.conn.execute("UPDATE automation_triggers SET config_json=json_set(config_json,'$.estimatedTurnNano','100','$.turnMode','strict') WHERE id='cron-host'",[])
              .map_err(|e|super::super::scheduler::store_err("fund cron fixture",e))?;
            Ok(())
        }).unwrap();
        let (fired_ok, _) = run_automation_sweep_once(&svc, &http, None, || now).await;
        let created_run_id = match &fired_ok[0].1 {
            TriggerFireOutcome::CreatedRun { run_id } => run_id.clone(),
            other => panic!("expected CreatedRun, got {other:?}"),
        };
        let task_count: i64 = svc
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT COUNT(*) FROM tasks WHERE run_id = ?1 AND state = 'ready' AND COALESCE(json_extract(spec_json, '$.planOnly'), 0) = 0",
                        [&created_run_id],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(
            task_count, 1,
            "cron trigger must create an executable ready Task!"
        );
        let (fired_dup, _) = run_automation_sweep_once(&svc, &http, None, || now).await;
        assert_eq!(fired_dup[0].1, TriggerFireOutcome::SkippedDuplicate);

        // Start a real loopback HTTP GitHub REST API mock serving standard pulls, check-runs, and reviews!
        let app = Router::new()
            .route(
                "/repos/org/repo/pulls/42",
                get(|| async {
                    Json(json!({
                        "state": "open",
                        "merged": false,
                        "head": { "sha": "head-42-v2" },
                        "mergeable_state": "clean"
                    }))
                }),
            )
            .route(
                "/repos/org/repo/commits/head-42-v2/check-runs",
                get(|| async {
                    Json(json!({
                        "total_count": 1,
                        "check_runs": [{
                            "id": 1001,
                            "head_sha": "head-42-v2",
                            "status": "completed",
                            "conclusion": "failure"
                        }]
                    }))
                }),
            )
            .route(
                "/repos/org/repo/issues/42/comments",
                get(|| async { Json(json!([{"id":5}])) }),
            )
            .route(
                "/repos/org/repo/pulls/42/comments",
                get(|| async { Json(json!([{"id":5}])) }),
            )
            .route(
                "/repos/org/repo/pulls/42/reviews",
                get(|| async {
                    Json(json!([{
                        "id": 5001,
                        "state": "COMMENTED",
                        "submitted_at": "2026-01-01T00:00:05Z"
                    }]))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let (run_id, task_id) = svc
            .commit(|s| {
                let (rid, _) = s.create_run(
                    "human",
                    &CreateRunParams {
                        project_id: "org/repo".into(),
                        base_ref: "main".into(),
                        objective: "PR watch".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    now,
                )?;
                let (tid, _, _) = s.create_task(
                    &CreateTaskParams {
                        run_id: rid.clone(),
                        title: "Parent".into(),
                        agent_id: "Claude Code".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({ "planOnly": true }),
                        requested_scope: vec!["worktree:read".into()],
                        branch: None,
                    },
                    now,
                )?;
                s.open_pr_watch(
                    "org/repo#42",
                    &rid,
                    &tid,
                    "github.com",
                    "org/repo",
                    42,
                    "old-head",
                    "main",
                    now,
                )?;
                Ok((rid, tid))
            })
            .unwrap();
        let _ = (run_id, task_id);

        let base = format!("http://127.0.0.1:{port}");
        let (_, polled) = run_automation_sweep_once(&svc, &http, Some(&base), || now + 1000).await;
        assert_eq!(polled, 1);
        let (head_after, cursor_after): (String, Option<String>) = svc
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT head_oid, review_cursor FROM pr_watches WHERE pr_key = 'org/repo#42'",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(head_after, "head-42-v2");
        let cursors: serde_json::Value =
            serde_json::from_str(cursor_after.as_deref().unwrap()).unwrap();
        assert_eq!(cursors, json!({"review":5001,"issue":5,"inline":5}));
        let (_, early) = run_automation_sweep_once(&svc, &http, Some(&base), || now + 60_000).await;
        assert_eq!(early, 0);
        let (_, due) = run_automation_sweep_once(&svc, &http, Some(&base), || now + 122_000).await;
        assert_eq!(due, 1);
        let wakes: i64 = svc
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT count(*) FROM events WHERE event_type='pr.watch.wake'",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(wakes, 1, "an unchanged failing check must not wake twice");
        srv.abort();
    }
}

#[test]
fn cron_uses_field_minimum_and_repeated_dst_slot_is_canonical() {
    let jan1 = canonicalize_dst_cron_slot_utc_sec("UTC", 2025, 1, 1, 9, 0).unwrap() * 1000;
    let jan2 = jan1 + 86_400_000;
    assert!(evaluate_cron_due_slot("0 9 */2 * *", "UTC", jan1).is_some());
    assert!(evaluate_cron_due_slot("0 9 */2 * *", "UTC", jan2).is_none());
    assert!(valid_schedule("0-30/15 9-17 * * 1-5", "UTC"));
    let first = canonicalize_dst_cron_slot_utc_sec("America/New_York", 2025, 11, 2, 1, 30).unwrap();
    assert_eq!(
        evaluate_cron_due_slot("30 1 * * *", "America/New_York", first * 1000),
        Some(first)
    );
    assert_eq!(
        evaluate_cron_due_slot("30 1 * * *", "America/New_York", (first + 3600) * 1000),
        Some(first)
    );
}
