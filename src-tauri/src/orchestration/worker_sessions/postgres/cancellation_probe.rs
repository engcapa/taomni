//! Hosted only: the original TLS query must report server cancellation after
//! the separate CancelRequest. A vault lock may not start another login.
use super::*;

pub(in crate::orchestration::worker_sessions) async fn check(
    active: &super::super::Operation,
    interrupt: impl FnOnce() + Send + 'static,
) {
    let review = &active.approval;
    let (mut client, mut driver) = connect(review).await.unwrap();
    let tx = client
        .build_transaction()
        .read_only(true)
        .start()
        .await
        .unwrap();
    let token = active.stop.clone();
    let stop = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(350)).await;
        interrupt();
    });
    let before = std::time::Instant::now();
    let outcome = query(&tx, review, "SELECT pg_catalog.pg_sleep(7)", &[], &token).await;
    stop.await.unwrap();
    assert!(token.is_cancelled());
    assert!(matches!(outcome, Err(Failure::Cancelled)));
    assert!(
        before.elapsed() < Duration::from_millis(2800),
        "the statement timeout is not a cancellation receipt"
    );
    tx.rollback().await.unwrap();
    drop(client);
    assert!(matches!(
        timeout(Duration::from_secs(2), &mut driver.0).await,
        Ok(Ok(true))
    ));
}
