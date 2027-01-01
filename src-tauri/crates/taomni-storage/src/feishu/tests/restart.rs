//! The parent owns a disposable HTTP Drive. No credential service or external
//! network is used. The writer exits without unwinding in the middle of I/O.
use super::*;
use crate::{Mutation, Protection, SpaceKey, VersionedStore};
use std::process::Command;

#[tokio::test]
#[ignore = "invoked in a disposable process by restart_after_exit"]
async fn child_writer() {
    let Ok(home) = std::env::var("STORAGE_CHILD_HOME") else {
        return;
    };
    let root = std::path::Path::new(&home);
    let key = SpaceKey::parse(&std::fs::read_to_string(root.join("fixture")).unwrap()).unwrap();
    let operation = std::env::var("STORAGE_CHILD_MODE").unwrap();
    let port = std::env::var("STORAGE_CHILD_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let mut drive = Feishu::new(
        Client::builder().no_proxy().build().unwrap(),
        Arc::new(Credentials(AtomicUsize::new(1))),
        "root".into(),
        root,
    )
    .await
    .unwrap();
    drive.base = format!("http://127.0.0.1:{port}");
    drive.small_limit = 1024;
    let objects = ObjectStore::bind(Arc::new(drive), key.namespace(), root, Access::Append)
        .await
        .unwrap();
    let ctx = Context::default();
    let space = VersionedStore::open(objects, key, Uuid::new_v4(), &ctx)
        .await
        .unwrap();
    let version = space
        .stage(
            &space.catalog(&ctx).await.unwrap(),
            Mutation::create("file.txt".into()),
            Some(&root.join("source")),
            &ctx,
        )
        .await
        .unwrap();
    if operation == "frozen" {
        std::process::exit(81)
    }
    let ctx = Context::new(Default::default(), move |phase, bytes, total| {
        if operation == "part"
            && phase == "uploading"
            && bytes == 4
            && total.is_some_and(|n| n > 1024)
        {
            std::process::exit(82)
        }
        if operation == "ack" && phase == "verifying" && total.is_some_and(|n| n < 1024) {
            std::process::exit(83)
        }
    });
    space.publish(version.id, &ctx).await.unwrap();
    panic!("interruption was not reached")
}

#[tokio::test]
#[ignore = "run by the hosted storage recovery job"]
async fn restart_after_exit() {
    for (mode, exit) in [("frozen", 81), ("part", 82), ("ack", 83)] {
        let (mut drive, server, dir, _) = setup().await;
        Arc::get_mut(&mut drive).unwrap().small_limit = 1024;
        let port = drive.base.rsplit(':').next().unwrap().to_string();
        let ctx = Context::default();
        let key = SpaceKey::generate().unwrap();
        let id = key.namespace();
        let code = key.recovery_code();
        let objects = ObjectStore::bind(drive.clone(), id, dir.path(), Access::Append)
            .await
            .unwrap();
        drop(
            VersionedStore::create(objects, key, Protection::Encrypted, Uuid::new_v4(), &ctx)
                .await
                .unwrap(),
        );
        let expected = vec![0x4b; 1050];
        std::fs::write(dir.path().join("source"), &expected).unwrap();
        std::fs::write(dir.path().join("fixture"), code.as_bytes()).unwrap();
        let home = dir.path().to_owned();
        let status = tokio::task::spawn_blocking(move || {
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "feishu::tests::restart::child_writer",
                ])
                .env("STORAGE_CHILD_MODE", mode)
                .env("STORAGE_CHILD_HOME", home)
                .env("STORAGE_CHILD_PORT", port)
                .status()
                .unwrap()
        })
        .await
        .unwrap();
        assert_eq!(status.code(), Some(exit), "{mode}");
        std::fs::remove_file(dir.path().join("source")).unwrap();
        let objects = ObjectStore::bind(drive, id, dir.path(), Access::Append)
            .await
            .unwrap();
        let restarted = VersionedStore::open(
            objects,
            SpaceKey::parse(&code).unwrap(),
            Uuid::new_v4(),
            &ctx,
        )
        .await
        .unwrap();
        let pending = restarted.pending().unwrap();
        assert_eq!(pending.len(), 1);
        let committed = restarted.publish(pending[0].id, &ctx).await.unwrap();
        assert!(restarted.pending().unwrap().is_empty());
        let rebuilt = restarted.catalog(&ctx).await.unwrap();
        assert_eq!(rebuilt.history(committed.object_id, 0, 10).len(), 1);
        let output = dir.path().join("export");
        restarted.export(&committed, &output, &ctx).await.unwrap();
        assert_eq!(std::fs::read(output).unwrap(), expected);
        let s = server.lock().unwrap();
        assert_eq!(s.files.len(), 3, "descriptor, one payload, one revision");
        assert_eq!(s.pending.len(), 1);
        assert_eq!(s.parts, (0..s.parts.len()).collect::<Vec<_>>());
        println!("recovered {mode} exactly once");
    }
}
