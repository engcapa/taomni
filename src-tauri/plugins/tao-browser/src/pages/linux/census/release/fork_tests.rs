use super::*;

#[test]
fn a_worker_clone_cannot_satisfy_the_zygote_or_renderer_census() {
    let directory = tempfile::tempdir().unwrap();
    let entry = directory.path();
    for dir in ["ns", "task", "task/9"] {
        fs::create_dir(entry.join(dir)).unwrap();
    }
    for kind in ["user", "net", "pid"] {
        fs::write(entry.join("ns").join(kind), b"").unwrap();
    }
    let zygote = Role::Child(b'z');
    let owner = Node {
        user: ns(entry, "user").unwrap(),
        net: ns(entry, "net").unwrap(),
        pid: ns(entry, "pid").unwrap() + 1,
        role: zygote,
    };
    let mut tree = Tree {
        worker: Some(8),
        nodes: BTreeMap::from([(8, owner)]),
        ..Tree::default()
    };
    let pids = [9, 3, 1];
    assert!(matches!(
        tree.record(entry, 9, 8, zygote, &pids),
        Ok(Record::WorkerClone)
    ));
    assert_eq!(tree.nodes.len(), 1);
    assert!(tree.complete().is_err());
    assert!(tree.record(entry, 9, 8, zygote, &[9, 3, 2]).is_err());
    assert!(tree.record(entry, 9, 7, zygote, &pids).is_err());
    for wrong in [
        Node {
            pid: owner.pid - 1,
            ..owner
        },
        Node {
            user: owner.user + 1,
            ..owner
        },
        Node {
            net: owner.net + 1,
            ..owner
        },
    ] {
        tree.nodes.insert(8, wrong);
        assert!(tree.record(entry, 9, 8, zygote, &pids).is_err());
    }
    tree.nodes.insert(8, owner);
    fs::create_dir(entry.join("task/10")).unwrap();
    assert!(tree.record(entry, 9, 8, zygote, &pids).is_err());
    assert!(matches!(
        tree.record(entry, 9, 8, Role::Child(b'r'), &pids),
        Ok(Record::Verified)
    ));
    assert_eq!(tree.nodes.len(), 2);
}
