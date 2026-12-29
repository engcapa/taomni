//! Accept the exact Actions job named by the verified check. Never use
//! a remote details_url as a request destination.
use super::*;
use crate::orchestration::pr_poll::valid_repo;

#[derive(Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(in crate::orchestration::pr_poll::report) struct Source {
    pub(super) run_id: String,
    pub(super) job_id: String,
}

pub(super) fn canonical(s: &str) -> bool {
    s.parse::<u64>().is_ok_and(|n| n > 0 && n.to_string() == s)
}

pub(in crate::orchestration::pr_poll::report) fn descriptor(
    repo: &str,
    row: &Value,
) -> Option<Source> {
    if !valid_repo(repo)
        || row.pointer("/app/slug")? != "github-actions"
        || row["status"] != "completed"
        || !matches!(
            row["conclusion"].as_str(),
            Some("failure" | "timed_out" | "startup_failure")
        )
    {
        return None;
    }
    let path = row["details_url"]
        .as_str()?
        .strip_prefix(&format!("https://github.com/{repo}/actions/runs/"))?;
    let (run, job) = path.split_once("/job/")?;
    if !canonical(run) || !canonical(job) {
        return None;
    }
    Some(Source {
        run_id: run.into(),
        job_id: job.into(),
    })
}

impl Approval {
    pub(super) fn job_matches(&self, proof: &Binding, job: &Value) -> bool {
        let api = format!("https://api.github.com/repos/{}", proof.target.repo_id);
        let check = format!("{api}/check-runs/{}", self.check);
        let expected = url_for_job(&api, &self.source);
        job["status"] == "completed"
            && job["head_sha"] == proof.link.head
            && job["id"].as_u64().map(|n| n.to_string()).as_ref() == Some(&self.source.job_id)
            && job["run_id"].as_u64().map(|n| n.to_string()).as_ref() == Some(&self.source.run_id)
            && job["check_run_url"] == check
            && job["url"] == expected
            && job["conclusion"] == self.conclusion
    }
}

fn url_for_job(api: &str, source: &Source) -> String {
    format!("{api}/actions/jobs/{}", source.job_id)
}

pub(super) fn link(location: &str, secret: Option<&str>) -> Result<reqwest::Url> {
    if location.len() > 8192
        || !location.starts_with("https://")
        || location.contains(['\\', '#', '@'])
        || location.bytes().any(|c| !c.is_ascii_graphic())
        || secret.is_some_and(|s| !s.is_empty() && location.contains(s))
    {
        return Err(unavailable());
    }
    let url = reqwest::Url::parse(location).map_err(|_| unavailable())?;
    let host = url.host_str().ok_or_else(unavailable)?;
    let azure = host
        .strip_suffix(".blob.core.windows.net")
        .is_some_and(|acct| {
            (3..=24).contains(&acct.len())
                && acct
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        });
    if !azure && host != "results-receiver.actions.githubusercontent.com"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
        || url.path().len() < 2
        || !url.query().is_some_and(|v| !v.is_empty())
        || url.fragment().is_some()
        || url.as_str() != location
    {
        return Err(unavailable());
    }
    Ok(url)
}
