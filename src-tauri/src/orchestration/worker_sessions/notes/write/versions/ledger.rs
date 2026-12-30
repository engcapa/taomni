//! An authorization has no body, note ID or reusable request. A current
//! version needs a separate Notes receipt on the original database.
use super::*;
use rusqlite::params;

const KEY: &str = "notes.owner.version.v1.";
const ORIGINAL: &str = "notes.owner.v1.";
const POLICY: &str = "notes.owner.version.v1";
const HISTORY_POLICY: &str = "notes.owner.version.v2";
const TIMELINE_POLICY: &str = "notes.owner.version.v3";

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Record {
    pub operation: String,
    pub created_by: String,
    pub mode: Mode,
    pub prior: String,
    pub prior_binding: String,
    pub old_updated_at: i64,
    pub root_binding: String,
    pub at: i64,
    pub scope: String,
    pub version: String,
    // The v1 preimage remains unchanged. The bounded v2 descriptor
    // contains IDs and lengths only, never a body or a path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<predecessors::Archive>,
}

pub(super) fn version(id: &str, note: &NoteItem) -> Result<String> {
    digest(&("taomni.notes.owner.body.v1", id, note))
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Record {
    fn key(&self) -> String {
        format!("{KEY}{}", self.operation)
    }
    fn policy(&self) -> &'static str {
        if self
            .history
            .as_ref()
            .is_some_and(predecessors::Archive::timeline)
        {
            TIMELINE_POLICY
        } else if self.history.is_some() {
            HISTORY_POLICY
        } else {
            POLICY
        }
    }
    pub fn binding(&self) -> Result<String> {
        digest(&(self.policy(), self))
    }
    fn audit(&self) -> Result<String> {
        Ok(json!({"action":"notes.write","local":true,"kind":self.mode,
            "binding":self.binding()?})
        .to_string())
    }
    pub fn save(&self, store: &OrchestrationStore) -> Result<()> {
        if store.conn.is_autocommit() {
            return Err(denied());
        }
        store
            .conn
            .execute(
                "INSERT INTO settings(key,value_json,updated_at) VALUES (?1,?2,?3)",
                params![self.key(), json!(self).to_string(), self.at],
            )
            .map_err(|_| denied())?;
        store
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
          VALUES(?1,'desktop:main',?2,'authorized',?3,?4)",
                params![self.operation, self.policy(), self.audit()?, self.at],
            )
            .map_err(|_| denied())?;
        let decision = Decision::load(store, &self.scope, &self.operation)?;
        if decision.binding()? != self.binding()? {
            return Err(denied());
        }
        Ok(())
    }

    fn load(store: &OrchestrationStore, scope: &str, id: &str) -> Result<Self> {
        let (raw,at):(String,i64)=store.conn.query_row(
            "SELECT value_json,updated_at FROM settings WHERE key=?1 AND length(value_json)<2048",
            [format!("{KEY}{id}")],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|denied())?;
        let saved: Self = serde_json::from_str(&raw).map_err(|_| denied())?;
        if raw != json!(saved).to_string()
            || (saved.mode == Mode::Redo && saved.policy() != TIMELINE_POLICY)
            || saved.scope != scope
            || saved.operation != id
            || saved.created_by == id
            || saved.prior == id
            || !uuid(&saved.prior)
            || !uuid(&saved.created_by)
            || saved.old_updated_at <= 0
            || at != saved.at
            || at <= 0
            || at > now_ms()
            || !valid_hash(&saved.version)
            || !valid_hash(&saved.prior_binding)
            || !valid_hash(&saved.root_binding)
        {
            return Err(denied());
        }
        if let Some(archive) = &saved.history {
            archive.validate()?;
        }
        let paired: bool = store
            .conn
            .query_row(
                "SELECT (SELECT count(*) FROM audit_log WHERE operation_id=?1)=1
               AND EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1 AND actor='desktop:main'
               AND policy=?2 AND decision='authorized' AND result=?3 AND created_at=?4)",
                params![id, saved.policy(), saved.audit()?, at],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if !paired {
            return Err(denied());
        }
        Ok(saved)
    }
}

pub(super) enum Decision {
    Original(Grant),
    Revision(Record),
}

