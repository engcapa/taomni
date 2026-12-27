//! Only an exit from the original site environment and original browser process
//! can acknowledge the release. It never says cookies were written or survived.
use std::{num::NonZeroU32, time::Duration};
use tokio::sync::oneshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreRelease {
    Normal,
    Failed,
    Unconfirmed,
}

pub(crate) fn original_exit(
    original: NonZeroU32,
    same_environment: bool,
    reported: Option<u32>,
    normal_exit: Option<bool>,
) -> Option<StoreRelease> {
    if !same_environment || reported.and_then(NonZeroU32::new) != Some(original) {
        return None;
    }
    normal_exit.map(|normal| {
        if normal {
            StoreRelease::Normal
        } else {
            StoreRelease::Failed
        }
    })
}

pub(crate) async fn wait_for_original(
    receiver: oneshot::Receiver<StoreRelease>,
    bound: Duration,
) -> StoreRelease {
    match tokio::time::timeout(bound, receiver).await {
        Ok(Ok(result)) => result,
        _ => StoreRelease::Unconfirmed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_matching_process_and_environment_can_declare_normal_release() {
        let original = NonZeroU32::new(19).unwrap();
        assert_eq!(
            original_exit(original, true, Some(19), Some(true)),
            Some(StoreRelease::Normal)
        );
        assert_eq!(
            original_exit(original, true, Some(19), Some(false)),
            Some(StoreRelease::Failed)
        );
        assert_eq!(original_exit(original, true, Some(19), None), None);
        for reported in [None, Some(0), Some(18)] {
            assert_eq!(original_exit(original, true, reported, Some(true)), None);
        }
        assert_eq!(original_exit(original, false, Some(19), Some(true)), None);
    }

    #[tokio::test]
    async fn finished_failed_closed_and_timed_out_are_distinct() {
        for signal in [StoreRelease::Normal, StoreRelease::Failed] {
            let (send, receive) = oneshot::channel();
            send.send(signal).unwrap();
            assert_eq!(
                wait_for_original(receive, Duration::from_secs(1)).await,
                signal
            );
        }
        let (send, receive) = oneshot::channel();
        drop(send);
        assert_eq!(
            wait_for_original(receive, Duration::from_secs(1)).await,
            StoreRelease::Unconfirmed
        );
        let (_open, receive) = oneshot::channel();
        assert_eq!(
            wait_for_original(receive, Duration::ZERO).await,
            StoreRelease::Unconfirmed
        );
    }
}
