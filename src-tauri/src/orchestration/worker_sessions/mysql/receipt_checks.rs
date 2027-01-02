//! Local receipt tests: no protocol connection, server or credential.
use super::*;
use crate::orchestration::worker_sessions::Operation;
use std::{
    cell::Cell,
    future::{Future, poll_fn},
    pin::pin,
    task::Poll,
};

pub(in super::super) async fn no_automatic_control(op: &Operation, elapsed: bool) {
    let calls = Cell::new(0);
    let first = Cell::new(true);
    let offered = async {
        if elapsed {
            // The production read watchdog expires first. Ordinary rows
            // returned later are not a remote cancellation confirmation.
            tokio::time::sleep(Duration::from_millis(4100)).await;
        } else {
            poll_fn(|cx| {
                if first.replace(false) {
                    op.cancel();
                    cx.waker().wake_by_ref();
                    Poll::Pending
                } else {
                    Poll::Ready(())
                }
            })
            .await;
        }
        Ok(Vec::new())
    };
    let result = watch_query(&op.approval, &op.stop, offered, async {
        calls.set(calls.get() + 1);
        Ok(())
    })
    .await;
    assert!(matches!(result, Err(Revoked)));
    assert_eq!(
        calls.get(),
        0,
        "no second control channel on generic stop or timeout"
    );
}

pub(in super::super) async fn refused_after_yield(op: &Operation, retire: impl FnOnce()) {
    let polls = Cell::new(0);
    let offered = poll_fn(|_| {
        polls.set(polls.get() + 1);
        if polls.get() == 1 {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    });
    let mut pending = pin!(admission::pending(&op.approval, Phase::Read, offered));
    poll_fn(|cx| {
        assert!(pending.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    assert_eq!(polls.get(), 1);
    retire(); // no gate or DB locks are held across the pending interval
    assert!(matches!(pending.await, Err(Revoked)));
    assert_eq!(polls.get(), 1, "no transport poll after revocation");
}
