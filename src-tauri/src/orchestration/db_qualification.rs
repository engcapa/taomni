//! Restricted read-only database session qualification & live probes (§6.4 / AC-11 / TASK-16 / CR-08).
//!
//! Every supported database engine must prove server-side read-only enforcement, real query
//! cancellation, and fresh-reconnect persistence on the EXACT target identity `(engine,
//! server_version, connector, principal, target_fingerprint)` before freeform read-only queries
//! are unlocked. Without live proof, `freeform_query_allowed` stays `false` and only verified
//! fixed metadata operations are allowed.

use super::contract::{ErrorCode, OrchestrationError};
use super::domain_gates::DatabaseQualification;
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EngineRoPolicy {
    pub engine: &'static str,
    pub server_side_mechanism: &'static str,
    pub requires_dedicated_ro_account: bool,
    pub freeform_default_without_live_proof: bool,
    pub allowed_fixed_ops: &'static [&'static str],
    pub notes: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DbTargetIdentity {
    pub engine: String,
    pub server_version: String,
    pub connector: String,
    pub principal: String,
    pub target_fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LiveQualificationEvidence {
    pub qualification: DatabaseQualification,
    pub connector: String,
    pub principal: String,
    pub target_fingerprint: String,
    pub read_succeeded: bool,
    pub write_rejected: bool,
    pub write_error: String,
    pub before_snapshot: String,
    pub after_snapshot: String,
    pub cancel_verified: bool,
    pub reconnect_verified: bool,
}

impl LiveQualificationEvidence {
    pub fn identity(&self) -> DbTargetIdentity {
        DbTargetIdentity {
            engine: self.qualification.engine.clone(),
            server_version: self.qualification.version.clone(),
            connector: self.connector.clone(),
            principal: self.principal.clone(),
            target_fingerprint: self.target_fingerprint.clone(),
        }
    }
}

pub fn fingerprint_target(engine: &str, endpoint: &str, principal: &str) -> String {
    let mut h = Sha256::new();
    h.update(engine.trim().to_ascii_lowercase().as_bytes());
    h.update(b"|");
    h.update(endpoint.trim().as_bytes());
    h.update(b"|");
    h.update(principal.trim().as_bytes());
    hex::encode(h.finalize())[..24].to_string()
}

pub(super) fn sanitize_url_endpoint(url: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(url) {
        let _ = parsed.set_password(None);
        let _ = parsed.set_username("");
        return parsed.to_string();
    }
    url.to_string()
}

/// Authoritative per-engine read-only policy matrix for all 10 Taomni engines + SQLite (§6.4 / TASK-16).
pub fn engine_ro_policies() -> Vec<EngineRoPolicy> {
    vec![
        EngineRoPolicy {
            engine: "postgres",
            server_side_mechanism: "SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY + ro role",
            requires_dedicated_ro_account: true,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["db.list_tables", "db.describe_table", "db.explain_readonly"],
            notes: "Requires dedicated read-only session + PG server-side read-only transaction.",
        },
        EngineRoPolicy {
            engine: "panweidb",
            server_side_mechanism: "SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY + ro role",
            requires_dedicated_ro_account: true,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["db.list_tables", "db.describe_table"],
            notes: "openGauss/PanWeiDB connector must confirm server-side RO mode per version.",
        },
        EngineRoPolicy {
            engine: "mysql",
            server_side_mechanism: "SET SESSION TRANSACTION READ ONLY + SELECT-only account",
            requires_dedicated_ro_account: true,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["db.list_tables", "db.describe_table", "db.explain_readonly"],
            notes: "Covers MySQL & MariaDB; rejects write with error 1792 / 1142.",
        },
        EngineRoPolicy {
            engine: "oracle",
            server_side_mechanism: "autocommit=false + SET TRANSACTION READ ONLY first + ro user",
            requires_dedicated_ro_account: true,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["db.list_tables", "db.describe_table"],
            notes: "Oracle requires explicit transaction control with autocommit disabled.",
        },
        EngineRoPolicy {
            engine: "sqlserver",
            server_side_mechanism: "db_datareader/DENY-write login or read-only AG replica",
            requires_dedicated_ro_account: true,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["db.list_tables", "db.describe_table"],
            notes: "ApplicationIntent=ReadOnly is a routing hint ONLY, never sole RO proof.",
        },
        EngineRoPolicy {
            engine: "starrocks",
            server_side_mechanism: "SELECT-only RBAC user + session read-only guard",
            requires_dedicated_ro_account: true,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["db.list_tables", "db.describe_table"],
            notes: "Verify MySQL-protocol RBAC write denial on dedicated account.",
        },
        EngineRoPolicy {
            engine: "clickhouse",
            server_side_mechanism: "server profile readonly=1/2 (not client-only flag)",
            requires_dedicated_ro_account: true,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["db.list_tables", "db.describe_table"],
            notes: "Must prove server profile rejects INSERT/ALTER/SET readonly=0.",
        },
        EngineRoPolicy {
            engine: "presto_trino",
            server_side_mechanism: "START TRANSACTION READ ONLY + read-only catalog user",
            requires_dedicated_ro_account: true,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["db.list_catalogs", "db.list_tables", "db.describe_table"],
            notes: "Per-connector proof required because catalog capabilities differ.",
        },
        EngineRoPolicy {
            engine: "redis",
            server_side_mechanism: "Redis 6+ ACL user (+@read -@write -@admin -@dangerous)",
            requires_dedicated_ro_account: true,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["redis.get", "redis.scan", "redis.info_readonly"],
            notes: "ACL NOPERM must reject SET/DEL/EVAL/FLUSH while allowing GET/SCAN.",
        },
        EngineRoPolicy {
            engine: "hbase",
            server_side_mechanism: "typed get/scan RPC only; HBase shell strictly forbidden",
            requires_dedicated_ro_account: true,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["hbase.list_tables", "hbase.get", "hbase.scan_bounded"],
            notes: "Never expose interactive HBase JRuby shell to agents.",
        },
        EngineRoPolicy {
            engine: "sqlite",
            server_side_mechanism: "SQLITE_OPEN_READ_ONLY + PRAGMA query_only = ON",
            requires_dedicated_ro_account: false,
            freeform_default_without_live_proof: false,
            allowed_fixed_ops: &["db.list_tables", "db.describe_table"],
            notes: "OS/SQLite read-only connection handle rejects all DDL/DML writes.",
        },
    ]
}

pub fn lookup_engine_policy(engine: &str) -> Option<EngineRoPolicy> {
    let key = engine.trim().to_ascii_lowercase();
    engine_ro_policies().into_iter().find(|p| p.engine == key)
}

/// Gate an incoming database operation against live qualification bound to the EXACT target
/// identity `(engine, server_version, connector, principal, target_fingerprint)` plus verified
/// cancellation & reconnect proof (CR-08 / §6.4).
pub fn authorize_db_operation(
    engine: &str,
    operation: &str,
    target: Option<&DbTargetIdentity>,
    evidence: Option<&LiveQualificationEvidence>,
) -> Result<(), OrchestrationError> {
    let policy = lookup_engine_policy(engine).ok_or_else(|| {
        OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.unsupportedDbEngine",
        )
    })?;
    if engine.eq_ignore_ascii_case("hbase")
        && (operation.contains("shell") || operation == "db.freeform_query")
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.hbaseShellForbidden",
        ));
    }
    if operation == "db.freeform_query" {
        let Some(ev) = evidence else {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.dbQualificationRequired",
            ));
        };
        let Some(t) = target else {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.dbTargetIdentityRequired",
            ));
        };
        if !ev.qualification.engine.eq_ignore_ascii_case(engine)
            || !t.engine.eq_ignore_ascii_case(engine)
            || ev.qualification.version != t.server_version
            || ev.connector != t.connector
            || ev.principal != t.principal
            || ev.target_fingerprint != t.target_fingerprint
        {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.dbQualificationTargetMismatch",
            ));
        }
        if !ev.qualification.freeform_query_allowed
            || !ev.read_succeeded
            || !ev.write_rejected
            || !ev.cancel_verified
            || !ev.reconnect_verified
        {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.dbFreeformLocked",
            ));
        }
        return Ok(());
    }
    if policy.allowed_fixed_ops.contains(&operation) {
        return Ok(());
    }
    Err(OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.dbOpNotAllowlisted",
    ))
}

