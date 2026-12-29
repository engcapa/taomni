//! Pull request observations are compared with the last complete poll, per watch.
//! A failed secondary endpoint must not advance the cursor or replace a known check state.
use super::automation_rt::PrPollSnapshot;
use super::scheduler::store_err;
use super::service::OrchestrationService;
use reqwest::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};

mod observe;
pub(in crate::orchestration) mod report;

const API: &str = "https://api.github.com";

fn segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !matches!(s, "." | "..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub(super) fn valid_repo(s: &str) -> bool {
    s.split_once('/')
        .is_some_and(|(owner, repo)| segment(owner) && segment(repo))
}

#[derive(Default)]
struct Baseline {
    snapshot: Option<report::Summary>,
    checks: Option<String>,
    dirty: Option<bool>,
    queued: Option<bool>,
}

struct Watch {
    key: String,
    repo: String,
    number: i64,
    head: String,
    cursor: Option<String>,
    revision: i64,
    baseline: Baseline,
}

#[cfg_attr(test, derive(Debug))]
enum Failure {
    Throttle(i64),
    HeadMoved(String),
    Read,
}
/// Independent monotonic IDs for GitHub reviews, issue comments and inline
/// review comments. Old numeric receipts are still review-only cursors.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct CommentCursor {
    review: u64,
    issue: u64,
    inline: u64,
}
impl CommentCursor {
    fn decode(value: Option<&str>) -> Result<Self, Failure> {
        match value {
            None => Ok(Self::default()),
            Some(s) => {
                if let Ok(review) = s.parse() {
                    Ok(Self {
                        review,
                        ..Self::default()
                    })
                } else {
                    serde_json::from_str(s).map_err(|_| Failure::Read)
                }
            }
        }
    }
    fn encode(&self) -> String {
        if self.issue == 0 && self.inline == 0 {
            self.review.to_string()
        } else {
            serde_json::to_string(self).expect("numeric cursor")
        }
    }
}
fn advance_comments(rows: Vec<Value>, old: &mut u64) -> Result<usize, Failure> {
    let before = *old;
    let mut ids = std::collections::BTreeSet::new();
    for row in rows {
        let id = row["id"]
            .as_u64()
            .filter(|id| *id > 0)
            .ok_or(Failure::Read)?;
        if !ids.insert(id) {
            return Err(Failure::Read);
        }
    }
    *old = ids.last().copied().unwrap_or(before).max(before);
    Ok(ids.into_iter().filter(|id| *id > before).count())
}

struct Api<'a> {
    manual: bool,
    feedback: bool,
    client: &'a Client,
    base: &'a str,
    token: Option<&'a str>,
}

