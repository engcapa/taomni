//! No source code, stdout, command-line, path or reusable review ID is
//! written here. An unmatched authorization is never a delivery receipt.
use super::*;

pub(super) fn receipt(op: &str, cmd: &WorktreeSetupCommand, target: &Stamp) -> Result<String> {
    hash(&(SETUP, op, cmd, &target.file, target.bytes, &target.sha256))
}

fn authorization(s: &OrchestrationStore, op: &str) -> Result<i64> {
    let (result, at): (String, i64) = s
        .conn
        .query_row(
            "SELECT result,created_at FROM audit_log WHERE actor='desktop:main' AND policy=?1
        AND decision='authorized' AND operation_id=?2
        AND (SELECT count(*) FROM audit_log WHERE operation_id=?2 AND decision='authorized')=1",
            params![SETUP, op],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| changed())?;
    let binding: String = serde_json::from_str(&result).map_err(|_| changed())?;
    if result != json!(binding).to_string()
        || !is_id(&binding, 64)
        || at <= 0
        || hash(&(SETUP, s.generation(), binding, at))? != op
    {
        return Err(changed());
    }
    Ok(at)
}

pub(super) fn begin(s: &OrchestrationStore, r: &Review, id: &str, now: i64) -> Result<String> {
    let binding = r.binding(id)?;
    let op = hash(&(SETUP, s.generation(), &binding, now))?;
    if s.conn.is_autocommit()
        || s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        SELECT ?1,'desktop:main',?2,'authorized',?3,?4 WHERE NOT EXISTS(
        SELECT 1 FROM audit_log WHERE operation_id=?1)",
                params![op, SETUP, json!(binding).to_string(), now],
            )
            .map_err(|_| changed())?
            != 1
    {
        return Err(changed());
    }
    pending(s, &op)?;
    Ok(op)
}

pub(super) fn pending(s: &OrchestrationStore, op: &str) -> Result<()> {
    let count: u32 = s
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE operation_id=?1",
            [op],
            |r| r.get(0),
        )
        .map_err(|_| changed())?;
    if count != 1 || authorization(s, op)? > now_ms() {
        return Err(changed());
    }
    Ok(())
}

pub(super) fn finish(
    s: &OrchestrationStore,
    op: &str,
    result: std::result::Result<&str, generator::Failure>,
) -> Result<()> {
    pending(s, op)?;
    let (decision, body) = match result {
        Ok(proof) if is_id(proof, 64) => ("generated", json!(proof)),
        Ok(_) => return Err(changed()),
        Err(generator::Failure::Nonzero(code)) => ("failed", json!({"exit":code})),
        Err(generator::Failure::Unconfirmed) => ("unconfirmed", json!({})),
        Err(generator::Failure::Cancelled) => ("cancelled", json!({})),
        Err(_) => ("refused", json!({})),
    };
    if s.conn.is_autocommit()
        || s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        VALUES(?1,'desktop:main',?2,?3,?4,?5)",
                params![op, SETUP, decision, body.to_string(), now_ms()],
            )
            .map_err(|_| changed())?
            != 1
    {
        return Err(changed());
    }
    if let Ok(proof) = result {
        paired(s, op, proof)?;
    }
    Ok(())
}

pub(super) fn paired(s: &OrchestrationStore, op: &str, digest: &str) -> Result<()> {
    let at = authorization(s, op)?;
    let exact:bool=s.conn.query_row(
        "SELECT COUNT(*)=2 AND SUM(CASE WHEN actor='desktop:main' AND policy=?2
          AND decision='generated' AND result=?3 AND created_at BETWEEN ?4 AND ?5 THEN 1 ELSE 0 END)=1
        FROM audit_log WHERE operation_id=?1",params![op,SETUP,json!(digest).to_string(),at,now_ms()],
        |r|r.get(0)).map_err(|_|changed())?;
    if exact { Ok(()) } else { Err(changed()) }
}
