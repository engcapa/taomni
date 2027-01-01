use super::*;
use sha2::{Digest, Sha256};

const BATCH: usize = 32;
const MAX_DOCUMENTS: i64 = 8192;
const MAX_TERMS: i64 = 65536;
const MAX_PER_ROW: usize = 192;

// Only the original run may resolve legacy session aliases. Cross-run
// approvals always require generated references linked to their dispatch.
#[derive(Clone, Copy)]
enum Audience {
    OriginalRun,
    Comparison,
}

impl Source {
    // Batch and release must use the same projection. Only the comparison
    // changes. No caller text participates in building these SQL literals.
    fn statement(self, exact: bool) -> String {
        let (projection,key,bind) =match self{
            Self::Objective=>("SELECT id,CASE WHEN length(CAST(objective AS BLOB))<=4096 THEN objective END
                FROM runs WHERE id=?1", "id", "?2"),
            Self::Tasks=>("SELECT id,CASE WHEN length(CAST(title AS BLOB))<=1024 AND length(CAST(state AS BLOB))<=64
                THEN title||' '||state END FROM tasks WHERE run_id=?1", "id", "?2"),
            Self::Events=>("SELECT CAST(seq AS TEXT),CASE WHEN length(CAST(event_type AS BLOB))<=256 THEN event_type END
                FROM events WHERE run_id=?1", "seq", "CAST(?2 AS INTEGER)"),
            Self::Sessions=>("SELECT v.id,CASE WHEN length(CAST(v.provider AS BLOB))<=128 AND length(CAST(v.version AS BLOB))<=128
                THEN v.provider||' '||v.version END FROM sessions v JOIN dispatches d ON d.id=v.dispatch_id
                JOIN tasks t ON t.id=d.task_id WHERE t.run_id=?1", "v.id", "?2"),
        };
        let operator = if exact { "=" } else { ">" };
        format!("{projection} AND {key}{operator}{bind} ORDER BY {key} LIMIT ?3")
    }

    // The sort keys also serve as stable, private resume cursors.
    // Oversized labels are omitted entirely instead of cutting through
    // a security marker or indexing a misleading partial title.
    fn batch(
        self,
        s: &OrchestrationStore,
        run: &str,
        position: &str,
    ) -> Result<Vec<(String, Option<String>)>> {
        let sql = self.statement(false);
        s.conn
            .prepare(&sql)
            .and_then(|mut stmt| {
                stmt.query_map(params![run, position, (BATCH + 1) as i64], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect()
            })
            .map_err(|_| unavailable())
    }
}

fn digest(index: &str, term: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"taomni.fleet.term.v1\0");
    h.update(index.as_bytes());
    h.update([0u8]);
    h.update(term.as_bytes());
    hex::encode(h.finalize())
}

fn ideograph(c: char) -> bool {
    matches!(c as u32,0x3400..=0x4dbf | 0x4e00..=0x9fff | 0x20000..=0x323af)
}

// Latin and numeric runs remain words. Preserve consecutive Han characters
// as a phrase so a user can look for a term inside an unspaced title.
fn encode(index: &str, input: &str, limit: usize) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut word = String::new();
    let flush = |word: &mut String, values: &mut Vec<String>| {
        if !word.is_empty() {
            values.push(digest(index, word));
            word.clear();
        }
    };
    for c in input.chars().flat_map(char::to_lowercase) {
        if ideograph(c) {
            flush(&mut word, &mut out);
            out.push(digest(index, &c.to_string()));
        } else if c.is_alphanumeric() {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
        }
        if out.len() > limit {
            return None;
        }
    }
    flush(&mut word, &mut out);
    (!out.is_empty() && out.len() <= limit).then_some(out)
}

// Cross-run display accepts only core-generated public references. Keep
// legacy single-run identifiers and their indexing rules unchanged.
pub(super) fn generated(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix).is_some_and(|tail| {
        Uuid::parse_str(tail)
            .is_ok_and(|v| v.get_version_num() == 4 && v.simple().to_string() == tail)
    })
}

pub(super) fn eligible_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-:".contains(&b))
}

impl Index {
    pub(super) fn advance(
        mut self,
        s: &OrchestrationStore,
        run: &str,
        filter: &EphemeralSecretFilter,
    ) -> Result<()> {
        if self.state != "partial" {
            return Err(changed());
        }
        let source = self.binding.source;
        let id = &self.binding.index_ref;
        let batch = source.batch(s, run, &self.position)?;
        let mut more = batch.len() > BATCH;
        for (entity, body) in batch.into_iter().take(BATCH) {
            if !eligible_id(&entity) || restricted(&entity, filter) {
                return Err(unavailable());
            }
            if self.indexed + self.excluded >= MAX_DOCUMENTS {
                self.state = "limited".into();
                break;
            }
            self.position = entity.clone();
            let words = body
                .as_deref()
                .filter(|text| !restricted(text, filter))
                .and_then(|text| encode(id, text, MAX_PER_ROW));
            let Some(words) = words else {
                self.excluded += 1;
                continue;
            };
            if self.terms + words.len() as i64 > MAX_TERMS {
                self.state = "limited".into();
                break;
            }
            s.conn
                .execute(
                    "INSERT INTO history_documents(index_ref,entity) VALUES(?1,?2)",
                    params![id, entity],
                )
                .map_err(|_| unavailable())?;
            let document = s.conn.last_insert_rowid();
            s.conn
                .execute(
                    "INSERT INTO history_postings(rowid,terms) VALUES(?1,?2)",
                    params![document, words.join(" ")],
                )
                .map_err(|_| unavailable())?;
            self.indexed += 1;
            self.terms += words.len() as i64;
        }
        if self.state == "limited" {
            more = false;
        } else if !more {
            self.state = "ready".into();
        } else if self.indexed + self.excluded >= MAX_DOCUMENTS || self.terms >= MAX_TERMS {
            self.state = "limited".into();
            more = false;
        }
        let count=s.conn.execute(
            "UPDATE history_indexes SET state=?1,position=?2,indexed=?3,excluded=?4,terms=?5,revision=revision+1
             WHERE index_ref=?6 AND revision=?7 AND state='partial'",
            params![self.state,self.position,self.indexed,self.excluded,self.terms,id,self.binding.revision]
        ).map_err(|_|unavailable())?;
        if count != 1 {
            return Err(changed());
        }
        if !more {
            self.audit(s, "built")?;
        }
        Ok(())
    }

