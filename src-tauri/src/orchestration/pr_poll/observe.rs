//! Read every endpoint for the same PR head before updating either
//! the automatic cursor or the owner-only local summary.
use super::*;
impl Api<'_> {
    pub(super) async fn observe(
        &self,
        watch: &Watch,
        mut snap: PrPollSnapshot,
    ) -> Result<(PrPollSnapshot, Baseline), Failure> {
        if !valid_repo(&watch.repo) || watch.number <= 0 {
            return Err(Failure::Read);
        }
        let root = format!("/repos/{}", watch.repo);
        let pr = format!("{root}/pulls/{}", watch.number);
        // A PR ETag does not cover checks and reviews. Read all three at the scheduled deadline.
        let body = self.get(&pr).await?;
        let head = body
            .pointer("/head/sha")
            .and_then(Value::as_str)
            .filter(|v| {
                if self.base == API || report::oid(&watch.head) {
                    report::oid(v)
                } else {
                    segment(v)
                }
            })
            .ok_or(Failure::Read)?;
        snap.head_oid = head.to_string();
        snap.check_event_head_oid = head.to_string();
        if body["state"] == "closed" || body["merged"] == true {
            snap.merged_or_closed = Some(
                if body["merged"] == true {
                    "merged"
                } else {
                    "closed"
                }
                .into(),
            );
            return Ok((snap, Baseline::default()));
        }
        if body["state"] != "open" {
            return Err(Failure::Read);
        }
        let runs = self
            .pages(&format!("{root}/commits/{head}/check-runs"), true)
            .await?;
        let reviews = self.pages(&format!("{pr}/reviews"), false).await?;
        let issue = self
            .pages(&format!("{root}/issues/{}/comments", watch.number), false)
            .await?;
        let inline = self.pages(&format!("{pr}/comments"), false).await?;
        // Check all secondary observations against a final authoritative head.
        // A mid-poll head transition fences old plans immediately, without
        // claiming that partial check/comment pages belong to the new head.
        let final_body = self.get(&pr).await?;
        let final_head = final_body
            .pointer("/head/sha")
            .and_then(Value::as_str)
            .filter(|v| {
                if self.base == API || report::oid(&watch.head) {
                    report::oid(v)
                } else {
                    segment(v)
                }
            })
            .ok_or(Failure::Read)?;
        if final_body["state"] == "closed" || final_body["merged"] == true {
            snap.head_oid = final_head.to_string();
            snap.merged_or_closed = Some(
                if final_body["merged"] == true {
                    "merged"
                } else {
                    "closed"
                }
                .into(),
            );
            return Ok((snap, Baseline::default()));
        }
        if final_body["state"] != "open" {
            return Err(Failure::Read);
        }
        if final_head != head {
            return Err(Failure::HeadMoved(final_head.to_string()));
        }
        let mut states = Vec::new();
        let mut failed = false;
        for row in &runs {
            if row["head_sha"] != head {
                continue;
            }
            let status = row["status"].as_str().ok_or(Failure::Read)?;
            let conclusion = row["conclusion"].as_str().unwrap_or("");
            snap.checks_pending |= status != "completed";
            failed |= matches!(
                conclusion,
                "failure" | "timed_out" | "action_required" | "cancelled"
            );
            states
                .push(serde_json::json!([row["id"], row["name"], status, conclusion]).to_string());
        }
        states.sort();
        let hash = hex::encode(Sha256::digest(states.join("\n").as_bytes()));
        let snapshot = if report::oid(head) {
            let mut summary = report::Summary::project(
                head,
                hash.clone(),
                &runs,
                &reviews,
                issue.len(),
                inline.len(),
                self.token,
            )?;
            if self.manual {
                summary.bind_jobs(&watch.repo, &runs);
            }
            if self.feedback {
                summary.feedback = Some(report::Feedback::capture(
                    head, self.token, &reviews, &issue, &inline,
                )?);
            }
            Some(summary)
        } else {
            None
        };
        let before = &watch.baseline;
        snap.checks_changed = before.checks.as_ref().map_or(failed, |v| v != &hash);
        let dirty = final_body["mergeable_state"]
            .as_str()
            .filter(|s| *s != "unknown")
            .map(|s| s == "dirty")
            .or(before.dirty);
        snap.conflict_changed = dirty.unwrap_or(false) != before.dirty.unwrap_or(false);
        // Only use an explicit queue field when the API exposes it.
        let queued = final_body
            .get("merge_queue_entry")
            .map(|v| !v.is_null())
            .or(before.queued);
        snap.merge_queue_changed = queued.unwrap_or(false) != before.queued.unwrap_or(false);
        let mut cursor = CommentCursor::decode(watch.cursor.as_deref())?;
        snap.new_comments = advance_comments(reviews, &mut cursor.review)?
            + advance_comments(issue, &mut cursor.issue)?
            + advance_comments(inline, &mut cursor.inline)?;
        if snap.new_comments > 0 {
            snap.review_cursor = Some(cursor.encode());
        }
        Ok((
            snap,
            Baseline {
                snapshot,
                checks: Some(hash),
                dirty,
                queued,
            },
        ))
    }
}
