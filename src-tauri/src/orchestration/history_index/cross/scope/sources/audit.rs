//! A completed source group records only the individual local decisions in
//! order. No query, index, selected run, challenge or hit is persisted here.
use super::*;

pub(super) fn original(
    s: &OrchestrationStore,
    member: &Member,
    proof: [i64; 3],
    before: i64,
) -> Result<()> {
    let valid: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM audit_log a JOIN audit_log b
              ON b.operation_id=a.operation_id
          WHERE a.id=?1 AND b.id=?2 AND a.operation_id=?3 AND a.id<b.id
            AND ?4<=a.created_at AND a.created_at<=b.created_at AND b.created_at<=?5)",
            params![
                proof[0],
                proof[1],
                member.index.index_ref,
                member.run.created_at_ms,
                before
            ],
            |r| r.get(0),
        )
        .map_err(|_| unavailable())?;
    if !valid
        || !matches!(
            member.index.index_ref.as_bytes().get(19).copied(),
            Some(b'8' | b'9' | b'a' | b'b')
        )
    {
        return Err(denied());
    }
    Ok(())
}

fn policy(member: &Member) -> String {
    format!("history.sources.{}", member.index.source.name())
}

impl SourcePlan {
    pub(super) fn record(&self, s: &OrchestrationStore, ticket: &Ticket) -> Result<()> {
        for (item, approval) in self.members.iter().zip(&self.approvals) {
            let n = s
                .conn
                .execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                 VALUES(?1,'desktop:main',?2,'confirmed','source-group',?3)",
                    params![
                        ticket.review,
                        policy(item),
                        approval.at.get().ok_or_else(changed)?
                    ],
                )
                .map_err(|_| unavailable())?;
            if n != 1 {
                return Err(unavailable());
            }
        }
        // The existing watch also invalidates later edits or deletion of
        // any of these rows, including change-and-revert in one transaction.
        watch::bind(s, &ticket.review, self.members.len())?;
        self.check_record(s, ticket)
    }

    pub(super) fn check_record(&self, s: &OrchestrationStore, ticket: &Ticket) -> Result<()> {
        let mut stmt = s
            .conn
            .prepare(
                "SELECT policy,created_at,
               actor='desktop:main' AND decision='confirmed' AND result='source-group'
             FROM audit_log WHERE operation_id=?1 ORDER BY id LIMIT 5",
            )
            .map_err(|_| unavailable())?;
        let mut rows = stmt.query([&ticket.review]).map_err(|_| unavailable())?;
        for (member, approval) in self.members.iter().zip(&self.approvals) {
            let Some(row) = rows.next().map_err(|_| unavailable())? else {
                return Err(changed());
            };
            let valid = row.get::<_, bool>(2).map_err(|_| changed())?;
            let stamped = row.get::<_, i64>(1).map_err(|_| changed())?;
            if !valid
                || row.get::<_, String>(0).map_err(|_| changed())? != policy(member)
                || Some(&stamped) != approval.at.get()
                || stamped > now_ms()
            {
                return Err(changed());
            }
        }
        if rows.next().map_err(|_| unavailable())?.is_some() {
            return Err(changed());
        }
        let matched: i64 = s
            .conn
            .query_row(
                "SELECT COUNT(*) FROM temp.history_group_watch WHERE review=?1",
                [&ticket.review],
                |r| r.get(0),
            )
            .map_err(|_| unavailable())?;
        if matched != self.members.len() as i64 {
            return Err(changed());
        }
        Ok(())
    }
}