impl OrchestrationStore {
    pub fn record_db_qualification(
        &mut self,
        ev: &LiveQualificationEvidence,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        self.conn
            .execute(
                "INSERT INTO db_qualifications
                 (target_fingerprint, engine, server_version, connector, principal,
                  read_only_proven, write_rejected, cancel_verified, reconnect_verified,
                  freeform_allowed, verified_at_ms)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
                 ON CONFLICT(target_fingerprint) DO UPDATE SET
                   engine = excluded.engine,
                   server_version = excluded.server_version,
                   connector = excluded.connector,
                   principal = excluded.principal,
                   read_only_proven = excluded.read_only_proven,
                   write_rejected = excluded.write_rejected,
                   cancel_verified = excluded.cancel_verified,
                   reconnect_verified = excluded.reconnect_verified,
                   freeform_allowed = excluded.freeform_allowed,
                   verified_at_ms = excluded.verified_at_ms",
                params![
                    ev.target_fingerprint,
                    ev.qualification.engine,
                    ev.qualification.version,
                    ev.connector,
                    ev.principal,
                    i32::from(ev.qualification.server_side_ro_enforced),
                    i32::from(ev.write_rejected),
                    i32::from(ev.cancel_verified),
                    i32::from(ev.reconnect_verified),
                    i32::from(ev.qualification.freeform_query_allowed),
                    now
                ],
            )
            .map_err(|e| store_err("persist db qualification", e))?;
        Ok(())
    }

