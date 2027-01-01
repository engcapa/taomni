use super::*;
use rusqlite::params;

fn io(_: rusqlite::Error) -> String {
    "LOCAL_IO".into()
}

pub(super) fn execute(
    owner: &dyn Replica,
    db: &Connection,
    key: &Key,
    action: Action,
) -> Result<Outcome> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_heads_v1(
        space TEXT NOT NULL, op TEXT NOT NULL, data TEXT NOT NULL,
        current INTEGER NOT NULL DEFAULT 0,pending INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY(space,op));
        CREATE UNIQUE INDEX IF NOT EXISTS sync_current_v1 ON sync_heads_v1(space) WHERE current=1;",
    )
    .map_err(io)?;
    let space = key.id.to_string();
    if let Action::Ack { op } = action {
        if db
            .execute(
                "UPDATE sync_heads_v1 SET pending=0 WHERE space=? AND op=? AND current=1",
                params![space, op.to_string()],
            )
            .map_err(io)?
            != 1
        {
            return Err("STALE_REVIEW".into());
        }
        return Ok(Outcome::default());
    }
    if let Action::Receive { packet } = action {
        let snap = key.unpack(&packet)?;
        let inserted = db
            .execute(
                "INSERT INTO sync_heads_v1(space,op,data) VALUES(?,?,?)
            ON CONFLICT(space,op) DO UPDATE SET data=excluded.data WHERE data=excluded.data",
                params![space, packet.op.to_string(), packet.data],
            )
            .map_err(io)?;
        if inserted != 1 {
            return Err("INTEGRITY".into());
        }
        db.execute(
            "DELETE FROM sync_heads_v1 WHERE space=? AND current=0 AND op IN
            (SELECT value FROM json_each(?))",
            params![
                space,
                serde_json::to_string(&snap.parents).map_err(|_| "INTEGRITY")?
            ],
        )
        .map_err(io)?;
        return Ok(Outcome {
            known: snap.ids(),
            ..Default::default()
        });
    }
    let mut stmt = db
        .prepare("SELECT op,data,current,pending FROM sync_heads_v1 WHERE space=? ORDER BY op")
        .map_err(io)?;
    let mut rows = stmt.query([&space]).map_err(io)?;
    let mut out = Outcome::default();
    let mut base = None;
    let mut incoming = vec![];
    let mut total = 0;
    while let Some(row) = rows.next().map_err(io)? {
        let op = row
            .get::<_, String>(0)
            .map_err(io)?
            .parse()
            .map_err(|_| "INTEGRITY")?;
        let packet = Packet {
            op,
            data: row.get(1).map_err(io)?,
        };
        total += packet.data.len();
        if total > 128 * 1024 * 1024 {
            return Err("LIMIT".into());
        }
        let snap = key.unpack(&packet)?;
        out.known.extend(snap.ids());
        if row.get::<_, bool>(2).map_err(io)? {
            base = Some(snap);
            if row.get::<_, bool>(3).map_err(io)? {
                out.pending = Some(packet)
            }
        } else {
            incoming.push(snap);
        }
    }
    drop(rows);
    let Action::Plan { listed, approval } = action else {
        return Ok(out);
    };
    if out.pending.is_some() {
        return Err("PENDING_WRITES".into());
    }
    if listed != out.known {
        return Err("HISTORY_MISSING".into());
    }
    let commit = approval.is_some();
    let prior = base.as_ref().map(|b| b.op);
    let (out, existing) = merge::plan(owner, db, key, base, incoming, approval)?;
    if !commit {
        return Ok(out);
    }
    if key.kind == Kind::Notes && prior.is_some() && prior != existing {
        body::remember(db, &space)?;
    }
    if let Some(packet) = &out.pending {
        db.execute("DELETE FROM sync_heads_v1 WHERE space=?", [&space])
            .map_err(io)?;
        db.execute(
            "INSERT INTO sync_heads_v1(space,op,data,current,pending) VALUES(?,?,?,1,1)",
            params![space, packet.op.to_string(), packet.data],
        )
        .map_err(io)?;
    } else {
        let op = existing.ok_or("INTEGRITY")?.to_string();
        db.execute(
            "DELETE FROM sync_heads_v1 WHERE space=? AND op<>?",
            params![space, op],
        )
        .map_err(io)?;
        if db
            .execute(
                "UPDATE sync_heads_v1 SET current=1 WHERE space=? AND op=?",
                params![space, op],
            )
            .map_err(io)?
            != 1
        {
            return Err("INTEGRITY".into());
        }
    }
    Ok(out)
}
