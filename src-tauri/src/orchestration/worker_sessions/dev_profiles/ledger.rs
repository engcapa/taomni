//! The Agent store knows only the authorization and a digest. A matching
//! row in the current Core session library is needed for list and get.
//! These receipts never authorize connecting to a local service.
use super::*;
use rusqlite::params;

const PREFIX: &str = "browser.profile.v1.";
const POLICY: &str = "session.dev_browser.v1";

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Grant {
    pub operation: String,
    pub session: String,
    pub at: i64,
    scope: String,
    version: String,
    original: Option<String>,
}

impl Grant {
    pub(super) fn new(plan: &Plan) -> Result<Self> {
        let session = Uuid::new_v4().to_string();
        let at = now_ms();
        if !(plan.opened..plan.opened + TTL).contains(&at) {
            return Err(denied());
        }
        Ok(Self {
            operation: plan.operation.clone(),
            version: digest(&(POLICY, &plan.operation, &session, at, &plan.entry))?,
            scope: plan.db.scope.clone(),
            original: plan.source.as_ref().map(|(g, _)| g.operation.clone()),
            session,
            at,
        })
    }

    fn action(&self) -> &'static str {
        if self.original.is_some() {
            DUPLICATE
        } else {
            CREATE
        }
    }

    fn key(&self) -> String {
        format!("{PREFIX}{}", self.operation)
    }

    pub(super) fn binding(&self) -> Result<String> {
        digest(&(POLICY, self))
    }

    pub(super) fn matches(&self, entry: &Entry) -> Result<bool> {
        Ok(self.version == digest(&(POLICY, &self.operation, &self.session, self.at, entry))?)
    }

    pub(super) fn detail(&self, entry: &Entry) -> Result<Value> {
        if !self.matches(entry)? {
            return Err(denied());
        }
        Ok(json!({
            "operationId":self.operation,"action":self.action(),"source":self.binding()?,
            "originalOperationId":self.original,"authorizedAtMs":self.at,"entry":entry.view()
        }))
    }

    fn audit(&self) -> Result<String> {
        Ok(json!({"action":self.action(),"binding":self.binding()?,"localOnly":true}).to_string())
    }

    pub(super) fn require(&self, s: &OrchestrationStore, scope: &str) -> Result<()> {
        if self.scope != scope
            || !uuid(&self.operation)
            || !uuid(&self.session)
            || self.session == self.operation
            || self.at <= 0
            || self.at > now_ms()
            || self
                .original
                .as_deref()
                .is_some_and(|id| !uuid(id) || id == self.operation)
            || self.version.len() != 64
            || !self.version.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(denied());
        }
        let paired: bool = s
            .conn
            .query_row(
                "SELECT COUNT(*)=1 AND SUM(CASE WHEN policy=?2 AND decision='authorized'
                AND actor='desktop:main' AND result=?3 AND created_at=?4 THEN 1 ELSE 0 END)=1
             AND EXISTS(SELECT 1 FROM settings WHERE key=?5 AND updated_at=?4 AND value_json=?6)
             FROM audit_log WHERE operation_id=?1",
                params![
                    self.operation,
                    POLICY,
                    self.audit()?,
                    self.at,
                    self.key(),
                    json!(self).to_string()
                ],
                |row| row.get(0),
            )
            .map_err(|_| denied())?;
        if !paired {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn record(&self, s: &OrchestrationStore) -> Result<()> {
        if s.conn.is_autocommit() {
            return Err(denied());
        }
        s.conn
            .execute(
                "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                params![self.key(), json!(self).to_string(), self.at],
            )
            .map_err(|_| denied())?;
        s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main',?2,'authorized',?3,?4)",
                params![self.operation, POLICY, self.audit()?, self.at],
            )
            .map_err(|_| denied())?;
        self.require(s, &self.scope)
    }

    fn load(s: &OrchestrationStore, scope: &str, id: &str) -> Result<Self> {
        if !uuid(id) {
            return Err(denied());
        }
        let raw: String = s
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key=?1 AND length(value_json)<1024",
                [format!("{PREFIX}{id}")],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        let saved: Self = serde_json::from_str(&raw).map_err(|_| denied())?;
        if saved.operation != id {
            return Err(denied());
        }
        saved.require(s, scope)?;
        Ok(saved)
    }
}

pub(super) fn read(ctx: &Owner<'_>, db: &Database, id: &str) -> Result<(Grant, Entry)> {
    let store = ctx.service.store_guard()?;
    let grant = Grant::load(&store, &db.scope, id)?;
    let entry = db.exact(&grant, ctx.vault)?;
    db.current(ctx)?;
    Ok((grant, entry))
}

enum Display {
    Available(String),
    #[cfg(target_os = "linux")]
    Missing,
    Unavailable,
}

pub(super) fn page(ctx: &Owner<'_>, db: &Database, after: Option<&str>) -> Result<Value> {
    select(ctx, db, after, |_, entry| {
        Ok(entry.map_or(Display::Unavailable, |e| Display::Available(e.name())))
    })
}

#[cfg(target_os = "linux")]
pub(super) fn candidates(
    ctx: &Owner<'_>,
    db: &Database,
    after: Option<&str>,
    grouped: bool,
) -> Result<Value> {
    select(ctx, db, after, |g, entry| {
        Ok(match (db.never_opened(g)?, entry) {
            (None, _) => Display::Missing,
            (Some(true), Some(entry))
                if disclosure::eligible(&entry) && (!grouped || db.unique_display(&entry)?) =>
            {
                Display::Available(entry.name())
            }
            _ => Display::Unavailable,
        })
    })
}

fn select(
    ctx: &Owner<'_>,
    db: &Database,
    after: Option<&str>,
    display: impl Fn(&Grant, Option<Entry>) -> Result<Display>,
) -> Result<Value> {
    let s = ctx.service.store_guard()?;
    let cursor = after.map(|id| Grant::load(&s, &db.scope, id)).transpose()?;
    let mut query=s.conn.prepare(
        "SELECT key FROM settings WHERE key GLOB 'browser.profile.v1.*'
             AND (updated_at < ?1 OR (updated_at=?1 AND key<?2)) ORDER BY updated_at DESC,key DESC LIMIT 11"
    ).map_err(|_|denied())?;
    let names = query
        .query_map(
            params![
                cursor.as_ref().map_or(i64::MAX, |g| g.at),
                cursor.as_ref().map(Grant::key)
            ],
            |r| r.get::<_, String>(0),
        )
        .map_err(|_| denied())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| denied())?;
    let mut items = Vec::new();
    for key in names.iter().take(10) {
        let id = key.strip_prefix(PREFIX).ok_or_else(denied)?;
        let grant = Grant::load(&s, &db.scope, id)?;
        let mut item = json!({"operationId":id,"action":grant.action(),"authorizedAtMs":grant.at,
            "status":"unavailable"});
        match display(&grant, db.exact(&grant, ctx.vault).ok())? {
            #[cfg(target_os = "linux")]
            Display::Missing => item["status"] = json!("missing"),
            Display::Available(name) => {
                item["name"] = json!(name);
                item["status"] = json!("matches");
            }
            Display::Unavailable => {}
        }
        items.push(item);
    }
    db.current(ctx)?;
    Ok(json!({"status":"profiles","after":after,"more":names.len()>10,"items":items}))
}
