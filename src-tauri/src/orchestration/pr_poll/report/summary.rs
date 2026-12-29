use super::manual::job_tail::{Source, descriptor};
use super::{BTreeSet, Failure, Value, oid};
use serde::Serialize;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::orchestration::pr_poll) struct Totals {
    passed: usize,
    attention: usize,
    pending: usize,
    other: usize,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::orchestration::pr_poll) struct Reviews {
    approved: usize,
    changes_requested: usize,
    commented: usize,
    dismissed: usize,
    other: usize,
    previous: usize,
    unlinked: usize,
}

#[derive(Serialize)]
pub(in crate::orchestration::pr_poll) struct Check {
    id: String,
    state: &'static str,
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    job: Option<Source>,
}

pub(in crate::orchestration::pr_poll) struct Summary {
    pub(in crate::orchestration::pr_poll) feedback: Option<super::Feedback>,
    pub(super) hash: String,
    pub(super) totals: Totals,
    pub(super) reviews: Reviews,
    pub(super) checks: Vec<Check>,
    pub(super) excluded: usize,
    pub(super) issue: usize,
    pub(super) inline: usize,
}

// Treat a check label as untrusted plain text. Link targets, step output,
// annotations and reviewer-controlled text are never projected. Omit
// unexpected labels while retaining the numeric identifier and outcome.
fn label(row: &Value, secret: Option<&str>) -> Option<String> {
    let s = row["name"].as_str()?;
    let bytes = s.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 96
        || s.trim() != s
        || !bytes[0].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b" ._()-".contains(b))
        || secret.is_some_and(|key| !key.is_empty() && s.contains(key))
        || s.split([' ', '(', ')']).any(|v| v.len() > 32)
        || [
            "ghp_",
            "github_pat_",
            "bearer ",
            "ghs_",
            "ghu_",
            "ghr_",
            "gho_",
            "sk-",
        ]
        .iter()
        .any(|part| s.to_ascii_lowercase().contains(part))
    {
        return None;
    }
    Some(s.to_owned())
}

fn state(row: &Value, totals: &mut Totals) -> &'static str {
    match (row["status"].as_str(), row["conclusion"].as_str()) {
        (Some("completed"), Some("success")) => {
            totals.passed += 1;
            "success"
        }
        (
            Some("completed"),
            Some(
                v @ ("failure" | "cancelled" | "timed_out" | "action_required" | "startup_failure"
                | "stale"),
            ),
        ) => {
            totals.attention += 1;
            match v {
                "cancelled" => "cancelled",
                "timed_out" => "timedOut",
                "action_required" => "actionRequired",
                "startup_failure" => "startupFailure",
                "stale" => "stale",
                _ => "failure",
            }
        }
        (Some("queued" | "requested" | "waiting" | "pending" | "in_progress"), None)
            if row["conclusion"].is_null() =>
        {
            totals.pending += 1;
            if row["status"] == "in_progress" {
                "running"
            } else {
                "waiting"
            }
        }
        (Some("completed"), Some(v @ ("neutral" | "skipped"))) => {
            totals.other += 1;
            if v == "neutral" { "neutral" } else { "skipped" }
        }
        _ => {
            totals.other += 1;
            "unknown"
        }
    }
}

impl Summary {
    pub(in crate::orchestration::pr_poll) fn bind_jobs(&mut self, repo: &str, rows: &[Value]) {
        let links = rows
            .iter()
            .filter_map(|row| Some((row["id"].as_u64()?.to_string(), descriptor(repo, row)?)))
            .collect::<std::collections::BTreeMap<_, _>>();
        for row in &mut self.checks {
            row.job = links.get(&row.id).cloned();
        }
    }

    pub(super) fn job(&self, check: &str) -> Option<(Source, &'static str)> {
        let row = self.checks.iter().find(|v| v.id == check)?;
        let conclusion = match row.state {
            "failure" => "failure",
            "timedOut" => "timed_out",
            "startupFailure" => "startup_failure",
            _ => return None,
        };
        Some((row.job.clone()?, conclusion))
    }

    pub(in crate::orchestration::pr_poll) fn project(
        head: &str,
        hash: String,
        checks: &[Value],
        reviews: &[Value],
        issue: usize,
        inline: usize,
        secret: Option<&str>,
    ) -> std::result::Result<Self, Failure> {
        if !oid(head)
            || [checks.len(), reviews.len(), issue, inline]
                .iter()
                .any(|n| *n > 1000)
        {
            return Err(Failure::Read);
        }
        let mut result = Self {
            feedback: None,
            hash,
            excluded: 0,
            totals: Totals::default(),
            reviews: Reviews::default(),
            checks: Vec::with_capacity(checks.len()),
            issue,
            inline,
        };
        let mut ids = BTreeSet::new();
        for row in checks {
            let id = row["id"]
                .as_u64()
                .filter(|id| *id > 0 && ids.insert(*id))
                .ok_or(Failure::Read)?;
            let reported = row["head_sha"]
                .as_str()
                .filter(|s| oid(s))
                .ok_or(Failure::Read)?;
            if reported != head {
                result.excluded += 1;
                continue;
            }
            result.checks.push(Check {
                id: id.to_string(),
                state: state(row, &mut result.totals),
                name: label(row, secret),
                job: None,
            });
        }
        result
            .checks
            .sort_by(|a, b| a.id.len().cmp(&b.id.len()).then_with(|| a.id.cmp(&b.id)));
        ids.clear();
        let rs = &mut result.reviews;
        for row in reviews {
            row["id"]
                .as_u64()
                .filter(|id| *id > 0 && ids.insert(*id))
                .ok_or(Failure::Read)?;
            let Some(commit) = row["commit_id"].as_str().filter(|s| oid(s)) else {
                rs.unlinked += 1;
                continue;
            };
            if commit != head {
                rs.previous += 1;
                continue;
            }
            match row["state"].as_str() {
                Some("APPROVED") => rs.approved += 1,
                Some("CHANGES_REQUESTED") => rs.changes_requested += 1,
                Some("COMMENTED") => rs.commented += 1,
                Some("DISMISSED") => rs.dismissed += 1,
                _ => rs.other += 1,
            }
        }
        Ok(result)
    }
}

// The API advertises its own total for check runs. Treat a changing count
// or repeated page as an incomplete sweep, even if the head stayed fixed.
#[derive(Default)]
pub(in crate::orchestration::pr_poll) struct Pages {
    total: Option<usize>,
    seen: usize,
    ids: BTreeSet<u64>,
}

impl Pages {
    pub(in crate::orchestration::pr_poll) fn accept(
        &mut self,
        data: &Value,
    ) -> std::result::Result<bool, Failure> {
        let total = data["total_count"]
            .as_u64()
            .filter(|n| *n <= 1000)
            .ok_or(Failure::Read)? as usize;
        let rows = data["check_runs"].as_array().ok_or(Failure::Read)?;
        if self.total.is_some_and(|n| n != total)
            || rows.len() > 100
            || self.seen + rows.len() > total
            || (rows.len() < 100 && self.seen + rows.len() != total)
        {
            return Err(Failure::Read);
        }
        for row in rows {
            if let Some(id) = row.get("id")
                && !id.as_u64().is_some_and(|v| v > 0 && self.ids.insert(v))
            {
                return Err(Failure::Read);
            }
        }
        self.seen += rows.len();
        self.total = Some(total);
        Ok(self.seen == total)
    }
}
