//! Only the admitted signed host may unwrap seeds. Core transports ciphertext,
//! a vault-wrapped pairing key and a redacted review. No OTP or URI export.
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use taomni_mfa_engine::{
    crypto::{self, DataKey},
    models::{MfaAccountInput, MfaAccountPatch},
    otp::{self, OtpKind},
    store,
};
use taomni_sync::{Action, Document, Fields, Key, Kind, Replica, Result};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Request {
    Pair {
        id: Uuid,
        code: String,
    },
    // Admitted by the core only under a fresh password permit. This returns
    // the dataset credential, never the MFA data key, a seed or an OTP URI.
    Recover {
        id: Uuid,
        wrapped: String,
    },
    Run {
        id: Uuid,
        wrapped: String,
        action: Action,
    },
}

const EPOCH: &str = "sync-epoch-v1";
fn aad(db: &Connection, id: Uuid, create: bool) -> Result<Vec<u8>> {
    let epoch = match store::meta_get(db, EPOCH)? {
        Some(v) => v,
        None if create => {
            let epoch = Uuid::new_v4().as_bytes().to_vec();
            store::meta_set(db, EPOCH, &epoch)?;
            epoch
        }
        None => return Err("KEY_REQUIRED".into()),
    };
    Ok([b"taomni/totp/sync/v1".as_slice(), id.as_bytes(), &epoch].concat())
}

pub(super) fn execute(db: &Connection, vault: &DataKey, request: Request) -> Result<Value> {
    if db.is_autocommit() {
        return Err("LOCAL_IO".into());
    }
    let (id, wrapped, action) = match request {
        Request::Pair { id, code } => {
            let code = Zeroizing::new(code);
            if Key::parse(Kind::Totp, &code)?.id != id {
                return Err("INVALID".into());
            }
            let (ct, nonce) = crypto::seal(vault, &aad(db, id, true)?, code.as_bytes())?;
            return Ok(Value::String(hex::encode([nonce, ct].concat())));
        }
        Request::Recover { id, wrapped } => (id, wrapped, None),
        Request::Run {
            id,
            wrapped,
            action,
        } => (id, wrapped, Some(action)),
    };
    let bytes = hex::decode(wrapped).map_err(|_| "KEY_REQUIRED")?;
    if bytes.len() <= 12 {
        return Err("KEY_REQUIRED".into());
    }
    let code = crypto::open(vault, &aad(db, id, false)?, &bytes[12..], &bytes[..12])
        .map_err(|_| "KEY_REQUIRED")?;
    let key = Key::parse(
        Kind::Totp,
        std::str::from_utf8(&code).map_err(|_| "KEY_REQUIRED")?,
    )?;
    if key.id != id {
        return Err("KEY_REQUIRED".into());
    }
    let Some(action) = action else {
        return String::from_utf8(code.to_vec())
            .map(Value::String)
            .map_err(|_| "KEY_REQUIRED".into());
    };
    let out = taomni_sync::run(&Accounts(vault), db, &key, action)?;
    let mut encoded = serde_json::to_value(out).map_err(|_| "INTEGRITY")?;
    // Never send more than a notification across the process boundary.
    if encoded["changed"]
        .as_array()
        .is_some_and(|items| !items.is_empty())
    {
        encoded["changed"] = serde_json::json!(["totp"]);
    }
    if serde_json::to_vec(&encoded).map_err(|_| "INTEGRITY")?.len() > 3_900_000 {
        return Err("LIMIT".into());
    }
    Ok(encoded)
}

struct Accounts<'a>(&'a DataKey);
fn integrity<T>(_: T) -> String {
    "INTEGRITY".into()
}
fn field<'a>(row: &'a Fields, k: &str) -> Result<&'a str> {
    row.get(k)
        .map(String::as_str)
        .ok_or_else(|| "INTEGRITY".into())
}

