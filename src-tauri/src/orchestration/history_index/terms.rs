use super::*;
use sha2::{Digest, Sha256};

const BATCH: usize = 32;
const MAX_DOCUMENTS: i64 = 8192;
const MAX_TERMS: i64 = 65536;
const MAX_PER_ROW: usize = 192;

impl Source {
    fn batch(
        self,
        s: &OrchestrationStore,
        run: &str,
        position: &str,
    ) -> Result<Vec<(String, Option<String>)>> {
        // The sort keys also serve as stable, private resume cursors.
        // Oversized labels are omitted entirely instead of cutting through
        // a security marker or indexing a misleading partial title.
        let sql=match self{
            Self::Objective=>"SELECT id,CASE WHEN length(CAST(objective AS BLOB))<=4096 THEN objective END
                FROM runs WHERE id=?1 AND id>?2 LIMIT ?3",
            Self::Tasks=>"SELECT id,CASE WHEN length(CAST(title AS BLOB))<=1024 AND length(CAST(state AS BLOB))<=64
                THEN title||' '||state END FROM tasks WHERE run_id=?1 AND id>?2 ORDER BY id LIMIT ?3",
            Self::Events=>"SELECT CAST(seq AS TEXT),CASE WHEN length(CAST(event_type AS BLOB))<=256 THEN event_type END
                FROM events WHERE run_id=?1 AND seq>CAST(?2 AS INTEGER) ORDER BY seq LIMIT ?3",
            Self::Sessions=>"SELECT v.id,CASE WHEN length(CAST(v.provider AS BLOB))<=128 AND length(CAST(v.version AS BLOB))<=128
                THEN v.provider||' '||v.version END FROM sessions v JOIN dispatches d ON d.id=v.dispatch_id
                JOIN tasks t ON t.id=d.task_id WHERE t.run_id=?1 AND v.id>?2 ORDER BY v.id LIMIT ?3",
        };
        s.conn
            .prepare(sql)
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

fn eligible_id(id: &str) -> bool {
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

    pub(super) fn query(
        &self,
        s: &OrchestrationStore,
        query: &str,
        filter: &EphemeralSecretFilter,
    ) -> Result<Value> {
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
        let expression = clauses.join(" AND ");
        let mut hits: Vec<String> = s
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
        let more = hits.len() > 20;
        hits.truncate(20);
        Ok(
            json!({"source":self.binding.source,"indexRef":id,"revision":self.binding.revision,
            "entities":hits,"more":more}),
        )
    }
}
