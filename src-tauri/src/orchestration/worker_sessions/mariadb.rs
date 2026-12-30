//! Independent authority for the MariaDB wire path. A saved MySQL endpoint
//! is transport metadata only. No MySQL target, pin or grant is accepted.
use super::{
    Engine, Failure, OrchestrationService, Projection, Review, Scope, catalog::Target, denied,
    metadata::Column,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    pub account_host: String,
    pub server_version: String,
    pub server_id: u32,
    pub server_uid_sha256: String,
    pub root_sha256: String,
    pub table_tag_sha256: String,
    pub created_unix: u64,
}

fn version(value: &str) -> bool {
    let Some((patch, suffix)) = value
        .strip_prefix("10.11.")
        .and_then(|v| v.split_once("-MariaDB"))
    else {
        return false;
    };
    value.len() <= 96
        && !patch.starts_with('0')
        && patch.bytes().all(|b| b.is_ascii_digit())
        && patch.parse::<u16>().is_ok_and(|v| v >= 6)
        && (suffix.is_empty() || suffix.starts_with(['-', '+']))
        && suffix
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-+:_~".contains(&c))
        && !suffix.to_ascii_lowercase().contains("mariadb")
}

impl Pin {
    fn valid(&self) -> bool {
        let hashes = [
            &self.root_sha256,
            &self.server_uid_sha256,
            &self.table_tag_sha256,
        ];
        self.account_host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| {
                !ip.is_unspecified()
                    && !ip.is_multicast()
                    && !ip.is_broadcast()
                    && ip.to_string() == self.account_host
            })
            && version(&self.server_version)
            && self.server_id >= 2
            && (1_000_000_000..=4_102_444_799).contains(&self.created_unix)
            && hashes.iter().copied().collect::<BTreeSet<_>>().len() == 3
            && hashes.iter().all(|hash| {
                hash.len() == 64
                    && hash
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                    && hash.bytes().any(|c| c != b'0')
            })
    }
}

pub(super) fn requested<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Pin>, D::Error> {
    let pin = Pin::deserialize(d)?;
    if !pin.valid() {
        return Err(serde::de::Error::custom("invalid MariaDB registration"));
    }
    Ok(Some(pin))
}

pub(super) fn same_instance(one: &Target, other: &Target) -> bool {
    one.mariadb
        .as_ref()
        .zip(other.mariadb.as_ref())
        .is_some_and(|(a, b)| a.server_uid_sha256 == b.server_uid_sha256)
}

pub(super) fn approved(t: &Target) -> Result<&Pin, Failure> {
    let pin = t
        .mariadb
        .as_ref()
        .filter(|v| v.valid())
        .ok_or(Failure::Permissions)?;
    if t.engine != Engine::Mariadb
        || t.server_major != 10
        || t.mysql.is_some()
        || t.foreign_key.is_some()
        || t.relation_stats.is_some()
        || !t.indexes.is_empty()
        || !t.mysql_indexes.is_empty()
        || t.schema != t.database
        || matches!(
            t.database.as_str(),
            "mysql" | "information_schema" | "sys" | "performance_schema"
        )
        || matches!(
            t.principal.as_str(),
            "root" | "admin" | "mysql" | "mariadb" | "public"
        )
        || t.principal.len() > 32
        || !(1..=32).contains(&t.columns.len())
        || !t.columns.iter().all(|c| super::catalog::identifier(c))
        || t.columns.iter().collect::<BTreeSet<_>>().len() != t.columns.len()
    {
        return Err(Failure::Permissions);
    }
    Ok(pin)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Consent {
    confirmed: bool,
    columns_only: bool,
    mariadb_owner: String,
    target_ref: String,
    database: String,
    table: String,
    columns: Vec<String>,
    mariadb: Pin,
}

pub(super) fn consent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}

pub(super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    choice: Option<&Consent>,
) -> super::Result<Option<String>> {
    if review.access.scope != Scope::MariaColumns {
        return if choice.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let choice = choice.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let t = &remote.source.target;
    let reference = t.digest();
    if !choice.confirmed
        || !choice.columns_only
        || choice.target_ref != reference
        || choice.database != t.database
        || choice.table != t.table
        || choice.columns != t.columns
        || &choice.mariadb != approved(t).map_err(|_| denied())?
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::MariaColumns,
        &choice.mariadb_owner,
    )?;
    Ok(Some(reference))
}

// Keep the projection inseparable from the selected target and the
// one-use review. A generic column vector has neither proof.
pub(super) struct Observation {
    reference: String,
    ticket: zeroize::Zeroizing<String>,
    columns: Vec<Column>,
}
impl Observation {
    pub(super) fn checked(
        ticket: &str,
        t: &Target,
        rows: Vec<(String, &'static str, bool)>,
    ) -> Result<Self, Failure> {
        approved(t)?;
        if ticket.is_empty() || rows.len() != t.columns.len() {
            return Err(Failure::Permissions);
        }
        let columns = rows
            .into_iter()
            .zip(&t.columns)
            .map(|((name, category, nullable), expected)| {
                if !matches!(
                    category,
                    "integer" | "number" | "text" | "binary" | "temporal"
                ) {
                    return Err(Failure::Failed);
                }
                Column::checked(expected, name, category, nullable)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            reference: t.digest(),
            ticket: zeroize::Zeroizing::new(ticket.to_owned()),
            columns,
        })
    }
    pub(super) fn response(&self, t: &Target, operation: &str) -> super::Result<Value> {
        approved(t).map_err(|_| denied())?;
        if self.reference != t.digest() {
            return Err(denied());
        }
        Ok(
            json!({"operationId":operation,"action":super::MARIADB,"schema":t.schema,
            "table":t.table,"columns":self.columns}),
        )
    }
}

pub(super) fn bound(review: &Review, projection: &Projection) -> bool {
    match projection {
        Projection::MariaColumns(value) => {
            review.access.scope == Scope::MariaColumns
                && value.ticket.as_str() == review.token
                && review
                    .remote()
                    .is_ok_and(|r| r.source.target.digest() == value.reference)
        }
        _ => review.access.scope != Scope::MariaColumns,
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn example() -> Value {
    let mut value = super::mysql::entry();
    let fields = value.as_object_mut().unwrap();
    fields.remove("mysql");
    value["id"] = json!("maria_geometry");
    value["engine"] = json!("mariadb");
    value["serverMajor"] = json!(10);
    value["mariadb"] = json!({
        "serverVersion":"10.11.11-MariaDB-0ubuntu0.24.04.2",
        "accountHost":"127.0.0.1","serverId":1717,"createdUnix":1770000000,
        "serverUidSha256":"b".repeat(64),"rootSha256":"c".repeat(64),"tableTagSha256":"d".repeat(64)
    });
    value
}