impl Accounts<'_> {
    fn snapshot(&self, db: &Connection, key: &Key) -> Result<(Document, BTreeMap<String, String>)> {
        let mut stmt = db
            .prepare("SELECT id FROM mfa_accounts WHERE kind='totp' ORDER BY id")
            .map_err(integrity)?;
        let ids = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(integrity)?;
        let mut doc = Document::new();
        let mut mapping = BTreeMap::new();
        for id in ids {
            let sealed = store::get_sealed(db, &id.map_err(integrity)?)?.ok_or("INTEGRITY")?;
            let secret = store::open_secret(self.0, &sealed)?;
            let a = sealed.account;
            if a.kind != OtpKind::Totp {
                return Err("INTEGRITY".into());
            }
            let otp = format!(
                "totp/{}/{}/{}/{}",
                a.algorithm.as_str(),
                a.digits,
                a.period,
                otp::encode_base32(&secret)
            );
            let entity = key.identity(b"totp-account", otp.as_bytes())?;
            if mapping.insert(entity.clone(), a.id).is_some() {
                return Err("DUPLICATE_TOTP".into());
            }
            doc.insert(
                entity,
                Fields::from([
                    ("issuer".into(), a.issuer),
                    ("account".into(), a.account_name),
                    ("group".into(), a.group),
                    ("note".into(), a.note),
                    ("pinned".into(), a.pinned.to_string()),
                    ("otp".into(), otp),
                ]),
            );
        }
        Ok((doc, mapping))
    }
}

impl Replica for Accounts<'_> {
    fn read(&self, db: &Connection, key: &Key) -> Result<Document> {
        Ok(self.snapshot(db, key)?.0)
    }
    fn excluded(&self, db: &Connection) -> Result<usize> {
        db.query_row(
            "SELECT COUNT(*) FROM mfa_accounts WHERE kind='hotp'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(integrity)
        .and_then(|n| usize::try_from(n).map_err(integrity))
    }
    fn describe(&self, _: &str, row: &Fields, name: &str, value: &str) -> Result<(String, String)> {
        let mask = |s: &str| {
            s.chars()
                .next()
                .map(|c| format!("{c}•••"))
                .unwrap_or_default()
        };
        let label = mask(row.get("issuer").map(String::as_str).unwrap_or_default());
        let choice = match name {
            "$live" | "pinned" => value.into(),
            "issuer" | "account" | "group" | "note" => mask(value),
            _ => return Err("INTEGRITY".into()),
        };
        Ok((label, choice))
    }
    fn write(
        &self,
        db: &Connection,
        key: &Key,
        before: &Document,
        after: &Document,
    ) -> Result<Vec<String>> {
        let (mut current, ids) = self.snapshot(db, key)?;
        for row in current.values_mut() {
            if let Some(s) = row.get_mut("otp") {
                s.zeroize()
            }
        }
        for (entity, id) in &ids {
            if !after.contains_key(entity)
                && db
                    .execute("DELETE FROM mfa_accounts WHERE kind='totp' AND id=?", [id])
                    .map_err(integrity)?
                    != 1
            {
                return Err("INTEGRITY".into());
            }
        }
        for (entity, row) in after {
            if before.get(entity) == Some(row) {
                continue;
            }
            let otp = field(row, "otp")?;
            if row.len() != 6 || key.identity(b"totp-account", otp.as_bytes())? != *entity {
                return Err("INTEGRITY".into());
            }
            let parts: Vec<_> = otp.split('/').collect();
            let ["totp", algorithm, digits, period, secret] = parts.as_slice() else {
                return Err("INTEGRITY".into());
            };
            let mut input = MfaAccountInput {
                issuer: field(row, "issuer")?.into(),
                account_name: field(row, "account")?.into(),
                group: field(row, "group")?.into(),
                note: field(row, "note")?.into(),
                kind: "totp".into(),
                algorithm: algorithm.to_string(),
                counter: 0,
                digits: digits.parse().map_err(integrity)?,
                period: period.parse().map_err(integrity)?,
                secret: secret.to_string(),
            };
            let valid = store::validate_input(&input);
            input.secret.zeroize();
            let valid = valid.map_err(integrity)?;
            let id = match ids.get(entity) {
                Some(id) => id.clone(),
                None => store::insert_account(db, self.0, &valid)?.id,
            };
            store::update_account(
                db,
                &id,
                &MfaAccountPatch {
                    issuer: valid.issuer,
                    account_name: valid.account_name,
                    group: valid.group,
                    note: valid.note,
                    pinned: field(row, "pinned")?.parse().map_err(integrity)?,
                },
            )?
            .ok_or("INTEGRITY")?;
        }
        let mut check = self.read(db, key)?;
        let matches = check == *after;
        for row in check.values_mut() {
            if let Some(v) = row.get_mut("otp") {
                v.zeroize()
            }
        }
        if !matches {
            return Err("INTEGRITY".into());
        }
        Ok(if before == after {
            vec![]
        } else {
            vec!["totp".into()]
        })
    }
}
