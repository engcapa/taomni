//! Exact human-selected fields and engine-specific worker receipt categories.
//! A column failure for one engine cannot be relabelled as a different read.
use super::{
    Deserialize, Evidence, Facts, HandoffItem, Result, SensitivityLabel, Serialize, changed,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Field {
    Operation,
    DurationBucket,
    ErrorCategory,
    TaskState,
    ReadIssue,
    MysqlReadIssue,
    MariadbReadIssue,
}

impl Field {
    pub(super) fn diagnostic(&self) -> bool {
        matches!(
            self,
            Self::ReadIssue | Self::MysqlReadIssue | Self::MariadbReadIssue
        )
    }
}

impl Facts {
    pub(super) fn item(&self, field: Field, diagnostic: Option<&Evidence>) -> Result<HandoffItem> {
        let (name, content) = match field {
            Field::Operation => ("operation", self.operation()),
            Field::DurationBucket => (
                "durationBucket",
                match self.elapsed {
                    0..=59_999 => "underMinute",
                    60_000..=599_999 => "oneToTenMinutes",
                    600_000..=3_599_999 => "tenToSixtyMinutes",
                    _ => "hourOrLonger",
                },
            ),
            Field::ErrorCategory => (
                "errorCategory",
                match self.failure.as_deref() {
                    None => "noneRecorded",
                    Some("EFFECT_UNKNOWN" | "EXIT_UNVERIFIED" | "WORKER_LOST") => "uncertain",
                    Some("TIMEOUT" | "WORKER_TIMEOUT" | "DEADLINE_EXCEEDED") => "timeout",
                    Some("POLICY_DENIED" | "PERMISSION_DENIED" | "CAPABILITY_DENIED") => "denied",
                    Some("BUDGET_EXCEEDED" | "RATE_LIMITED") => "limit",
                    Some(_) => "unclassified",
                },
            ),
            Field::TaskState => ("taskState", self.state.as_str()),
            Field::ReadIssue | Field::MysqlReadIssue | Field::MariadbReadIssue => {
                let code = diagnostic.ok_or_else(changed)?.code;
                let (name, action) = match (field, code) {
                    (Field::ReadIssue, "postgresRoute" | "postgresPermissions") => {
                        ("readIssue", "db.postgres.describe")
                    }
                    (Field::MysqlReadIssue, "mysqlRoute" | "mysqlPermissions") => {
                        ("mysqlReadIssue", "db.mysql.describe")
                    }
                    (Field::MariadbReadIssue, "mariadbRoute" | "mariadbPermissions") => {
                        ("mariadbReadIssue", "db.mariadb.describe")
                    }
                    _ => return Err(changed()),
                };
                if self.scope.len() != 2
                    || !self.scope.iter().any(|s| s == "worktree:read")
                    || !self.scope.iter().any(|s| s == action)
                {
                    return Err(changed());
                }
                (name, code)
            }
        };
        Ok(HandoffItem {
            item_id: name.into(),
            kind: if field.diagnostic() {
                "read_receipt"
            } else {
                "task_fact"
            }
            .into(),
            label: SensitivityLabel::Internal,
            content: content.into(),
            priority: 1,
        })
    }

    fn operation(&self) -> &'static str {
        let mut kinds = BTreeSet::new();
        for scope in &self.scope {
            match scope.as_str() {
                "worktree:read" => continue,
                "worktree:write" => kinds.insert("workspaceChange"),
                "model.request" => kinds.insert("modelRequest"),
                _ => kinds.insert(match scope.split_once('.').map(|(prefix, _)| prefix) {
                    Some("db" | "redis" | "hbase") => "database",
                    Some("storage" | "sftp" | "fs") => "files",
                    Some("git") => "revisionControl",
                    Some("terminal" | "tunnel" | "ssh") => "connection",
                    _ => "other",
                }),
            };
        }
        match kinds.len() {
            0 if self.scope.iter().any(|s| s == "worktree:read") => "workspaceRead",
            1 => kinds.into_iter().next().unwrap_or("other"),
            _ => "other",
        }
    }
}
