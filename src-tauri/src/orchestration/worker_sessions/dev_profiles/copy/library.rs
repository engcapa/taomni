//! Verify one ordinary Browser bookmark by equality. Do not load options,
//! auth, credentials or a non-matching row through the permissive editor
//! decoder. There is no list endpoint and no caller-controlled projection.
use super::*;
use rusqlite::params;

// Exact output of the Browser editor with just the public-development tag
// and its AI-write block. Matching raw bytes rejects duplicate keys, hidden
// fields, credentials, inherited options and noncanonical representations.
const EDITOR: &str = r#"{"customIcon":"","autoConnect":false,"shortcut":"","description":"","tags":"public-development","disableAiWrite":true}"#;
const COPY: &str = r#"{"disableAiWrite":true}"#;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Selected {
    session_id: String,
    label: String,
    port: u16,
    created_at: i64,
}

pub(super) struct Pair {
    selected: Selected,
    pub target: Entry,
}

fn token(label: &str) -> bool {
    (1..=24).contains(&label.len())
        && label.as_bytes()[0].is_ascii_alphabetic()
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

impl Pair {
    pub(super) fn new(selected: Selected, label: String, vault: u64) -> Result<Self> {
        if !uuid(&selected.session_id)
            || !token(&selected.label)
            || !token(&label)
            || selected.label.eq_ignore_ascii_case(&label)
            || !(1..=now_ms() / 1000).contains(&selected.created_at)
        {
            return Err(denied());
        }
        Entry::new(selected.label.clone(), selected.port, vault)?;
        let target = Entry::new(label, selected.port, vault)?;
        Ok(Self { selected, target })
    }

    fn name(&self) -> String {
        format!("Dev {}", self.selected.label)
    }

    pub(super) fn view(&self) -> Value {
        json!({"name":self.name(),"sessionId":self.selected.session_id,
            "port":self.selected.port,"address":self.target.address(),
            "createdAt":self.selected.created_at,"protocol":"Browser",
            "tag":"public-development","lastConnectedAt":null})
    }

    pub(super) fn bind(
        &self,
        receipt: &Receipt,
        scope: &str,
        client: &Client<'_>,
    ) -> Result<String> {
        if self.selected.session_id == receipt.operation_id
            || self.selected.session_id == receipt.copy_id
            || receipt.issued_at_ms / 1000 < self.selected.created_at
        {
            return Err(denied());
        }
        digest(&(
            POLICY,
            scope,
            &client.ctx.subscription,
            client.ctx.vault,
            client.shell.generation(),
            &self.selected,
            EDITOR,
            &self.target,
            COPY,
            &receipt.operation_id,
            &receipt.copy_id,
            receipt.issued_at_ms,
        ))
    }

    fn row(&self, db: &Database, id: &str, name: &str, at: i64, options: &str) -> Result<()> {
        let exact: bool = db
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM main.sessions
             WHERE id=?1 AND name=?2 AND session_type='Browser' AND host=?3
              AND port=0 AND group_path IS NULL AND username IS NULL
              AND auth_method='\"None\"' AND options_json=?4
              AND created_at=?5 AND updated_at=created_at
              AND last_connected_at IS NULL AND sort_order=0)
             AND (SELECT count(*)=1 FROM (
               SELECT 1 FROM main.sessions WHERE name=?2 COLLATE NOCASE LIMIT 2))",
                params![id, name, self.target.address(), options, at],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if !exact {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn source(&self, db: &Database) -> Result<()> {
        self.row(
            db,
            &self.selected.session_id,
            &self.name(),
            self.selected.created_at,
            EDITOR,
        )
    }

    pub(super) fn available(&self, db: &Database, receipt: &Receipt) -> Result<()> {
        db.available(&self.target)?;
        let free: bool = db
            .conn
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM main.sessions WHERE id=?1)",
                [&receipt.copy_id],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if !free {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn copied(&self, db: &Database, receipt: &Receipt) -> Result<()> {
        self.row(
            db,
            &receipt.copy_id,
            &self.target.name(),
            receipt.issued_at_ms / 1000,
            COPY,
        )
    }

    pub(super) fn insert(&self, db: &Database, receipt: &Receipt) -> Result<()> {
        if db.conn.is_autocommit() {
            return Err(denied());
        }
        self.source(db)?;
        self.available(db, receipt)?;
        // Never call save_session (INSERT OR REPLACE), clone a row, or
        // transfer the opt-in tag. The new bookmark blocks AI writes and
        // has neither an Agent profile grant nor a connection grant.
        let n = db
            .conn
            .execute(
                "INSERT INTO main.sessions(id,name,session_type,group_path,host,port,username,
              auth_method,options_json,created_at,updated_at,last_connected_at,sort_order)
             VALUES(?1,?2,'Browser',NULL,?3,0,NULL,'\"None\"',?4,?5,?5,NULL,0)",
                params![
                    receipt.copy_id,
                    self.target.name(),
                    self.target.address(),
                    COPY,
                    receipt.issued_at_ms / 1000
                ],
            )
            .map_err(|_| denied())?;
        if n != 1 {
            return Err(denied());
        }
        self.copied(db, receipt)
    }
}
