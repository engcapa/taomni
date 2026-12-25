//! Production Automation Background Loop: host-verified Cron scheduling + active GitHub PR
//! Watch polling + proxy-aware HTTP fetcher (CR-12 / §10.1, T10–T11 / TASK-21b).

use super::automation_rt::{
    PR_FULL_SWEEP_INTERVAL_MS, PR_PENDING_CHECKS_INTERVAL_MS, PrPollSnapshot, TriggerFireOutcome,
    canonicalize_dst_cron_slot_utc_sec,
};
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
        let project_id: Option<String> = self
            .conn
            .query_row(
                "SELECT project_id FROM automation_triggers WHERE id = ?1",
                [trigger_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| super::scheduler::store_err("lookup trigger project", e))?;
        let Some(project_id) = project_id else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.triggerNotFound",
            ));
        };
        let active_run_exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE project_id = ?1 AND state = 'active')",
                [&project_id],
                |r| r.get(0),
            )
            .unwrap_or(false);
        let scope_key = format!("trigger:{trigger_id}");
        let budget_ok = match self.query_budget_status(&scope_key) {
            Ok(st) => !st.blocked,
            Err(_) => true,
        };
        Ok(HostTriggerConditions {
            active_run_exists,
            credentials_ok: !vault_locked,
            budget_ok,
        })
    }
}

/// Parse a standard 5-field cron schedule (`min hour dom month dow`) and determine whether the
/// given local wall time matches. Supports `*`, `*/N`, single integer, and comma lists.
pub fn cron_field_matches(field: &str, value: i8) -> bool {
    let trimmed = field.trim();
    if trimmed == "*" {
        return true;
    }
    for part in trimmed.split(',') {
        let p = part.trim();
        if let Some(step_str) = p.strip_prefix("*/") {
            if let Ok(step) = step_str.parse::<i8>() {
                if step > 0 && value % step == 0 {
                    return true;
                }
            }
        } else if let Ok(exact) = p.parse::<i8>() {
            if exact == value {
                return true;
            }
        }
    }
    false
}

