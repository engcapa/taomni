//! An attempt is durable before any desktop submission is possible. It is
//! never a retry token. A missing second row always means unknown, including
//! after a host crash between the write and the daemon's reply.
use super::*;
use rusqlite::params;

const POLICY: &str = "notice.task.status.v1";
const LIMIT: i64 = 3;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Attempt {
    operation: String,
    at: i64,
    source: String,
    language: Language,
    nonce: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Accepted,
    NotAccepted,
    Uncertain,
}
impl Outcome {
    fn wire(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::NotAccepted => "notAccepted",
            Self::Uncertain => "uncertain",
        }
    }
}

#[derive(PartialEq, Eq, Debug)]
pub(super) enum Status {
    Available,
    Limited(i64),
    Recorded(Attempt, Option<Outcome>),
}

impl Status {
    pub(super) fn view(&self) -> Value {
        match self {
            Self::Available => json!({"status":"available"}),
            Self::Limited(retry) => json!({"status":"rateLimited","retryAtMs":retry}),
            Self::Recorded(attempt, outcome) => json!({
                "status":outcome.unwrap_or(Outcome::Uncertain).wire(),
                "attemptedAtMs":attempt.at,"language":attempt.language,
                "deliveryConfirmed":false
            }),
        }
    }
}

fn availability(store: &OrchestrationStore, now: i64) -> Result<Status> {
    let (count, latest, first): (i64, Option<i64>, Option<i64>) = store
        .conn
        .query_row(
            "SELECT count(*),max(created_at),min(created_at) FROM audit_log
         WHERE policy='notice.task.status.v1' AND decision='attempt' AND created_at>=?1",
            [now.saturating_sub(60_000)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| denied())?;
    if latest.is_some_and(|t| t > now) || count > LIMIT {
        return Err(denied());
    }
    if count == LIMIT {
        return Ok(Status::Limited(
            first
                .ok_or_else(denied)?
                .checked_add(60_001)
                .ok_or_else(denied)?,
        ));
    }
    Ok(Status::Available)
}

pub(super) fn status(store: &OrchestrationStore, source: &Source, now: i64) -> Result<Status> {
    let mut statement=store.conn.prepare(
        "SELECT actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1 ORDER BY id LIMIT 3"
    ).map_err(|_|denied())?;
    let mut rows = statement
        .query_map([&source.operation], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })
        .map_err(|_| denied())?;
    let Some(first) = rows.next() else {
        return availability(store, now);
    };
    let (actor, policy, decision, raw, at) = first.map_err(|_| denied())?;
    if actor != "desktop:main"
        || policy != POLICY
        || decision != "attempt"
        || raw.len() > 512
        || at <= 0
        || at > now
    {
        return Err(denied());
    }
    let attempt: Attempt = serde_json::from_str(&raw).map_err(|_| denied())?;
    if attempt.at != at
        || attempt.operation != source.operation
        || attempt.source != source.binding
        || !uuid(&attempt.nonce)
        || serde_json::to_string(&attempt).map_err(|_| denied())? != raw
    {
        return Err(denied());
    }
    let Some(second) = rows.next() else {
        return Ok(Status::Recorded(attempt, None));
    };
    let (by, kind, decision, proof, end) = second.map_err(|_| denied())?;
    if by != actor
        || kind != POLICY
        || end < at
        || end > now
        || proof != raw
        || rows.next().is_some()
    {
        return Err(denied());
    }
    let result = match decision.as_str() {
        "accepted" => Outcome::Accepted,
        "notAccepted" => Outcome::NotAccepted,
        "uncertain" => Outcome::Uncertain,
        _ => return Err(denied()),
    };
    Ok(Status::Recorded(attempt, Some(result)))
}

fn write(
    store: &OrchestrationStore,
    attempt: &Attempt,
    decision: &str,
    at: i64,
    expected: i64,
) -> Result<()> {
    if store.conn.is_autocommit() {
        return Err(denied());
    }
    let rows = store
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT ?1,'desktop:main',?2,?3,?4,?5
         WHERE (SELECT count(*) FROM audit_log WHERE operation_id=?1)=?6",
            params![
                attempt.operation,
                POLICY,
                decision,
                serde_json::to_string(attempt).map_err(|_| denied())?,
                at,
                expected
            ],
        )
        .map_err(|_| denied())?;
    if rows != 1 {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn reserve(
    store: &OrchestrationStore,
    source: &Source,
    language: Language,
    now: i64,
) -> Result<Attempt> {
    if status(store, source, now)? != Status::Available {
        return Err(denied());
    }
    let attempt = Attempt {
        operation: source.operation.clone(),
        source: source.binding.clone(),
        language,
        at: now,
        nonce: fresh(),
    };
    write(store, &attempt, "attempt", now, 0)?;
    verify(store, source, &attempt, now)?;
    Ok(attempt)
}

pub(super) fn verify(
    store: &OrchestrationStore,
    source: &Source,
    attempt: &Attempt,
    now: i64,
) -> Result<()> {
    if status(store, source, now)? != Status::Recorded(attempt.clone(), None) {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn finish(
    store: &OrchestrationStore,
    source: &Source,
    attempt: &Attempt,
    outcome: Outcome,
    now: i64,
) -> Result<()> {
    verify(store, source, attempt, now)?;
    write(store, attempt, outcome.wire(), now, 1)?;
    if status(store, source, now)? != Status::Recorded(attempt.clone(), Some(outcome)) {
        return Err(denied());
    }
    Ok(())
}
