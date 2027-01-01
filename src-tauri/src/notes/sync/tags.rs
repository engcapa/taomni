use super::*;

type Aliases = BTreeMap<String, String>;

pub(super) fn read(conn: &Connection, key: &Key, doc: &mut Document) -> Result<Aliases> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_tag_alias_v1(
    space TEXT NOT NULL,local TEXT NOT NULL,rep TEXT NOT NULL,PRIMARY KEY(space,local),
    UNIQUE(space,rep),FOREIGN KEY(local) REFERENCES note_tags(id) ON DELETE CASCADE)",
    )
    .map_err(io)?;
    let mut stmt = conn
        .prepare("SELECT local,rep FROM sync_tag_alias_v1 WHERE space=?")
        .map_err(io)?;
    let aliases: Aliases = stmt
        .query_map([key.id.to_string()], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(io)?
        .collect::<rusqlite::Result<_>>()
        .map_err(io)?;
    for tag in db::list_tags(conn).map_err(io)? {
        let rep = valid(aliases.get(&tag.id).unwrap_or(&tag.id))?;
        let row = Fields::from([
            ("name".into(), tag.name),
            ("color".into(), encode(tag.color)?),
        ]);
        if doc.insert(format!("t:{rep}"), row).is_some() {
            return Err("INTEGRITY".into());
        }
    }
    Ok(aliases)
}

pub(super) fn normalize(doc: &mut Document) -> Result<()> {
    let mut names = BTreeMap::<String, String>::new();
    let mut redirect = Aliases::new();
    for (key, f) in doc.iter() {
        if let Some(tag) = key.strip_prefix("t:") {
            valid(tag)?;
            let name = f.get("name").ok_or("INTEGRITY")?;
            if name.is_empty() || name.trim() != name || f.len() != 2 || !f.contains_key("color") {
                return Err("INTEGRITY".into());
            }
            if let Some(rep) = names.get(name) {
                if doc[&format!("t:{rep}")]["color"] != *f.get("color").ok_or("INTEGRITY")? {
                    return Err("TAG_CONFLICT".into());
                }
                redirect.insert(tag.into(), rep.clone());
            } else {
                names.insert(name.into(), tag.into());
            }
        } else if !key.starts_with("n:") && !key.starts_with("l:") {
            return Err("INTEGRITY".into());
        }
    }
    for tag in redirect.keys() {
        doc.remove(&format!("t:{tag}"));
    }
    let links: Vec<_> = doc
        .keys()
        .filter(|k| k.starts_with("l:"))
        .cloned()
        .collect();
    for k in links {
        let (note, tag) = k[2..].split_once(':').ok_or("INTEGRITY")?;
        let rep = redirect.get(tag).map(String::as_str).unwrap_or(tag);
        let value = doc.remove(&k).ok_or("INTEGRITY")?;
        if doc.contains_key(&format!("n:{note}")) && doc.contains_key(&format!("t:{rep}")) {
            doc.insert(format!("l:{note}:{rep}"), value);
        }
    }
    Ok(())
}

pub(super) fn apply(
    conn: &Connection,
    key: &Key,
    before: &Document,
    after: &Document,
    changed: &mut BTreeSet<String>,
) -> Result<()> {
    let aliases = read(conn, key, &mut Document::new())?;
    let mut by_id = Aliases::new();
    let mut by_name = Aliases::new();
    for t in db::list_tags(conn).map_err(io)? {
        by_id.insert(aliases.get(&t.id).unwrap_or(&t.id).clone(), t.id.clone());
        by_name.insert(t.name, t.id);
    }
    let mut targets = Aliases::new();
    let mut used = BTreeSet::new();
    for (k, f) in after {
        if let Some(rep) = k.strip_prefix("t:") {
            let name = f.get("name").ok_or("INTEGRITY")?;
            let local = by_id
                .get(rep)
                .or_else(|| {
                    by_name.get(name).filter(|local| {
                        !after.contains_key(&format!("t:{}", aliases.get(*local).unwrap_or(*local)))
                    })
                })
                .map(String::as_str)
                .unwrap_or(rep);
            if !used.insert(local.to_owned()) {
                return Err("TAG_CONFLICT".into());
            }
            targets.insert(rep.into(), local.into());
        }
    }
    let tag_changes = before
        .keys()
        .chain(after.keys())
        .any(|k| k.starts_with("t:") && before.get(k) != after.get(k));
    if tag_changes {
        conn.execute(
            "DELETE FROM sync_tag_alias_v1 WHERE space=?",
            [key.id.to_string()],
        )
        .map_err(io)?;
        for (name, local) in &by_name {
            if !used.contains(local) {
                conn.execute("DELETE FROM note_tags WHERE id=?", [local])
                    .map_err(io)?;
            } else if targets
                .iter()
                .any(|(rep, id)| id == local && after[&format!("t:{rep}")]["name"] != *name)
            {
                // Release unique names for atomic swaps within this transaction.
                conn.execute(
                    "UPDATE note_tags SET name=? WHERE id=?",
                    params![uuid::Uuid::new_v4().to_string(), local],
                )
                .map_err(io)?;
            }
        }
        for (rep, local) in &targets {
            let tag = &after[&format!("t:{rep}")];
            let color: Option<String> = decode(tag, "color")?;
            conn.execute("INSERT INTO note_tags(id,name,color,created_at,updated_at) VALUES(?,?,?,?,?)
            ON CONFLICT(id) DO UPDATE SET name=excluded.name,color=excluded.color,updated_at=excluded.updated_at
            WHERE name<>excluded.name OR color IS NOT excluded.color",params![local,tag["name"],color,db::now(),db::now()]).map_err(io)?;
            if rep != local {
                conn.execute(
                    "INSERT INTO sync_tag_alias_v1(space,local,rep) VALUES(?,?,?)",
                    params![key.id.to_string(), local, rep],
                )
                .map_err(io)?;
            }
        }
    }
    let mut affected = BTreeSet::new();
    for k in before.keys().chain(after.keys()) {
        if let Some(link) = k.strip_prefix("l:")
            && (tag_changes || before.get(k) != after.get(k))
        {
            let (note, _) = link.split_once(':').ok_or("INTEGRITY")?;
            affected.insert(note.to_string());
        }
    }
    for id in &affected {
        conn.execute("DELETE FROM note_tag_links WHERE note_id=?", [id])
            .map_err(io)?;
    }
    for k in after.keys() {
        if let Some(link) = k.strip_prefix("l:") {
            let (note, tag) = link.split_once(':').ok_or("INTEGRITY")?;
            if affected.contains(note) {
                conn.execute(
                    "INSERT INTO note_tag_links(note_id,tag_id) VALUES(?,?)",
                    params![note, targets.get(tag).ok_or("INTEGRITY")?],
                )
                .map_err(io)?;
            }
        }
    }
    changed.extend(affected);
    Ok(())
}
