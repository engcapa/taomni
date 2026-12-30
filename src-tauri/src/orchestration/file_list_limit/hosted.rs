use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

#[tokio::test]
#[ignore = "Hosted Linux only with matching CLI and isolated UDS"]
async fn orchestration_native_file_list_restricts_the_exact_inventory_then_withdraws_only_listing()
{
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for change in [true, false] {
        let f = Data::new();
        let socket = Listener::start(&f.service).unwrap();
        let run = |path: &str| {
            let (code, result, error) = invoke_cli(
                &binary,
                Some(f.profile.path()),
                &["file-list", "--path", path],
                Some(&f.lease.token),
            );
            for secret in ["private-body", "credentials.json", "directory.access.v1"] {
                assert!(!result.to_string().contains(secret) && !error.contains(secret));
            }
            if code != 0 {
                assert!(!result.to_string().contains("release-note.txt"));
            }
            (code, result)
        };
        assert_eq!(run(".").0, 0);
        let (code, before) = run("manual");
        assert_eq!(code, 0);
        f.decide(f.scope("manual")).await;
        for path in [".", "manual/outside", "empty"] {
            assert_ne!(run(path).0, 0);
        }
        let (code, view) = run("manual");
        assert_eq!(code, 0);
        assert_eq!(view["result"]["entries"], before["result"]["entries"]);
        assert_ne!(view["result"]["review"], before["result"]["review"]);
        if change {
            sample(&f.root.join("manual/new-name.txt"));
            assert_ne!(run("manual").0, 0);
        }
        drop(f.decide(withdraw()).await);
        assert_ne!(run("manual").0, 0);
        assert_eq!(f.status().await["mode"], "withdrawn");
        assert_eq!(
            fs::read(f.root.join("manual/release-note.txt")).unwrap(),
            b"private-body"
        );
        let (code, _, _) = invoke_cli(
            &binary,
            Some(f.profile.path()),
            &["status"],
            Some(&f.lease.token),
        );
        assert_eq!(code, 0, "the Worker lease itself must remain usable");
        socket.stop();
        assert!(
            !f.profile
                .path()
                .join("orchestration.discovery.json")
                .exists()
        );
    }
}
