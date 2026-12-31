//! The original owner selects distinct sources in different runs of the
//! same project. A grant for one row never authorizes any other row.
use super::*;

mod audit;
mod release;
pub(in crate::orchestration::history_index) use release::Projection;
use release::Proof;
const LIMIT: usize = 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chosen {
    run: Run,
    source: Source,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration::history_index) struct SourceSelection {
    project_id: String,
    anchor: Snapshot,
    entries: Vec<Chosen>,
}

struct Approval {
    challenge: String,
    at: OnceLock<i64>,
}

pub(in crate::orchestration::history_index::cross) struct SourcePlan {
    selection: Selection,
    members: Vec<Member>,
    grants: Vec<[i64; 3]>,
    approvals: Vec<Approval>,
    query: [u8; 32],
    publication: OnceLock<Proof>,
}

fn linked(id: &str, prefix: &str) -> bool {
    terms::generated(id, prefix)
        && matches!(id.as_bytes()[prefix.len() + 16], b'8' | b'9' | b'a' | b'b')
}

fn fingerprint(review: &str, query: &str) -> Result<[u8; 32]> {
    if query.is_empty()
        || query.len() > 256
        || query.trim() != query
        || !query
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '))
    {
        return Err(invalid());
    }
    Ok(Sha256::new()
        .chain_update(b"taomni.history.sources.v1\0")
        .chain_update(review.as_bytes())
        .chain_update(query.as_bytes())
        .finalize()
        .into())
}

impl SourcePlan {
    fn preview(
        s: &OrchestrationStore,
        ticket: &Ticket,
        input: &SourceSelection,
        query: &str,
    ) -> Result<Self> {
        let fingerprint = fingerprint(&ticket.review, query)?;
        if !(2..=4).contains(&input.entries.len())
            || input
                .entries
                .iter()
                .map(|e| e.source)
                .collect::<BTreeSet<_>>()
                .len()
                != input.entries.len()
            || input
                .entries
                .iter()
                .any(|e| !linked(&e.run.run_id, "run-") || e.run.created_at_ms <= 0)
            || input.anchor.source != input.entries[0].source
        {
            return Err(denied());
        }
        // Keep the existing anchor, same project, pinned root, original
        // principal, run state, build and FTS authorization checks.
        let selection = Selection {
            project_id: input.project_id.clone(),
            source: input.anchor.source,
            runs: input.entries.iter().map(|e| e.run.clone()).collect(),
        };
        let (members, grants, _) =
            selection.resolve_each(s, &ticket.caller, Some(query), |i| input.entries[i].source)?;
        if members[0].index != input.anchor {
            return Err(changed());
        }
        watch::install(s)?;
        for (n, member) in members.iter().enumerate() {
            audit::original(s, member, grants[n], ticket.created_ms)?;
            watch::add(s, n as i64, &member.run.run_id, &member.index.index_ref)?;
        }
        Ok(Self {
            selection,
            approvals: members
                .iter()
                .map(|_| Approval {
                    challenge: Uuid::new_v4().to_string(),
                    at: OnceLock::new(),
                })
                .collect(),
            members,
            grants,
            query: fingerprint,
            publication: OnceLock::new(),
        })
    }

    fn validate(
        &self,
        s: &OrchestrationStore,
        ticket: &Ticket,
        expected: &[Member],
    ) -> Result<Vec<Index>> {
        if self.members != expected {
            return Err(changed());
        }
        let (members, grants, rows) =
            self.selection
                .resolve_each(s, &ticket.caller, None, |i| self.members[i].index.source)?;
        if members != self.members || self.grants != grants {
            return Err(changed());
        }
        for (n, member) in members.iter().enumerate() {
            audit::original(s, member, grants[n], ticket.created_ms)?;
            watch::require(s, n as i64, &member.run.run_id, &member.index.index_ref)?;
        }
        Ok(rows)
    }

    fn next(&self) -> Option<(usize, &Approval)> {
        self.approvals
            .iter()
            .enumerate()
            .find(|(_, a)| a.at.get().is_none())
    }

    pub(in crate::orchestration::history_index::cross) fn awaits(&self, key: &str) -> bool {
        self.next().is_some_and(|(_, a)| a.challenge == key)
    }

    pub(in crate::orchestration::history_index::cross) fn released(&self) -> bool {
        self.publication.get().is_some()
    }

    fn approve(
        &self,
        s: &OrchestrationStore,
        ticket: &Ticket,
        members: &[Member],
        target: &Member,
        challenge: &str,
        query: &str,
    ) -> Result<Value> {
        let (index, current) = self.next().ok_or_else(changed)?;
        if current.challenge != challenge
            || self.members[index] != *target
            || fingerprint(&ticket.review, query)? != self.query
        {
            return Err(changed());
        }
        self.validate(s, ticket, members)?;
        let now = now_ms();
        if !ticket.live()
            || !(ticket.created_ms..ticket.expires()).contains(&now)
            || self.approvals[..index]
                .iter()
                .any(|a| a.at.get().is_none_or(|previous| *previous > now))
        {
            return Err(changed());
        }
        current.at.set(now).map_err(|_| changed())?;
        if self.next().is_some() {
            // No MATCH query, persistent grant, or partial output until the
            // last explicit approval of this exact ordered selection.
            return Ok(Value::Null);
        }
        self.record(s, ticket)?;
        let indexes = self.validate(s, ticket, members)?;
        let (proof, results) = Proof::issue(s, ticket, members, &indexes, query)?;
        self.publication.set(proof).map_err(|_| changed())?;
        Ok(results)
    }
}

impl Ticket {
    pub(in crate::orchestration::history_index::cross) fn apply_sources(
        &self,
        s: &OrchestrationStore,
        action: &Action,
    ) -> Result<Value> {
        let plan = || self.sources.get().ok_or_else(changed);
        let results = match action {
            Action::PreviewSources { selection, query } => {
                let source = SourcePlan::preview(s, self, selection, query)?;
                self.sources.set(source).map_err(|_| changed())?;
                Value::Null
            }
            Action::ApproveSource {
                members,
                target,
                challenge,
                query,
                confirmed: true,
                ..
            } => plan()?.approve(s, self, members, target, challenge, query)?,
            Action::CheckSources {
                members,
                projection,
                ..
            } => {
                let rows = plan()?.validate(s, self, members)?;
                plan()?.check_record(s, self)?;
                plan()?
                    .publication
                    .get()
                    .ok_or_else(changed)?
                    .recheck(s, self, members, &rows, projection)?;
                Value::Null
            }
            _ => return Err(denied()),
        };
        let plan = plan()?;
        let next = plan.next();
        Ok(json!({
            "generation": self.caller.generation, "runId": self.caller.run_id,
            "context": self.caller.context, "review": self.review, "expiresAtMs": self.expires(),
            "members": plan.members, "limit": LIMIT, "results":results,
            "approvedCount": next.map_or(plan.members.len(), |(n, _)| n),
            "challenge":next.map(|(_, approval)| &approval.challenge),
        }))
    }
}
