//! Resolve only explicitly eligible session aliases. Never select credentials,
//! hostnames or serialized account options into the Agent service.
use super::{Result, denied, projection::single_line, unavailable};
use crate::{
    orchestration::{executor::EphemeralSecretFilter, store::snapshot::Directory},
    runtime::sqlite_revision::{SqlitePublication, SqliteRevision},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
#[cfg(windows)]
use taomni_profile_locks::windows_private_files::PrivateSqlite;
use uuid::Uuid;
use zeroize::Zeroizing;

struct Source {
    dir: Directory,
    path: PathBuf,
    #[cfg(windows)]
    pinned: PrivateSqlite,
}
impl Source {
    fn open(root: &Path) -> Result<Self> {
        if !root.is_absolute() {
            return Err(denied());
        }
        #[cfg(unix)]
        if root.canonicalize().map_err(|_| denied())? != root {
            return Err(denied());
        }
        let dir = Directory::open(root).map_err(|_| denied())?;
        let path = root.join("taomni.db");
        #[cfg(windows)]
        let pinned = PrivateSqlite::open(&path, false).map_err(|_| denied())?;
        let source = Self {
            dir,
            path,
            #[cfg(windows)]
            pinned,
        };
        source.check()?;
        Ok(source)
    }
    fn check(&self) -> Result<()> {
        #[cfg(windows)]
        self.pinned.verify().map_err(|_| denied())?;
        if !self.dir.member(&self.path).map_err(|_| denied())? {
            return Err(denied());
        }
        for name in ["taomni.db-wal", "taomni.db-shm", "taomni.db-journal"] {
            self.dir
                .member(&self.path.with_file_name(name))
                .map_err(|_| denied())?;
        }
        Ok(())
    }
}

pub(super) struct Catalog {
    source: Source,
    revision: SqliteRevision,
    accounts: Vec<Account>,
}
pub(super) struct Account {
    pub key: String,
    pub id: Zeroizing<String>,
    pub name: Zeroizing<String>,
    pub calendar: bool,
}

impl Catalog {
    pub(super) fn open(root: &Path, epoch: u64) -> Result<Self> {
        let source = Source::open(root)?;
        let revision = SqliteRevision::observe(&source.path).map_err(|_| denied())?;
        let accounts = revision
            .read(|db| eligible(db, epoch).map_err(|_| String::from("unavailable")))
            .map_err(|_| unavailable())?;
        source.check()?;
        Ok(Self {
            source,
            revision,
            accounts,
        })
    }
    pub(super) fn verify(&self) -> Result<()> {
        self.source.check()?;
        self.revision.check_current().map_err(|_| denied())
    }
    pub(super) fn publish(&self) -> Result<SqlitePublication<'_>> {
        let guard = self.revision.lock_current().map_err(|_| denied())?;
        self.source.check()?;
        Ok(guard)
    }
    pub(super) fn get(&self, key: &str) -> Result<&Account> {
        self.accounts
            .iter()
            .find(|a| a.key == key)
            .ok_or_else(denied)
    }
    pub(super) fn calendar_base(&self, account: &Account) -> Result<Zeroizing<String>> {
        if !account.calendar {
            return Err(denied());
        }
        self.verify()?;
        self.revision.read(|db|db.query_row(
            "SELECT json_extract(options_json,'$.mailCalDavUrl') FROM sessions WHERE id=?1 AND session_type='Mail'",
            [account.id.as_str()],|r|r.get::<_,String>(0)).map(Zeroizing::new).map_err(|_|"missing".into())
        ).map_err(|_|denied())
    }
    pub(super) fn view(&self) -> Value {
        Value::Array(
            self.accounts
                .iter()
                .map(|a| json!({"accountRef":a.key,"name":a.name.as_str(),"calendar":a.calendar}))
                .collect(),
        )
    }
}

fn eligible(db: &rusqlite::Connection, epoch: u64) -> Result<Vec<Account>> {
    // Parse only the routing and AI opt-outs inside SQLite. Reject duplicate
    // keys, ambiguous aliases and malformed settings rather than choosing a
    // mailbox the person cannot distinguish in the confirmation.
    let mut stmt=db.prepare(
        "SELECT id,name,
            CASE WHEN json_type(options_json,'$.mailCalDavUrl')='text'
              AND length(json_extract(options_json,'$.mailCalDavUrl')) BETWEEN 9 AND 2048
              AND json_extract(options_json,'$.mailCalDavUrl') LIKE 'https://%'
              AND (SELECT count(*) FROM json_each(options_json) WHERE key='mailCalDavUrl')=1
            THEN 1 ELSE 0 END
          FROM sessions WHERE session_type='Mail'
          AND CASE WHEN length(CAST(options_json AS BLOB))<=262144 AND json_valid(options_json)
               THEN json_type(options_json)='object'
                AND NOT EXISTS (SELECT 1 FROM json_each(options_json)
                    WHERE key IN ('mailIncoming','mailStorageDirectory','mailAiEnabled','mailCacheEnabled')
                    GROUP BY key HAVING count(*)>1)
                AND (json_type(options_json,'$.mailIncoming') IS NULL
                     OR json_extract(options_json,'$.mailIncoming') IS 'imap')
                AND (json_type(options_json,'$.mailStorageDirectory') IS NULL
                     OR json_extract(options_json,'$.mailStorageDirectory') IS '')
                AND COALESCE(json_type(options_json,'$.mailAiEnabled'),'true')='true'
                AND COALESCE(json_type(options_json,'$.mailCacheEnabled'),'true')='true'
               ELSE 0 END
          ORDER BY name COLLATE NOCASE,id LIMIT 65"
    ).map_err(|_|unavailable())?;
    let mut aliases = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut accounts = Vec::new();
    let filter = EphemeralSecretFilter::new(epoch, vec![]);
    let mut rows = stmt.query([]).map_err(|_| unavailable())?;
    while let Some(row) = rows.next().map_err(|_| unavailable())? {
        let (id, name): (String, String) = (
            row.get(0).map_err(|_| denied())?,
            row.get(1).map_err(|_| denied())?,
        );
        if accounts.len() >= 64
            || id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            || !ids.insert(id.clone())
            || !single_line(&name, 192, &filter)
            || !aliases.insert(name.to_lowercase())
        {
            return Err(denied());
        }
        accounts.push(Account {
            key: Uuid::new_v4().to_string(),
            id: Zeroizing::new(id),
            name: Zeroizing::new(name),
            calendar: row.get(2).map_err(|_| denied())?,
        });
    }
    Ok(accounts)
}