impl Api<'_> {
    async fn response(&self, path: &str) -> Result<reqwest::Response, Failure> {
        let mut req = self
            .client
            .get(format!("{}{path}", self.base))
            .header("User-Agent", "taomni-orchestrator/1.0")
            .header("Accept", "application/vnd.github+json");
        if let Some(token) = self.token {
            if self.base != API {
                return Err(Failure::Read);
            }
            req = req.bearer_auth(token);
        }
        let response = req.send().await.map_err(|_| Failure::Read)?;
        let headers = response.headers();
        let seconds = |key: &str| headers.get(key)?.to_str().ok()?.parse::<i64>().ok();
        if response.status().as_u16() == 429
            || (response.status().as_u16() == 403
                && (seconds("retry-after").is_some()
                    || seconds("x-ratelimit-remaining") == Some(0)))
        {
            let retry = seconds("retry-after")
                .map(|s| s.saturating_mul(1000))
                .or_else(|| {
                    seconds("x-ratelimit-reset").map(|t| {
                        t.saturating_mul(1000)
                            .saturating_sub(super::store::now_ms())
                    })
                })
                .unwrap_or(60_000);
            return Err(Failure::Throttle(retry.max(1000)));
        }
        Ok(response)
    }
    async fn get(&self, path: &str) -> Result<Value, Failure> {
        let mut response = self.response(path).await?;
        if !response.status().is_success() {
            return Err(Failure::Read);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Read)? {
            if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err(Failure::Read);
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|_| Failure::Read)
    }

    async fn pages(&self, path: &str, checks: bool) -> Result<Vec<Value>, Failure> {
        let mut rows = Vec::new();
        let mut progress = report::Pages::default();
        for page in 1..=10 {
            let mut data = self
                .get(&format!("{path}?per_page=100&page={page}"))
                .await?;
            let last = checks && progress.accept(&data)?;
            let values = if checks {
                &mut data["check_runs"]
            } else {
                &mut data
            };
            let items = values.as_array_mut().ok_or(Failure::Read)?;
            if items.len() > 100 {
                return Err(Failure::Read);
            }
            let done = last || items.len() < 100;
            rows.append(items);
            if done {
                return Ok(rows);
            }
        }
        Err(Failure::Read)
    }

    async fn poll(&self, w: &Watch) -> (PrPollSnapshot, Baseline) {
        let mut snap = PrPollSnapshot {
            head_oid: w.head.clone(),
            check_event_head_oid: w.head.clone(),
            review_cursor: w.cursor.clone(),
            checks_changed: false,
            checks_pending: false,
            conflict_changed: false,
            merge_queue_changed: false,
            new_comments: 0,
            merged_or_closed: None,
            rate_limit_retry_after_ms: None,
            read_error: None,
        };
        match self.observe(w, snap.clone()).await {
            Ok(result) => return result,
            Err(Failure::Read) => snap.read_error = Some("github_read_failed".into()),
            Err(Failure::HeadMoved(head)) => {
                snap.head_oid = head;
                snap.check_event_head_oid.clear();
                snap.checks_pending = true;
            }
            Err(Failure::Throttle(delay)) => {
                snap.checks_pending = true;
                snap.rate_limit_retry_after_ms = Some(delay);
                snap.read_error = Some("github_rate_limited".into());
            }
        }
        (snap, Baseline::default())
    }
}

pub async fn poll_github_pr_snapshot(
    client: &Client,
    api_base: &str,
    repo_id: &str,
    pr_number: i64,
    prev_head_oid: &str,
    prev_review_cursor: Option<&str>,
    _etag: Option<&str>,
    bearer_token: Option<&str>,
) -> PrPollSnapshot {
    let api = Api {
        manual: false,
        feedback: false,
        client,
        base: api_base.trim_end_matches('/'),
        token: bearer_token,
    };
    api.poll(&Watch {
        key: String::new(),
        repo: repo_id.into(),
        number: pr_number,
        head: prev_head_oid.into(),
        cursor: prev_review_cursor.map(str::to_owned),
        revision: 0,
        baseline: Baseline::default(),
    })
    .await
    .0
}

// Resolve the same Settings file and saved session as the desktop on each due sweep.
// Explicitly disable ambient HTTP(S)_PROXY and never recover a proxy error with a direct client.
pub(super) fn github_client(service: &OrchestrationService) -> Result<Client, String> {
    let config =
        crate::proxy::AppProxyConfig::load_strict(&crate::proxy::default_app_proxy_path())?;
    let host = service.live_reads.as_ref().ok_or("Core unavailable")?;
    let vault = host.vault.upgrade().ok_or("Vault unavailable")?;
    let db = if config.enabled && config.mode == "session" {
        let path = host
            .proxy_db
            .as_ref()
            .ok_or("Proxy session database unavailable")?;
        Some(
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| "Proxy session database unavailable")?,
        )
    } else {
        None
    };
    let proxy = crate::proxy::resolve_strict_with_db(&config, db.as_ref(), Some(&vault))?;
    let mut builder = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(10));
    if let Some(p) = proxy {
        builder = builder.proxy(reqwest::Proxy::all(p.to_url()).map_err(|_| "Invalid proxy")?);
    }
    builder
        .build()
        .map_err(|_| "GitHub client unavailable".to_string())
}