/// Evaluate whether `schedule` is due at `now_ms` in `iana_tz`, returning the canonical DST-safe
/// UTC slot second when due.
pub fn evaluate_cron_due_slot(schedule: &str, iana_tz: &str, now_ms: i64) -> Option<i64> {
    let fields: Vec<&str> = schedule.split_whitespace().collect();
    if fields.len() != 5 {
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
    if cron_field_matches(fields[0], min)
        && cron_field_matches(fields[1], hour)
        && cron_field_matches(fields[2], dom)
        && cron_field_matches(fields[3], month)
        && cron_field_matches(fields[4], dow)
    {
        canonicalize_dst_cron_slot_utc_sec(iana_tz, zoned.year(), month, dom, hour, min).ok()
    } else {
        None
    }
}

/// Actively poll one GitHub-compatible PR endpoint (loopback or `https://api.github.com`)
/// and construct an authoritative `PrPollSnapshot` without trusting any client input (CR-12).
pub async fn poll_github_pr_snapshot(
    client: &reqwest::Client,
    api_base: &str,
    repo_id: &str,
    pr_number: i64,
    prev_head_oid: &str,
    prev_review_cursor: Option<&str>,
    etag: Option<&str>,
    bearer_token: Option<&str>,
) -> PrPollSnapshot {
    let base = api_base.trim_end_matches('/');
    let pr_url = format!("{base}/repos/{repo_id}/pulls/{pr_number}");
    let mut req = client
        .get(&pr_url)
        .header("User-Agent", "taomni-orchestrator/1.0")
        .header("Accept", "application/vnd.github+json");
    if let Some(tag) = etag {
        req = req.header("If-None-Match", tag);
    }
    if let Some(tok) = bearer_token {
        req = req.bearer_auth(tok);
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            return PrPollSnapshot {
                head_oid: prev_head_oid.to_string(),
                checks_pending: false,
                checks_changed: false,
                check_event_head_oid: prev_head_oid.to_string(),
                conflict_changed: false,
                merge_queue_changed: false,
                review_cursor: prev_review_cursor.map(ToOwned::to_owned),
                new_comments: 0,
                merged_or_closed: None,
                rate_limit_retry_after_ms: None,
                read_error: Some(e.to_string()),
            };
        }
    };
    if resp.status().as_u16() == 429 || resp.status().as_u16() == 403 {
        let retry_ms = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<i64>().ok())
            .map(|s| s * 1000)
            .unwrap_or(60_000);
        return PrPollSnapshot {
            head_oid: prev_head_oid.to_string(),
            checks_pending: true,
            checks_changed: false,
            check_event_head_oid: prev_head_oid.to_string(),
            conflict_changed: false,
            merge_queue_changed: false,
            review_cursor: prev_review_cursor.map(ToOwned::to_owned),
            new_comments: 0,
            merged_or_closed: None,
            rate_limit_retry_after_ms: Some(retry_ms),
            read_error: None,
        };
    }
    if resp.status().as_u16() == 304 {
        return PrPollSnapshot {
            head_oid: prev_head_oid.to_string(),
            checks_pending: false,
            checks_changed: false,
            check_event_head_oid: prev_head_oid.to_string(),
            conflict_changed: false,
            merge_queue_changed: false,
            review_cursor: prev_review_cursor.map(ToOwned::to_owned),
            new_comments: 0,
            merged_or_closed: None,
            rate_limit_retry_after_ms: None,
            read_error: None,
        };
    }
    if !resp.status().is_success() {
        return PrPollSnapshot {
            head_oid: prev_head_oid.to_string(),
            checks_pending: false,
            checks_changed: false,
            check_event_head_oid: prev_head_oid.to_string(),
            conflict_changed: false,
            merge_queue_changed: false,
            review_cursor: prev_review_cursor.map(ToOwned::to_owned),
            new_comments: 0,
            merged_or_closed: None,
            rate_limit_retry_after_ms: None,
            read_error: Some(format!("http_{}", resp.status().as_u16())),
        };
    }
    let body: Value = match resp.json().await {
        Ok(v) => v,
        Err(e) => {
            return PrPollSnapshot {
                head_oid: prev_head_oid.to_string(),
                checks_pending: false,
                checks_changed: false,
                check_event_head_oid: prev_head_oid.to_string(),
                conflict_changed: false,
                merge_queue_changed: false,
                review_cursor: prev_review_cursor.map(ToOwned::to_owned),
                new_comments: 0,
                merged_or_closed: None,
                rate_limit_retry_after_ms: None,
                read_error: Some(e.to_string()),
            };
        }
    };
    let head_oid = body
        .pointer("/head/sha")
        .and_then(Value::as_str)
        .unwrap_or(prev_head_oid)
        .to_string();
    let merged = body.get("merged").and_then(Value::as_bool).unwrap_or(false);
    let state = body.get("state").and_then(Value::as_str).unwrap_or("open");
    let merged_or_closed = if merged {
        Some("merged".into())
    } else if state == "closed" {
        Some("closed".into())
    } else {
        None
    };
    let checks_pending = body
        .get("checks_pending")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let checks_changed = body
        .get("checks_changed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let conflict_changed = body
        .get("mergeable_state")
        .and_then(Value::as_str)
        .is_some_and(|s| s == "dirty");
    let new_comments = body
        .get("new_comments")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let review_cursor = body
        .get("review_cursor")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| prev_review_cursor.map(ToOwned::to_owned));

    PrPollSnapshot {
        head_oid: head_oid.clone(),
        checks_pending,
        checks_changed,
        check_event_head_oid: head_oid,
        conflict_changed,
        merge_queue_changed: false,
        review_cursor,
        new_comments,
        merged_or_closed,
        rate_limit_retry_after_ms: None,
        read_error: None,
    }
}

