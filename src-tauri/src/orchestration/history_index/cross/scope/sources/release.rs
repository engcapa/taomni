//! Each authorized index is searched once. Rotate the global limit across
//! nonempty sources in the approved order. A later check can validate only
//! the original projection, and can never return or request more hits.
use super::*;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::history_index) struct Projection {
    run_id: String,
    hits: Hits,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Hits {
    index_ref: String,
    revision: i64,
    source: Source,
    entities: Vec<String>,
    more: bool,
}

pub(super) struct Proof {
    digest: [u8; 32],
    // One already verified reference per truncated source. This value
    // never goes to the renderer, disk, a provider or an audit event.
    overflow: Vec<Option<String>>,
}

fn slots(groups: &[Vec<String>]) -> Vec<usize> {
    let mut used = vec![0; groups.len()];
    let mut left = LIMIT;
    while left != 0 {
        let before = left;
        for (held, refs) in used.iter_mut().zip(groups) {
            if left > 0 && *held < refs.len() {
                *held += 1;
                left -= 1;
            }
        }
        if before == left {
            break;
        }
    }
    used
}

fn digest(ticket: &Ticket, rows: &[Projection]) -> Result<[u8; 32]> {
    let canonical = serde_json::to_vec(rows).map_err(|_| unavailable())?;
    if canonical.len() > 8192 {
        return Err(changed());
    }
    Ok(Sha256::new()
        .chain_update(b"taomni.history.source-release.v1\0")
        .chain_update(ticket.review.as_bytes())
        .chain_update(canonical)
        .finalize()
        .into())
}

impl Proof {
    pub(super) fn issue(
        s: &OrchestrationStore,
        ticket: &Ticket,
        members: &[Member],
        rows: &[Index],
        query: &str,
    ) -> Result<(Self, Value)> {
        let filter = EphemeralSecretFilter::new(ticket.caller.epoch, vec![]);
        let mut groups = Vec::new();
        for (member, row) in members.iter().zip(rows) {
            let refs = row.verified_references(s, &member.run.run_id, query, &filter)?;
            for id in &refs {
                let valid = match row.binding.source {
                    Source::Objective => id == &member.run.run_id,
                    Source::Tasks => linked(id, "task-"),
                    Source::Sessions => linked(id, "sess-disp-"),
                    // Exact positive decimal round trip is required by
                    // the common FTS projection before it reaches here.
                    Source::Events => true,
                };
                if !valid {
                    return Err(changed());
                }
            }
            groups.push(refs);
        }
        let counts = slots(&groups);
        let mut overflow = Vec::new();
        let mut projection = Vec::new();
        for ((member, mut ids), keep) in members.iter().zip(groups).zip(counts) {
            let index = &member.index;
            let first_hidden = ids.get(keep).cloned();
            ids.truncate(keep);
            projection.push(Projection {
                run_id: member.run.run_id.clone(),
                hits: Hits {
                    index_ref: index.index_ref.clone(),
                    revision: index.revision,
                    source: index.source,
                    entities: ids,
                    more: first_hidden.is_some(),
                },
            });
            overflow.push(first_hidden);
        }
        if projection.len() != members.len() {
            return Err(changed());
        }
        let proof = Self {
            digest: digest(ticket, &projection)?,
            overflow,
        };
        Ok((
            proof,
            serde_json::to_value(&projection).map_err(|_| unavailable())?,
        ))
    }

    pub(super) fn recheck(
        &self,
        s: &OrchestrationStore,
        ticket: &Ticket,
        members: &[Member],
        rows: &[Index],
        projection: &[Projection],
    ) -> Result<()> {
        if projection.len() != members.len()
            || rows.len() != members.len()
            || self.overflow.len() != members.len()
            || projection.iter().zip(members).any(|(p, m)| {
                p.run_id != m.run.run_id
                    || p.hits.index_ref != m.index.index_ref
                    || p.hits.revision != m.index.revision
                    || p.hits.source != m.index.source
                    || p.hits.entities.len() > LIMIT
                    || p.hits.entities.iter().any(|id| !terms::eligible_id(id))
            })
            || digest(ticket, projection)? != self.digest
        {
            return Err(changed());
        }
        let filter = EphemeralSecretFilter::new(ticket.caller.epoch, vec![]);
        for ((row, p), hidden) in rows.iter().zip(projection).zip(&self.overflow) {
            let mut refs = p.hits.entities.clone();
            refs.extend(hidden.iter().cloned());
            row.recheck(s, &p.run_id, &refs, &filter)?;
        }
        Ok(())
    }
}