    pub(super) fn expression(&self, query: &str, filter: &EphemeralSecretFilter) -> Result<String> {
        if !matches!(self.state.as_str(), "ready" | "limited") {
            return Err(changed());
        }
        if query.is_empty()
            || query.len() > 256
            || query.chars().any(char::is_control)
            || restricted(query, filter)
        {
            return Err(invalid());
        }
        let id = &self.binding.index_ref;
        let mut clauses = Vec::new();
        let mut used = 0usize;
        for term in query.split_whitespace() {
            let tokens = encode(id, term, 32).ok_or_else(invalid)?;
            used += tokens.len();
            if clauses.len() >= 8 || used > 32 {
                return Err(invalid());
            }
            clauses.push(format!("\"{}\"", tokens.join(" ")));
        }
        if clauses.is_empty() {
            return Err(invalid());
        }
        Ok(clauses.join(" AND "))
    }

    pub(super) fn query_for_owner(
        &self,
        s: &OrchestrationStore,
        run: &str,
        query: &str,
        filter: &EphemeralSecretFilter,
    ) -> Result<Value> {
        let rows = self.references(s, query, filter)?;
        self.check_origin(s, run, &rows, filter, Audience::OriginalRun)?;
        Ok(self.project(rows))
    }

    fn references(
        &self,
        s: &OrchestrationStore,
        query: &str,
        filter: &EphemeralSecretFilter,
    ) -> Result<Vec<String>> {
        let id = &self.binding.index_ref;
        let expression = self.expression(query, filter)?;
        let hits: Vec<String> = s
            .conn
            .prepare(
                "SELECT d.entity FROM history_postings f JOIN history_documents d ON d.id=f.rowid
             WHERE history_postings MATCH ?1 AND d.index_ref=?2 ORDER BY f.rowid DESC LIMIT 21",
            )
            .and_then(|mut stmt| {
                stmt.query_map(params![expression, id], |r| r.get(0))?
                    .collect()
            })
            .map_err(|_| unavailable())?;
        if hits
            .iter()
            .any(|id| !eligible_id(id) || restricted(id, filter))
        {
            return Err(unavailable());
        }
        Ok(hits)
    }