/// Run one host-side Cron + PR Watch sweep synchronously/asynchronously (usable by both the
/// production background thread and deterministic integration tests).
pub async fn run_automation_sweep_once(
    service: &Arc<OrchestrationService>,
    http: &reqwest::Client,
    pr_api_base_override: Option<&str>,
    now: i64,
) -> (Vec<(String, TriggerFireOutcome)>, usize) {
    let mut fired = Vec::new();
    let cron_rows: Vec<(String, String, String)> = service
        .with_store(|s| {
            let mut stmt = s
                .conn
                .prepare(
                    "SELECT id, timezone, schedule FROM automation_triggers
                     WHERE kind = 'cron' AND enabled = 1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .collect();
            Ok(rows)
        })
        .unwrap_or_default();

    let vault_locked = service.is_vault_locked();
    for (tid, tz, sched) in cron_rows {
        if let Some(slot_sec) = evaluate_cron_due_slot(&sched, &tz, now) {
            if let Ok(outcome) = service.commit(|s| {
                let cond = s.evaluate_trigger_host_conditions(&tid, vault_locked)?;
                s.fire_cron_trigger(
                    &tid,
                    slot_sec,
                    cond.active_run_exists,
                    cond.credentials_ok,
                    cond.budget_ok,
                    now,
                )
            }) {
                fired.push((tid, outcome));
            }
        }
    }

    let pr_rows: Vec<(String, String, String, i64, String, Option<String>, Option<String>, i64)> =
        service
            .with_store(|s| {
                let mut stmt = s
                    .conn
                    .prepare(
                        "SELECT pr_key, host, repo_id, pr_number, head_oid, review_cursor, etag, last_checked_ms
                         FROM pr_watches WHERE paused = 0 AND terminated = 0",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map([], |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                        ))
                    })
                    .map_err(|e| e.to_string())?
                    .filter_map(Result::ok)
                    .collect();
                Ok(rows)
            })
            .unwrap_or_default();

    let mut polled = 0usize;
    for (pr_key, host, repo_id, pr_num, head_oid, cursor, etag, last_checked) in pr_rows {
        let min_interval = if pr_api_base_override.is_some() {
            0
        } else {
            PR_PENDING_CHECKS_INTERVAL_MS.min(PR_FULL_SWEEP_INTERVAL_MS)
        };
        if last_checked > 0 && now.saturating_sub(last_checked) < min_interval {
            continue;
        }
        let api_base = if let Some(ov) = pr_api_base_override {
            ov.to_string()
        } else if host.starts_with("http://") || host.starts_with("https://") {
            host
        } else {
            format!("https://api.{host}")
        };
        let snap = poll_github_pr_snapshot(
            http,
            &api_base,
            &repo_id,
            pr_num,
            &head_oid,
            cursor.as_deref(),
            etag.as_deref(),
            None,
        )
        .await;
        if service
            .commit(|s| s.reduce_pr_watch_tick(&pr_key, &snap, now))
            .is_ok()
        {
            polled += 1;
        }
    }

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
                    let http = reqwest::Client::builder()
                        .timeout(Duration::from_secs(10))
                        .build()
                        .unwrap_or_else(|_| reqwest::Client::new());
                    let mut interval = tokio::time::interval(Duration::from_secs(15));
                    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    // Wait first interval so startup stays snappy and non-blocking.
                    interval.tick().await;
                    while !stop_bg.load(Ordering::Acquire) && !service.is_frozen() {
                        tokio::select! {
                            _ = wake_bg.notified() => {}
                            _ = interval.tick() => {
                                let _ = run_automation_sweep_once(&service, &http, None, now_ms()).await;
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
        self.wake.notify_waiters();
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
                },
                now,
            )
        })
        .unwrap();

        // Vault locked on host -> trigger blocked with BlockedCredentials even if no client flag passed!
        svc.on_vault_locked(now).unwrap();
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let (fired_locked, _) = run_automation_sweep_once(&svc, &http, None, now).await;
        assert_eq!(fired_locked[0].1, TriggerFireOutcome::BlockedCredentials);

        // Unlock vault -> host fires cron slot once; immediate second sweep deduplicates!
        svc.on_vault_unlocked();
        let (fired_ok, _) = run_automation_sweep_once(&svc, &http, None, now).await;
        assert!(matches!(
            fired_ok[0].1,
            TriggerFireOutcome::CreatedRun { .. }
        ));
        let (fired_dup, _) = run_automation_sweep_once(&svc, &http, None, now).await;
        assert_eq!(fired_dup[0].1, TriggerFireOutcome::SkippedDuplicate);

        // Start a real loopback HTTP PR endpoint and verify active PR Watch polling!
        let app = Router::new().route(
            "/repos/org/repo/pulls/42",
            get(|| async {
                Json(json!({
                    "state": "closed",
                    "merged": true,
                    "head": { "sha": "new-head-42" }
                }))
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
        let (_, polled) = run_automation_sweep_once(&svc, &http, Some(&base), now + 1000).await;
        assert_eq!(polled, 1);
        let terminated: i64 = svc
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT terminated FROM pr_watches WHERE pr_key = 'org/repo#42'",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(terminated, 1);
        srv.abort();
    }
}
