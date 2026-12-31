//! Reachability for each translation unit, not textual include counts.
//! Cycles, duplicate directives and ambiguous multiple expansion fail closed.
use super::{Node, Result, denied};

pub(super) fn impacts(
    entries: usize,
    links: &[Vec<u8>],
    total: usize,
    opened: &[Node],
) -> Result<Vec<Vec<u8>>> {
    let mut impacts = vec![Vec::new(); total - entries];
    for source in 0..entries {
        let mut visiting = vec![false; total];
        let mut seen = vec![false; total];
        visit(source, links, opened, &mut visiting, &mut seen)?;
        for (i, targets) in impacts.iter_mut().enumerate() {
            if seen[i + entries] {
                targets.push((source + 1) as u8)
            }
        }
    }
    // A complete graph must represent one shared dependency component.
    // A chain A↔B↔C is useful even when no header occurs in every unit.
    if total == opened.len() {
        let mut connected = vec![1_u8];
        for _ in 1..entries {
            for affected in &impacts {
                if affected.iter().any(|i| connected.contains(i)) {
                    for e in affected {
                        if !connected.contains(e) {
                            connected.push(*e);
                        }
                    }
                }
            }
        }
        if connected.len() != entries {
            return Err(denied());
        }
    }
    Ok(impacts)
}

fn visit(
    i: usize,
    links: &[Vec<u8>],
    opened: &[Node],
    visiting: &mut [bool],
    seen: &mut [bool],
) -> Result<()> {
    if i >= seen.len() || visiting[i] {
        return Err(denied());
    }
    if seen[i] {
        // Shared across two separate units needs no include guard.
        // Re-entering a header in the same unit must be unambiguous.
        if opened.get(i).is_some_and(|n| !n.once) {
            return Err(denied());
        }
        return Ok(());
    }
    seen[i] = true;
    visiting[i] = true;
    if let Some(row) = links.get(i) {
        for id in row {
            visit(usize::from(*id) - 1, links, opened, visiting, seen)?
        }
    }
    visiting[i] = false;
    Ok(())
}
