use super::support::*;
use crate::browser::model::DownloadState;
use std::fs;

#[test]
fn unsafe_filename_and_stale_replacement_require_distinct_user_decisions() {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let h = Harness::new();
            let dir = tempfile::tempdir().unwrap();
            let body = vec![1; 16];
            let server = TestServer::start(body.clone());
            let url = server.url("/download");
            let o = h.make_offer(&url, "package.exe");
            let path = dir.path().join("renamed.bin");
            fs::write(&path, b"original").unwrap();
            let id = h
                .manager
                .choose_with_outcome(&o.offer_id, path.to_str(), true)
                .unwrap()
                .decision_id
                .unwrap();
            assert_eq!(h.manager.snapshot().2[0].kind, "risk");
            assert!(h.manager.answer_with_outcome(&id, "overwrite").is_err());
            assert_eq!(server.request_count(), 0);
            let overwrite = h
                .manager
                .answer_with_outcome(&id, "allow-once")
                .unwrap()
                .decision_id
                .unwrap();
            assert_ne!(overwrite, id);
            assert!(h.manager.answer_with_outcome(&id, "allow-once").is_err());
            fs::write(&path, b"changed after confirmation appeared").unwrap();
            let refreshed = h
                .manager
                .answer_with_outcome(&overwrite, "overwrite")
                .unwrap()
                .decision_id
                .unwrap();
            assert_ne!(refreshed, overwrite);
            assert_eq!(
                h.manager.snapshot().2[0].message_code.as_deref(),
                Some("target-changed")
            );
            let risk = h
                .manager
                .answer_with_outcome(&refreshed, "overwrite")
                .unwrap()
                .decision_id
                .unwrap();
            assert_eq!(h.manager.snapshot().2[0].kind, "risk");
            h.manager.answer_with_outcome(&risk, "cancel").unwrap();
            assert!(h.manager.snapshot().0.is_empty());
            assert_eq!(server.request_count(), 0);
            assert_eq!(
                fs::read(path).unwrap(),
                b"changed after confirmation appeared"
            );
        });
}
#[test]
fn keeping_both_preserves_the_existing_file_and_chooses_an_unused_sibling() {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let h = Harness::new();
            let dir = tempfile::tempdir().unwrap();
            let body = vec![3; 128];
            let server = TestServer::start(body.clone());
            let o = h.make_offer(&server.url("/report.bin"), "report.bin");
            let path = dir.path().join("report.bin");
            fs::write(&path, b"old").unwrap();
            fs::write(dir.path().join("report (2).bin"), b"also old").unwrap();
            let first = h.choose(&o.offer_id, &path, false).decision_id.unwrap();
            h.manager.answer_with_outcome(&first, "keep").unwrap();
            assert!(h.manager.snapshot().2.is_empty() && !h.manager.snapshot().1.is_empty());
            let second = h.choose(&o.offer_id, &path, false).decision_id.unwrap();
            let id = h
                .manager
                .answer_with_outcome(&second, "keep-both")
                .unwrap()
                .task_id
                .unwrap();
            h.wait_state(&id, DownloadState::Completed, WAIT).await;
            assert_eq!(fs::read(path).unwrap(), b"old");
            assert_eq!(
                fs::read(dir.path().join("report (2).bin")).unwrap(),
                b"also old"
            );
            assert_eq!(fs::read(dir.path().join("report (3).bin")).unwrap(), body);
        });
}