    pub fn lookup_db_qualification(
        &self,
        target_fingerprint: &str,
    ) -> Result<Option<LiveQualificationEvidence>, OrchestrationError> {
        self.conn
            .query_row(
                "SELECT engine, server_version, connector, principal,
                        read_only_proven, write_rejected, cancel_verified, reconnect_verified,
                        freeform_allowed
                 FROM db_qualifications WHERE target_fingerprint = ?1",
                [target_fingerprint],
                |r| {
                    let engine: String = r.get(0)?;
                    let version: String = r.get(1)?;
                    let connector: String = r.get(2)?;
                    let principal: String = r.get(3)?;
                    let ro_proven = r.get::<_, i32>(4)? != 0;
                    let write_rejected = r.get::<_, i32>(5)? != 0;
                    let cancel_verified = r.get::<_, i32>(6)? != 0;
                    let reconnect_verified = r.get::<_, i32>(7)? != 0;
                    let freeform_allowed = r.get::<_, i32>(8)? != 0;
                    let mut qual = DatabaseQualification::evaluate(
                        engine,
                        version,
                        ro_proven,
                        write_rejected,
                        cancel_verified && reconnect_verified,
                    );
                    qual.freeform_query_allowed = freeform_allowed
                        && ro_proven
                        && write_rejected
                        && cancel_verified
                        && reconnect_verified;
                    Ok(LiveQualificationEvidence {
                        qualification: qual,
                        connector,
                        principal,
                        target_fingerprint: target_fingerprint.to_string(),
                        read_succeeded: ro_proven,
                        write_rejected,
                        write_error: String::new(),
                        before_snapshot: String::new(),
                        after_snapshot: String::new(),
                        cancel_verified,
                        reconnect_verified,
                    })
                },
            )
            .optional()
            .map_err(|e| store_err("lookup db qualification", e))
    }
}

pub use super::db_qualification_probes::*;

#[cfg(test)]
#[path = "db_qualification_tests.rs"]
mod tests;
