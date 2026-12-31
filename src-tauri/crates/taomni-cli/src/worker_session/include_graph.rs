//! Validate the exact numbered graph, not a summary asserted by a caller.
//! Names, paths, source text, digests and executable settings are absent.
use super::{Value, differences::id, size};
use serde_json::json;

pub(super) const ACTION: &str = "workspace.include_graph";

fn visit(node: usize, links: &[Vec<usize>], pending: &mut [bool], seen: &mut [bool]) -> bool {
    if pending[node] {
        return false;
    }
    if seen[node] {
        return true;
    }
    seen[node] = true;
    pending[node] = true;
    for child in &links[node] {
        if !visit(*child, links, pending, seen) {
            return false;
        }
    }
    pending[node] = false;
    true
}

fn computed(entries: usize, rows: &[Value]) -> Option<Value> {
    if !(2..=4).contains(&entries) || !(entries + 1..=entries + 8).contains(&rows.len()) {
        return None;
    }
    let mut next = entries;
    let mut links = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let values = row.as_array()?;
        if values.len() > 8 || (i < entries && values.is_empty()) || i >= next {
            return None;
        }
        let mut direct = Vec::new();
        for value in values {
            let child = usize::try_from(value.as_u64()?).ok()?.checked_sub(1)?;
            if !(entries..rows.len()).contains(&child) || child > next || direct.contains(&child) {
                return None;
            }
            if child == next {
                next += 1;
            }
            direct.push(child);
        }
        links.push(direct);
    }
    let mut impacts = vec![Vec::new(); links.len() - entries];
    for entry in 0..entries {
        let mut seen = vec![false; links.len()];
        if !visit(entry, &links, &mut vec![false; links.len()], &mut seen) {
            return None;
        }
        for (i, row) in impacts.iter_mut().enumerate() {
            if seen[entries + i] {
                row.push(entry + 1)
            }
        }
    }
    // Every unit is related to the same connected project. Never return
    // fabricated or disconnected rows, including detached cycles.
    let mut reached = vec![false; entries];
    reached[0] = true;
    for _ in 1..entries {
        for row in &impacts {
            if row.iter().any(|n| reached[*n - 1]) {
                for n in row {
                    reached[*n - 1] = true;
                }
            }
        }
    }
    reached.into_iter().all(|v| v).then(|| json!(impacts))
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    if !size(expected, 2)
        || expected["action"] != ACTION
        || !expected["operationId"].as_str().is_some_and(id)
        || !size(body, 5)
        || body["action"] != ACTION
        || body["operationId"] != expected["operationId"]
    {
        return false;
    }
    let (Some(entries), Some(links)) = (
        body["entries"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok()),
        body["links"].as_array(),
    ) else {
        return false;
    };
    computed(entries, links).is_some_and(|affected| affected == body["impacts"])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, supports, valid as verify};
    const ID: &str = "f77f3ae8-5638-4389-94c8-e198b06781cd";
    const CMD: &str = "include-graph";
    fn request() -> Value {
        json!({"action":ACTION,"operationId":ID})
    }
    fn command(flags: &str) -> Option<Value> {
        let args = format!("orchestration {CMD} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (kind, value) = crate::parse_subcommand(CMD, &args).ok()?;
        assert_eq!(kind, "domain.execute");
        Some(value)
    }
    fn accept(result: Value) -> bool {
        let envelope = json!({"ok":true,"requestId":"request","seq":"6","result":result});
        verify(&request(), &envelope, "request")
    }
    fn graph() -> Value {
        json!({"action":ACTION,"operationId":ID,"entries":2,"links":[[3],[4],[4],[]],"impacts":[[1],[1,2]]})
    }
    #[test]
    fn r1266_include_graph_requires_explicit_json_operation_and_lease() {
        assert!(supports(CMD));
        let flags = format!("--operation-id {ID} --lease-stdin --json");
        assert_eq!(Some(request()), command(&flags));
        assert_eq!(Some(request()), expected(&request()));
        for extra in [
            "--path file.cpp",
            "--directory .",
            "--max 8",
            "--entry file.cpp",
            "--lease x",
            "--lease-stdin",
            "--retry-request old",
            "--view publicHeaders",
            "--json",
            "--digest x",
            "--action lsp.definition",
        ] {
            assert!(command(&format!("{flags} {extra}")).is_none(), "{extra}");
        }
        for bad in [
            flags.replace("--json", ""),
            flags.replace("--lease-stdin", ""),
            flags.replace(ID, "id"),
            flags.replace(ID, &ID.to_uppercase()),
            flags.replace("4389", "5389"),
        ] {
            assert!(command(&bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn r1266_include_graph_accepts_shared_descendant_and_back_edge_to_known_dependency() {
        assert!(accept(graph()));
        assert!(accept(json!({"action":ACTION,"operationId":ID,"entries":3,
            "links":[[4],[5],[6],[],[4],[5]],"impacts":[[1,2,3],[2,3],[3]]})));
        let full = vec![vec![1, 2, 3, 4]; 8];
        assert!(accept(json!({"action":ACTION,"operationId":ID,"entries":4,
            "links":[[5],[5],[5],[5],[6],[7],[8],[9],[10],[11],[12],[]],"impacts":full})));
    }
    #[test]
    fn r1266_include_graph_rejects_cycle_duplicate_missing_node_wrong_order_and_disjoint_units() {
        for links in [
            json!([[3], [4], [4], [3]]),
            json!([[3, 3], [4], [4], []]),
            json!([[3], [4], [], []]),
            json!([[3], [5], [4], []]),
            json!([[4], [3], [4], []]),
            json!([[3], [4], [0], []]),
            json!([[3], [4], [2], []]),
            json!([[3], [4], ["4"], []]),
            json!([[3], [4], [4.0], []]),
            json!([[3], [4], [4], [], []]),
            json!([[3], [], [4], []]),
            json!([[3], [3], [4], [5], [6], [7], [8], [9], [10], [11], []]),
        ] {
            let mut bad = graph();
            bad["links"] = links.clone();
            assert!(!accept(bad), "{links}");
        }
        let mut disjoint = graph();
        disjoint["links"] = json!([[3], [4], [], []]);
        disjoint["impacts"] = json!([[1], [2]]);
        assert!(!accept(disjoint));
    }
    #[test]
    fn r1266_include_graph_recomputes_every_impact_and_refuses_unreviewed_material() {
        for (key, value) in [
            ("action", json!("fs.list_selected")),
            ("operationId", json!("42f10b3f-0779-4129-88e2-0a5f556e23d1")),
            ("entries", json!(1)),
            ("entries", json!(5)),
            ("entries", json!(2.0)),
            ("impacts", json!([[1], [2]])),
            ("impacts", json!([[1], [2, 1]])),
            ("impacts", json!([[1], [1, 1, 2]])),
            ("path", json!("code.cpp")),
            ("headers", json!(["shared.h"])),
            ("sha256", json!("00".repeat(32))),
            ("body", json!("private")),
            ("entries", Value::Null),
        ] {
            let mut bad = graph();
            bad[key] = value;
            assert!(!accept(bad), "{key}");
        }
    }
    #[test]
    fn r1266_include_graph_get_is_status_only_and_not_a_substitute_claim() {
        let get = json!({"action":"session.get","operationId":ID});
        let mut status =
            json!({"operationId":ID,"action":ACTION,"state":"ready","expiresAtMs":20000});
        let check = |body: &Value| {
            verify(
                &get,
                &json!({"ok":true,"seq":"2","requestId":"r","result":body}),
                "r",
            )
        };
        assert!(check(&status));
        assert!(!check(&graph()));
        assert!(!accept(status.clone()));
        status["view"] = json!("publicHeaders");
        assert!(!check(&status));
        status.as_object_mut().unwrap().remove("view");
        status["operationId"] = json!("other");
        assert!(!check(&status));
    }
}
