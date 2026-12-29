//! A supervisor notification is a wake-up, never the sole copy of a
//! native permission decision. Reconcile a lost subscription segment in
//! sequence order. Live notification and catch-up share one consumption.
use super::*;
use std::time::Duration;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

const BATCH: i64 = 16;

pub(super) struct Row {
    pub seq: i64,
    pub id: String,
    pub dispatch: String,
}

pub(super) struct Cursor {
    after: i64,
    through: i64,
}

impl Cursor {
    pub(super) fn current(s: &OrchestrationStore) -> Result<Self> {
        let mark = i64::try_from(s.watermark_seq().map_err(|_| stale())?).map_err(|_| stale())?;
        Ok(Self {
            after: mark,
            through: mark,
        })
    }

    // Never start at a previous application's watermark. A new runtime
    // has no original transport on which it can answer old requests.
    pub(super) fn next(&mut self, s: &OrchestrationStore) -> Result<Vec<Row>> {
        if self.through == self.after {
            let current = Self::current(s)?.through;
            if current < self.after {
                return Err(stale());
            }
            self.through = current;
        }
        if self.through == self.after {
            return Ok(Vec::new());
        }
        let mut query = s
            .conn
            .prepare(
                "SELECT e.seq,e.entity_id,a.dispatch_id FROM events e
             JOIN approvals a ON a.id=e.entity_id AND a.run_id=e.run_id
             WHERE e.seq>?1 AND e.seq<=?2 AND e.generation=?3
               AND e.event_type='approval.decided' AND a.command GLOB 'provider.*'
               AND a.state IN ('allowed','denied') AND a.consumed_at IS NULL
               AND a.principal_ref='desktop-human' AND a.owner_label='main' AND a.owner_revision=1
               AND CASE WHEN json_valid(a.action_binding_json) THEN
                 (json_extract(a.action_binding_json,'$.acpResident.phase')='waiting'
                   AND json_extract(a.action_binding_json,'$.acpResident.generation')=?3
                   AND json_extract(a.action_binding_json,'$.claudeResident') IS NULL
                   AND json_extract(a.action_binding_json,'$.codexResident') IS NULL)
                 OR (json_extract(a.action_binding_json,'$.claudeResident.phase')='waiting'
                   AND json_extract(a.action_binding_json,'$.claudeResident.generation')=?3
                   AND json_extract(a.action_binding_json,'$.acpResident') IS NULL
                   AND json_extract(a.action_binding_json,'$.codexResident') IS NULL)
                 OR (json_extract(a.action_binding_json,'$.codexResident.phase')='waiting'
                   AND json_extract(a.action_binding_json,'$.claudeResident') IS NULL
                   AND json_extract(a.action_binding_json,'$.codexResident.generation')=?3
                   AND json_extract(a.action_binding_json,'$.acpResident') IS NULL)
                 ELSE 0 END
             ORDER BY e.seq LIMIT ?4",
            )
            .map_err(|_| stale())?;
        let rows = query
            .query_map(
                params![self.after, self.through, s.generation(), BATCH],
                |row| {
                    Ok(Row {
                        seq: row.get(0)?,
                        id: row.get(1)?,
                        dispatch: row.get(2)?,
                    })
                },
            )
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(|_| stale())?;
        self.after = if rows.len() == BATCH as usize {
            rows.last().ok_or_else(stale)?.seq
        } else {
            self.through
        };
        Ok(rows)
    }
}

pub(in crate::orchestration) struct Monitor {
    wake: Arc<Notify>,
    handle: tokio::task::JoinHandle<()>,
}

impl Monitor {
    pub(in crate::orchestration) fn start(
        runtime: Arc<OrchestrationSupervisor>,
        cancel: CancellationToken,
    ) -> Self {
        let wake = Arc::new(Notify::new());
        let signal = wake.clone();
        // Capture the watermark synchronously before the first launch.
        let cursor = runtime
            .service
            .store_guard()
            .and_then(|s| Cursor::current(&s));
        let handle = tokio::spawn(async move {
            let Ok(mut cursor) = cursor else {
                runtime.service.shutdown();
                return;
            };
            let mut sweep = tokio::time::interval(Duration::from_secs(1));
            sweep.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    biased;
                    _=cancel.cancelled()=>break,
                    _=signal.notified()=>(),
                    // A single large commit can exceed the service's
                    // broadcast publication limit without RecvError::Lagged.
                    _=sweep.tick()=>(),
                }
                if !runtime.managed {
                    continue;
                }
                loop {
                    if cancel.is_cancelled() {
                        return;
                    }
                    let more = match reconcile(&runtime, &mut cursor, &cancel).await {
                        Ok(more) => more,
                        Err(_) => {
                            // Do not move past an unreadable range.
                            tracing::warn!("Could not inspect resident ACP decisions");
                            break;
                        }
                    };
                    if !more {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            }
        });
        Self { wake, handle }
    }

    pub(in crate::orchestration) fn lagged(&self) {
        self.wake.notify_one()
    }
    pub(in crate::orchestration) fn finished(&self) -> bool {
        self.handle.is_finished()
    }
    pub(in crate::orchestration) async fn join(
        self,
    ) -> std::result::Result<(), tokio::task::JoinError> {
        self.handle.await
    }
}

pub(super) async fn reconcile(
    runtime: &OrchestrationSupervisor,
    cursor: &mut Cursor,
    cancel: &CancellationToken,
) -> Result<bool> {
    let rows = cursor.next(&*runtime.service.store_guard()?)?;
    for request in rows {
        if cancel.is_cancelled() {
            break;
        }
        let _ = deliver(
            runtime,
            &request.dispatch,
            &request.id,
            None,
            Source::Ledger(request.seq),
        )
        .await;
    }
    Ok(cursor.after < cursor.through)
}
