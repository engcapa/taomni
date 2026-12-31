//! A comparison does not create indexes or inherit authority from the
//! anchor. Reconstruct every original grant and projection in one snapshot.
use super::*;
use sha2::{Digest, Sha256};

mod sources;
pub(super) use sources::SourcePlan;
pub(in crate::orchestration::history_index) use sources::{Projection, SourceSelection};

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::history_index) struct Run {
    run_id: String,
    created_at_ms: i64,
    state: String,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Snapshot {
    source: Source,
    index_ref: String,
    revision: i64,
    state: String,
    indexed: i64,
    excluded: i64,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::orchestration::history_index) struct Member {
    run: Run,
    index: Snapshot,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::history_index) struct Selection {
    project_id: String,
    source: Source,
    runs: Vec<Run>,
}

pub(super) struct Scope {
    pub(super) members: Vec<Member>,
    selection: Selection,
    grants: Vec<[i64; 3]>,
    query: [u8; 32],
}

fn digest(review: &str, query: &str) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"taomni.history.comparison.v1\0")
        .chain_update(review.as_bytes())
        .chain_update(query.as_bytes())
        .finalize()
        .into()
}

fn live(s: &OrchestrationStore, run: &Run, anchor: &str, project: &str) -> Result<()> {
    if !terms::generated(&run.run_id, "run-")
        || !(0..=9_007_199_254_740_991).contains(&run.created_at_ms)
        || !matches!(run.state.as_str(), "active" | "settled")
    {
        return Err(denied());
    }
    // A pinned checkout and an unpinned project cannot stand in for one
    // another. Compare roots in SQLite without retaining a private path.
    if !s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM runs r JOIN runs a ON a.id=?1
         WHERE r.id=?2 AND r.project_id=?3 AND r.coordinator_principal='desktop-human'
           AND r.created_at=?4 AND r.state=?5 AND r.pinned_repo_root IS a.pinned_repo_root
           AND (r.pinned_repo_root IS NULL OR length(r.pinned_repo_root)>0))",
            params![anchor, run.run_id, project, run.created_at_ms, run.state],
            |r| r.get::<_, bool>(0),
        )
        .map_err(|_| unavailable())?
    {
        return Err(denied());
    }
    Ok(())
}

fn authorized(s: &OrchestrationStore, row: &Index) -> Result<[i64; 3]> {
    let b = &row.binding;
    let total = row.indexed.checked_add(row.excluded).ok_or_else(changed)?;
    if !valid_uuid(&b.index_ref)
        || !(2..=257).contains(&b.revision)
        || row.indexed < 0
        || row.excluded < 0
        || !(row.indexed..=65536).contains(&row.terms)
        || !((b.revision - 2) * 32..=(b.revision - 1) * 32).contains(&total)
        || (b.source == Source::Objective && (total != 1 || b.revision != 2))
        || !(row.state == "ready" || (row.state == "limited" && b.revision > 2))
    {
        return Err(changed());
    }
    let documents: i64 = s
        .conn
        .query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM history_documents WHERE index_ref=?1 LIMIT 8193)",
            [&b.index_ref],
            |r| r.get(0),
        )
        .map_err(|_| unavailable())?;
    if documents != row.indexed {
        return Err(changed());
    }
    // Require exactly the original owner approval and the terminal build
    // receipt. A missing, duplicated or superseded grant is not inferred.
    let mut statement = s.conn.prepare(
        "SELECT id, actor='desktop:main' AND policy=?2 AND decision='confirmed' AND result='partial',
                    actor='desktop:main' AND policy=?2 AND decision='built' AND result=?3
           FROM audit_log WHERE operation_id=?1 ORDER BY id LIMIT 3"
    ).map_err(|_| unavailable())?;
    let policy = format!("history.index.{}", b.source.name());
    let proof: Vec<(i64, bool, bool)> = statement
        .query_map(params![b.index_ref, policy, row.state], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .and_then(|rows| rows.collect())
        .map_err(|_| unavailable())?;
    let [(first, true, false), (last, false, true)] = proof.as_slice() else {
        return Err(denied());
    };
    Ok([*first, *last, row.terms])
}

impl Selection {
    fn resolve(
        &self,
        s: &OrchestrationStore,
        caller: &Caller,
        query: Option<&str>,
    ) -> Result<(Vec<Member>, Vec<[i64; 3]>, Vec<Index>)> {
        self.resolve_each(s, caller, query, |_| self.source)
    }