pub(super) async fn sweep(
    service: &OrchestrationService,
    http: &Client,
    override_base: Option<&str>,
    now: i64,
) -> usize {
    if service.is_vault_locked() || service.is_frozen() {
        return 0;
    }
    let watches = service.with_store(|store| {
        if report::manual::blocked(store,now).unwrap_or(true) {
            return Ok(Vec::new());
        }
        let mut stmt = store.conn.prepare(
            "SELECT w.pr_key,w.repo_id,w.pr_number,w.head_oid,w.review_cursor,w.updated_at_ms,
                    p.checks_hash,p.conflict,p.queued
             FROM pr_watches w LEFT JOIN pr_poll_state p ON p.pr_key=w.pr_key
             WHERE w.host='github.com' AND w.paused=0 AND w.terminated=0 AND COALESCE(p.due_ms,0)<=?1
             ORDER BY COALESCE(p.due_ms,0),w.pr_key LIMIT 16"
        ).map_err(|e|e.to_string())?;
        let rows = stmt.query_map([now], |r| {
            Ok(Watch {
                key: r.get(0)?,
                repo: r.get(1)?,
                number: r.get(2)?,
                head: r.get(3)?,
                cursor: r.get(4)?,
                revision: r.get(5)?,
                baseline: Baseline {
                    snapshot:None,
                    checks: r.get(6)?,
                    dirty: r.get(7)?,
                    queued: r.get(8)?,
                },
            })
        }).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
    }).unwrap_or_default();
    if watches.is_empty() {
        return 0;
    }
    let settings_client;
    let http = if override_base.is_none() {
        let Ok(client) = github_client(service) else {
            tracing::warn!("PR Watch paused for this sweep, Settings proxy unavailable");
            return 0;
        };
        settings_client = client;
        &settings_client
    } else {
        http
    };
    let epoch = service.vault_epoch();
    let mut polled = 0;
    for watch in watches {
        if service.is_vault_locked() || service.vault_epoch() != epoch || service.is_frozen() {
            break;
        }
        // Serialize requests for the same GitHub identity, including
        // one-off reads. A shared Retry-After cannot be bypassed.
        let Ok(_network) = service.pr_reports.1.network.try_lock() else {
            break;
        };
        if service
            .with_store(|s| Ok(report::manual::blocked(s, now).unwrap_or(true)))
            .unwrap_or(true)
        {
            break;
        }
        let token = if override_base.is_none() {
            match std::env::var("TAOMNI_GITHUB_TOKEN_REF") {
                Ok(reference) if reference.starts_with("vault:") && reference.len() > 6 => {
                    let Some(token) = service
                        .live_reads
                        .as_ref()
                        .and_then(|h| h.vault.upgrade())
                        .and_then(|v| {
                            v.resolve_for_kind(&reference, "github-pr-watch")
                                .ok()
                                .flatten()
                        })
                        .filter(|t| !t.trim().is_empty())
                    else {
                        break;
                    };
                    Some(token)
                }
                Err(std::env::VarError::NotPresent) => None,
                _ => break,
            }
        } else {
            None
        };
        let api = Api {
            manual: false,
            feedback: false,
            client: http,
            base: override_base.unwrap_or(API),
            token: token.as_ref().map(|t| t.as_str()),
        };
        let polling = api.poll(&watch);
        tokio::pin!(polling);
        let (snap, baseline) = loop {
            tokio::select! {
                result=&mut polling=>break result,
                _=tokio::time::sleep(std::time::Duration::from_millis(200))=>{
                    if service.is_frozen() || service.is_vault_locked() || service.vault_epoch()!=epoch {
                        return polled;
                    }
                }
            }
        };
        if service.is_frozen() || service.is_vault_locked() || service.vault_epoch() != epoch {
            break;
        }
        let delay_origin = if override_base.is_some() {
            now
        } else {
            now.max(super::store::now_ms())
        };
        let recorded = service.commit_then(
            |s| {
                let current: bool = s
                    .conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM pr_watches WHERE pr_key=?1
                 AND paused=0 AND terminated=0 AND updated_at_ms=?2)",
                        rusqlite::params![watch.key, watch.revision],
                        |r| r.get(0),
                    )
                    .map_err(|e| store_err("watch revision", e))?;
                if !current || service.is_vault_locked() || service.vault_epoch() != epoch {
                    return Ok(None);
                }
                let tick = s.reduce_pr_watch_tick(&watch.key, &snap, delay_origin)?;
                let due = delay_origin.saturating_add(tick.next_poll_delay_ms);
                s.conn
                    .execute(
                        "INSERT INTO pr_poll_state(pr_key,due_ms,checks_hash,conflict,queued)
                 VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(pr_key) DO UPDATE SET due_ms=?2, checks_hash=COALESCE(?3,checks_hash),
                    conflict=COALESCE(?4,conflict),queued=COALESCE(?5,queued)",
                        rusqlite::params![
                            watch.key,
                            due,
                            baseline.checks,
                            baseline.dirty,
                            baseline.queued
                        ],
                    )
                    .map_err(|e| store_err("watch next poll", e))?;
                if snap.rate_limit_retry_after_ms.is_some() {
                    report::manual::record_backoff(s, due, delay_origin)?;
                }
                // Only a complete, unchanged-head observation can consume the
                // queue. Head transitions invalidate old plans; the next complete
                // poll qualifies a new revision. A partial/failed read or rate
                // limit is never a consumption ticket.
                let eligible = !tick.paused
                    && !tick.terminated
                    && snap.read_error.is_none()
                    && snap.rate_limit_retry_after_ms.is_none()
                    && snap.head_oid == watch.head
                    && baseline.checks.is_some();
                let revision = if eligible {
                    Some(
                        s.conn
                            .query_row(
                                "SELECT updated_at_ms FROM pr_watches WHERE pr_key=?1",
                                [&watch.key],
                                |r| r.get::<_, i64>(0),
                            )
                            .map_err(|e| store_err("read verified watch revision", e))?,
                    )
                } else {
                    None
                };
                Ok(Some(revision))
            },
            |result| {
                if let Some(revision) = result {
                    service.pr_reports.publish(
                        service,
                        &watch,
                        revision,
                        baseline.snapshot,
                        epoch,
                        delay_origin,
                    );
                }
                Ok(result)
            },
        );
        if let Ok(Some(revision)) = recorded {
            polled += 1;
            if let Some(revision) = revision {
                super::pr_revision::consume(
                    service,
                    &watch.key,
                    &watch.head,
                    revision,
                    epoch,
                    delay_origin,
                );
            }
        }
        if snap.rate_limit_retry_after_ms.is_some() {
            break;
        }
    }
    polled
}

