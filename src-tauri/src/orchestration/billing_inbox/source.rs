use super::*;
use page::{Header, START, digest};
use rusqlite::OptionalExtension;
use std::collections::{BTreeMap, BTreeSet};
use trust::Identity;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Source {
    pub generation: String,
    pub provider: String,
    pub alias: String,
    pub reference: String,
    pub sequence: u64,
    pub head: String,
    pub issued: i64,
}

impl Source {
    fn new(id: &Identity, generation: &str) -> Self {
        Self {
            generation: generation.to_owned(),
            provider: id.provider.clone(),
            alias: id.account_alias(generation),
            reference: digest(
                &json!([
                    "billing.inbox.v1",
                    generation,
                    id.provider,
                    id.issuer,
                    id.account
                ])
                .to_string(),
            ),
            sequence: 0,
            head: START.to_owned(),
            issued: 0,
        }
    }

    pub(super) fn matches(&self, id: &Identity) -> bool {
        Self::new(id, &self.generation).reference == self.reference
    }

    pub(super) fn view(&self) -> Value {
        json!({"sourceRef":self.reference,"provider":self.provider,"accountAlias":self.alias,
            "sequence":self.sequence.to_string(),"headSha256":self.head,"issuedAtMs":self.issued})
    }

    fn key(&self) -> String {
        format!("billing.inbox.v1.{}", self.reference)
    }

    pub(super) fn save(&self, s: &OrchestrationStore, raw: &str, now: i64) -> Result<()> {
        s.conn.execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
            params![self.key(),raw,now]).map_err(|_|invalid())?;
        Ok(())
    }

    fn load(&mut self, s: &OrchestrationStore, now: i64) -> Result<()> {
        let raw:Option<String>=s.conn.query_row(
            "SELECT CASE WHEN length(CAST(value_json AS BLOB))<=?2 THEN value_json ELSE '' END FROM settings WHERE key=?1",
            params![self.key(),trust::MAX_ENVELOPE as i64],|r|r.get(0)).optional().map_err(|_|invalid())?;
        if let Some(raw) = raw {
            let header = Header::verify(&raw, self, now)?;
            self.sequence = header.sequence;
            self.head = digest(&raw);
            self.issued = header.issued_at_ms;
        }
        Ok(())
    }
}

// Enumerate only previously bound native billing sessions. A directory
// entry, an untrusted page or a UI string cannot create a new source.
pub(super) fn candidates(s: &OrchestrationStore) -> Result<BTreeMap<String, Source>> {
    let mut stmt=s.conn.prepare(
        "SELECT DISTINCT b.identity_json FROM billing_identities b
         JOIN sessions a ON a.dispatch_id=b.dispatch_id AND a.native_session_ref=b.native_session_ref
             AND a.provider=json_extract(b.identity_json,'$.provider')
         WHERE b.profile_generation=?1 AND length(CAST(b.identity_json AS BLOB))<=4096 LIMIT 4097"
    ).map_err(|_|invalid())?;
    let rows = stmt
        .query_map([s.generation()], |r| r.get::<_, String>(0))
        .map_err(|_| invalid())?;
    let mut sources = BTreeMap::new();
    let mut aliases = BTreeSet::new();
    for (n, row) in rows.enumerate() {
        if n >= 4096 {
            return Err(invalid());
        }
        let id: Identity =
            serde_json::from_str(&row.map_err(|_| invalid())?).map_err(|_| invalid())?;
        if !id.trusted() {
            continue;
        }
        let source = Source::new(&id, s.generation());
        if !sources.contains_key(&source.reference) {
            if sources.len() >= 64
                || !aliases.insert((source.provider.clone(), source.alias.clone()))
            {
                return Err(invalid());
            }
            sources.insert(source.reference.clone(), source);
        }
    }
    Ok(sources)
}

pub(super) fn catalog(s: &OrchestrationStore, now: i64) -> Result<Value> {
    let mut entries = Vec::new();
    let mut blocked = 0usize;
    for mut source in candidates(s)?.into_values() {
        if source.load(s, now).is_err() {
            blocked += 1;
            continue;
        }
        entries.push(source.view());
    }
    Ok(json!({"status":"sources","generation":s.generation(),"items":entries,"blocked":blocked}))
}

pub(super) fn selected(
    s: &OrchestrationStore,
    reference: &str,
    after: &str,
    now: i64,
) -> Result<Source> {
    let mut source = candidates(s)?.remove(reference).ok_or_else(stale)?;
    source.load(s, now)?;
    if source.head != after {
        return Err(stale());
    }
    Ok(source)
}