    // Cross-run results have stricter public identifier requirements
    // than the same owner's local view of an older session.
    pub(super) fn verified_query(
        &self,
        s: &OrchestrationStore,
        run: &str,
        query: &str,
        filter: &EphemeralSecretFilter,
    ) -> Result<Value> {
        let hits = self.verified_references(s, run, query, filter)?;
        Ok(self.project(hits))
    }

    pub(super) fn verified_references(
        &self,
        s: &OrchestrationStore,
        run: &str,
        query: &str,
        filter: &EphemeralSecretFilter,
    ) -> Result<Vec<String>> {
        let hits = self.references(s, query, filter)?;
        self.recheck(s, run, &hits, filter)?;
        Ok(hits)
    }

    // Revalidate already disclosed references without re-executing MATCH
    // or allowing a second release. Include the overflow witness, if any.
    pub(super) fn recheck(
        &self,
        s: &OrchestrationStore,
        run: &str,
        hits: &[String],
        filter: &EphemeralSecretFilter,
    ) -> Result<()> {
        self.check_origin(s, run, hits, filter, Audience::Comparison)
    }

    // Re-read every match from the selected run in the same transaction.
    // A changed 21st row also invalidates the complete response because it
    // is the only witness for the "more" flag.
    fn check_origin(
        &self,
        s: &OrchestrationStore,
        run: &str,
        hits: &[String],
        filter: &EphemeralSecretFilter,
        audience: Audience,
    ) -> Result<()> {
        if hits.len() > 21 || hits.len() as i64 > self.indexed {
            return Err(changed());
        }
        let id = &self.binding.index_ref;
        let mut origin = s
            .conn
            .prepare(&self.binding.source.statement(true))
            .map_err(|_| unavailable())?;
        let mut posting = s
            .conn
            .prepare(
                "SELECT f.terms FROM history_documents d JOIN history_postings f ON f.rowid=d.id
             WHERE d.index_ref=?1 AND d.entity=?2 AND length(CAST(f.terms AS BLOB))<=?3",
            )
            .map_err(|_| unavailable())?;
        for entity in hits {
            let public = match self.binding.source {
                Source::Objective => entity == run,
                Source::Tasks => generated(entity, "task-"),
                Source::Events => entity
                    .parse::<i64>()
                    .is_ok_and(|n| n > 0 && n.to_string() == *entity),
                // The exact origin statement below joins session, dispatch
                // and task in this run, including for pre-generated labels.
                Source::Sessions if matches!(audience, Audience::OriginalRun) => true,
                Source::Sessions => {
                    let clause = "SELECT EXISTS(SELECT 1 FROM sessions
                                  WHERE id=?1 AND id='sess-'||dispatch_id)";
                    generated(entity, "sess-disp-")
                        && s.conn
                            .query_row(clause, [entity], |r| r.get::<_, bool>(0))
                            .map_err(|_| unavailable())?
                }
            };
            if !public {
                return Err(changed());
            }
            let (actual, body): (String, Option<String>) = origin
                .query_row(params![run, entity, 1], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|_| changed())?;
            let terms = body
                .as_deref()
                .filter(|v| !restricted(v, filter))
                .and_then(|v| encode(id, v, MAX_PER_ROW))
                .ok_or_else(changed)?;
            let stored: String = posting
                .query_row(params![id, entity, (MAX_PER_ROW * 65) as i64], |r| r.get(0))
                .map_err(|_| changed())?;
            if &actual != entity || terms.join(" ") != stored {
                return Err(changed());
            }
        }
        Ok(())
    }

    fn project(&self, mut hits: Vec<String>) -> Value {
        let id = &self.binding.index_ref;
        let more = hits.len() > 20;
        hits.truncate(20);
        json!({"source":self.binding.source,"indexRef":id,"revision":self.binding.revision,
            "entities":hits,"more":more})
    }
}