impl Decision {
    pub fn load(store: &OrchestrationStore, scope: &str, id: &str) -> Result<Self> {
        if !uuid(id) {
            return Err(denied());
        }
        let flags:(bool,bool)=store.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1),EXISTS(SELECT 1 FROM settings WHERE key=?2)",
            params![format!("{ORIGINAL}{id}"),format!("{KEY}{id}")],
            |r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|denied())?;
        match flags {
            (true, false) => Ok(Self::Original(Grant::load(store, scope, id)?)),
            (false, true) => Ok(Self::Revision(Record::load(store, scope, id)?)),
            _ => Err(denied()),
        }
    }
    fn key(&self) -> String {
        match self {
            Self::Original(g) => format!("{ORIGINAL}{}", g.operation),
            Self::Revision(r) => r.key(),
        }
    }
    pub fn at(&self) -> i64 {
        match self {
            Self::Original(g) => g.at,
            Self::Revision(r) => r.at,
        }
    }
    pub fn created_by(&self) -> &str {
        match self {
            Self::Original(g) => &g.created_by,
            Self::Revision(r) => &r.created_by,
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Self::Original(g) => &g.operation,
            Self::Revision(r) => &r.operation,
        }
    }
    pub fn binding(&self) -> Result<String> {
        match self {
            Self::Original(g) => g.binding(),
            Self::Revision(r) => r.binding(),
        }
    }
    fn kind(&self) -> &'static str {
        match self {
            Self::Original(g) if g.creates() => "create",
            Self::Original(_) => "archive",
            Self::Revision(r) if r.mode == Mode::Update => "update",
            Self::Revision(r) if r.mode == Mode::Redo => "redo",
            Self::Revision(_) => "undo",
        }
    }
    pub fn matches(&self, note: &NoteItem) -> Result<bool> {
        match self {
            Self::Original(g) => Ok(g.creates() && g.matches(note)?),
            Self::Revision(r) => Ok(version(&r.operation, note)? == r.version),
        }
    }
    pub fn tracked(&self) -> bool {
        matches!(self,Self::Revision(r) if r.history.is_some())
    }
    pub fn depth(&self) -> usize {
        match self {
            Self::Revision(r) => r.history.as_ref().map_or(
                usize::from(r.mode == Mode::Update),
                predecessors::Archive::count,
            ),
            _ => 0,
        }
    }
    pub fn timeline(&self) -> bool {
        matches!(self,Self::Revision(r) if r.policy()==TIMELINE_POLICY)
    }
    pub fn redo_depth(&self) -> usize {
        match self {
            Self::Revision(r) => r
                .history
                .as_ref()
                .map_or(0, predecessors::Archive::redo_count),
            _ => 0,
        }
    }
    pub fn has_copies(&self) -> bool {
        self.can_undo() || self.redo_depth() > 0
    }
    pub fn can_undo(&self) -> bool {
        self.depth() > 0
    }
}

// Show every decision, including a permission that never acquired a
// matching Notes receipt. No unpaired result is presented as an effect.
pub(super) fn history(ctx: &Context<'_>, after: Option<&str>, edition: Edition) -> Result<Value> {
    let db = Database::open(ctx)?;
    let store = ctx.owner.store_guard()?;
    let cursor = after
        .map(|id| Decision::load(&store, &db.scope, id))
        .transpose()?;
    let timeline = edition == Edition::Timeline;
    if !timeline && cursor.as_ref().is_some_and(Decision::timeline) {
        return Err(denied());
    }
    // A v1 or v2 client cannot interpret redo decisions. Keep paging on
    // its original keys and require the explicit timeline for v3 effects.
    let mut query=store.conn.prepare(
        "SELECT key FROM settings WHERE (key GLOB 'notes.owner.v1.*' OR key GLOB 'notes.owner.version.v1.*')
         AND (?3 OR json_type(value_json,'$.history.future') IS NULL)
         AND (updated_at<?1 OR (updated_at=?1 AND key<?2)) ORDER BY updated_at DESC,key DESC LIMIT 11"
    ).map_err(|_|denied())?;
    let keys = query
        .query_map(
            params![
                cursor.as_ref().map_or(i64::MAX, Decision::at),
                cursor.as_ref().map(Decision::key),
                timeline
            ],
            |r| r.get::<_, String>(0),
        )
        .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
        .map_err(|_| denied())?;
    let mut items = Vec::new();
    for key in keys.iter().take(10) {
        let id = key
            .strip_prefix(ORIGINAL)
            .or_else(|| key.strip_prefix(KEY))
            .ok_or_else(denied)?;
        let decision = Decision::load(&store, &db.scope, id)?;
        if decision.key() != *key || (!timeline && decision.timeline()) {
            return Err(denied());
        }
        let mut state = receipt::status(&db, &store, &decision)?;
        if edition == Edition::Single && decision.tracked() && state == "reviewable" {
            state = "unverified";
        }
        let mut row = json!({"versionId":id,"createdBy":decision.created_by(),
            "authorizedAtMs":decision.at(),"kind":decision.kind(),"state":state});
        if edition != Edition::Single {
            row["undoDepth"] = json!(if state == "reviewable" {
                decision.depth()
            } else {
                0
            });
        }
        if timeline {
            row["redoDepth"] = json!(if state == "reviewable" {
                decision.redo_depth()
            } else {
                0
            });
        }
        items.push(row);
    }
    db.current(ctx)?;
    Ok(json!({"status":"versions","items":items,"more":keys.len()>10}))
}
