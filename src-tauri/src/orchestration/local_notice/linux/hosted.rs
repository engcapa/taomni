//! Dedicated, opt-in evidence on a disposable Linux desktop. Requires an
//! already-running local session broker and notification daemon. No new daemon
//! is started. An actual WebView and a human observing the screen are separate
//! evidence gates. Never include this opt-in in an ordinary runner's unit job.
use super::*;

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted isolated Linux notification desktop only"]
async fn orchestration_native_owner_task_notice_confirms_only_daemon_acceptance() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert_eq!(
        std::env::var("TAOMNI_QA_APPLICATION_ID").as_deref(),
        Ok("com.taomni.app.qa")
    );
    assert_eq!(
        std::env::var("TAOMNI_QA_ISOLATED_NOTICE").as_deref(),
        Ok("disposable-user-desktop-v1")
    );
    let (_dir, c) = tests::fixture(StatusKind::Completed);
    let preview = tests::same_window(&c)
        .run(Command::Review {
            language: Language::English,
        })
        .await
        .unwrap();
    assert_eq!(preview["result"]["status"], "review");
    assert_eq!(preview["result"]["body"], "A task completed.");
    assert_eq!(preview["result"]["title"], "Taomni");
    let review = preview["result"]["review"].as_str().unwrap();
    let submit = || Command::Submit {
        review: review.into(),
        language: Language::English,
        confirmed: true,
    };
    let observed = tests::same_window(&c).run(submit()).await.unwrap();
    assert_eq!(observed["result"]["status"], "accepted");
    assert_eq!(observed["result"]["deliveryConfirmed"], false);
    assert!(tests::same_window(&c).run(submit()).await.is_err());
    let final_result = c.run(Command::Status {}).await.unwrap();
    assert_eq!(observed, final_result);
}