    fn resolve_each(
        &self,
        s: &OrchestrationStore,
        caller: &Caller,
        query: Option<&str>,
        selected_source: impl Fn(usize) -> Source,
    ) -> Result<(Vec<Member>, Vec<[i64; 3]>, Vec<Index>)> {
        let filter = EphemeralSecretFilter::new(caller.epoch, vec![]);
        if !(2..=4).contains(&self.runs.len())
            || self.runs[0].run_id != caller.run_id
            || self
                .runs
                .iter()
                .map(|r| &r.run_id)
                .collect::<BTreeSet<_>>()
                .len()
                != self.runs.len()
            || self.project_id.trim() != self.project_id
            || self.project_id.is_empty()
            || self.project_id.len() > 512
            || self.project_id.chars().any(char::is_control)
            || restricted(&self.project_id, &filter)
        {
            return Err(denied());
        }
        let mut members = Vec::new();
        let mut grants = Vec::new();
        let mut indexes = Vec::new();
        for (ordinal, run) in self.runs.iter().enumerate() {
            let source = selected_source(ordinal);
            live(s, run, &caller.run_id, &self.project_id)?;
            if restricted(&run.run_id, &filter) {
                return Err(denied());
            }
            let row = Index::load(s, &run.run_id, source)?.ok_or_else(changed)?;
            let proof = authorized(s, &row)?;
            if let Some(text) = query {
                row.expression(text, &filter)?;
            }
            let index = Snapshot {
                source,
                index_ref: row.binding.index_ref.clone(),
                revision: row.binding.revision,
                state: row.state.clone(),
                indexed: row.indexed,
                excluded: row.excluded,
            };
            members.push(Member {
                run: run.clone(),
                index,
            });
            grants.push(proof);
            indexes.push(row);
        }
        Ok((members, grants, indexes))
    }
}

impl Scope {
    pub(super) fn preview(
        s: &OrchestrationStore,
        ticket: &Ticket,
        selection: &Selection,
        query: &str,
    ) -> Result<Self> {
        let (members, grants, _) = selection.resolve(s, &ticket.caller, Some(query))?;
        watch::install(s)?;
        for (ordinal, member) in members.iter().enumerate() {
            watch::add(
                s,
                ordinal as i64,
                &member.run.run_id,
                &member.index.index_ref,
            )?;
        }
        Ok(Self {
            selection: selection.clone(),
            members,
            grants,
            query: digest(&ticket.review, query),
        })
    }

    pub(super) fn validate(
        &self,
        s: &OrchestrationStore,
        ticket: &Ticket,
        expected: &[Member],
    ) -> Result<Vec<Index>> {
        if self.members != expected {
            return Err(changed());
        }
        let (members, grants, indexes) = self.selection.resolve(s, &ticket.caller, None)?;
        if self.members != members || self.grants != grants {
            return Err(changed());
        }
        for (ordinal, member) in members.iter().enumerate() {
            watch::require(
                s,
                ordinal as i64,
                &member.run.run_id,
                &member.index.index_ref,
            )?;
        }
        Ok(indexes)
    }

    fn check_grant(&self, s: &OrchestrationStore, ticket: &Ticket) -> Result<()> {
        let valid: bool = s.conn.query_row(
            "SELECT COUNT(*)=1 AND COUNT(*) FILTER (
                WHERE actor='desktop:main' AND policy=?2 AND decision='confirmed' AND result='comparison'
             )=1 FROM (SELECT actor,policy,decision,result FROM audit_log WHERE operation_id=?1 LIMIT 2)",
            params![ticket.review, format!("history.compare.{}", self.selection.source.name())],
            |r| r.get(0)
        ).map_err(|_| unavailable())?;
        if !valid {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn check(
        &self,
        s: &OrchestrationStore,
        ticket: &Ticket,
        expected: &[Member],
    ) -> Result<()> {
        self.validate(s, ticket, expected)?;
        self.check_grant(s, ticket)
    }

    pub(super) fn search(
        &self,
        s: &OrchestrationStore,
        ticket: &Ticket,
        expected: &[Member],
        query: &str,
    ) -> Result<Value> {
        if query.len() > 256 || digest(&ticket.review, query) != self.query {
            return Err(changed());
        }
        self.validate(s, ticket, expected)?;
        // Store the fact that the owner authorized this comparison, never
        // the expression, hits or scope. This is not a delivery receipt.
        let n = s
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main',?2,'confirmed','comparison',?3)",
                params![
                    ticket.review,
                    format!("history.compare.{}", self.selection.source.name()),
                    now_ms()
                ],
            )
            .map_err(|_| unavailable())?;
        if n != 1 {
            return Err(unavailable());
        }
        // The audit write may itself trigger invalidation. Re-read after
        // the last write. Never release a subset of the approved sources.
        watch::bind(s, &ticket.review, self.members.len())?;
        self.check_grant(s, ticket)?;
        let indexes = self.validate(s, ticket, expected)?;
        let filter = EphemeralSecretFilter::new(ticket.caller.epoch, vec![]);
        let mut results = Vec::new();
        for (row, member) in indexes.iter().zip(&self.members) {
            let run = &member.run.run_id;
            let hits = row.verified_query(s, run, query, &filter)?;
            results.push(json!({"runId":run,"hits":hits}));
        }
        Ok(Value::Array(results))
    }
}