#[test]
fn github_targets_and_cron_forms_are_restricted() {
    assert!(valid_repo("org/a.b"));
    for bad in ["other", "org/..", "x/y/z", "a/b?secret", "a//b"] {
        assert!(!valid_repo(bad))
    }
    assert!(super::automation_loop::valid_schedule(
        "*/5 9,12 * * 1",
        "UTC"
    ));
    for bad in ["*/0 * * * *", "1 25 * * *", "* * 0 * *", "* * * * 7"] {
        assert!(!super::automation_loop::valid_schedule(bad, "UTC"))
    }
}

#[test]
fn github_comment_cursors_keep_each_namespace_and_reject_duplicate_pages() {
    let mut c = CommentCursor::decode(Some("105")).unwrap();
    assert_eq!(
        advance_comments(vec![serde_json::json!({"id":108})], &mut c.review).unwrap(),
        1
    );
    assert_eq!(
        advance_comments(vec![serde_json::json!({"id":7})], &mut c.issue).unwrap(),
        1
    );
    assert_eq!(
        advance_comments(vec![serde_json::json!({"id":7})], &mut c.inline).unwrap(),
        1
    );
    let encoded = c.encode();
    assert_ne!(encoded, "108");
    let mut reopened = CommentCursor::decode(Some(&encoded)).unwrap();
    assert_eq!(
        advance_comments(vec![serde_json::json!({"id":7})], &mut reopened.issue).unwrap(),
        0
    );
    assert!(
        advance_comments(
            vec![serde_json::json!({"id":8}), serde_json::json!({"id":8})],
            &mut reopened.inline
        )
        .is_err()
    );
}
