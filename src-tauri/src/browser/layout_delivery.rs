//! A sequence is acknowledged only after delivery. An undelivered measurement
//! must not make a window eligible to receive a transferred page.
#[derive(Debug, Clone)]
pub(crate) struct NativeLayout<R> {
    pub rect: R,
    pub visible: bool,
    pub seq: u64,
}

/// Keep the newest observed sequence, including a failed one, to stop a late
/// older show superseding a newer hide. On failure clear the measured area,
/// make a best-effort suppression, and return the original platform error.
pub(super) fn deliver<R, E>(
    stored: &mut Option<NativeLayout<R>>,
    next: NativeLayout<R>,
    empty: R,
    apply: impl FnOnce(&NativeLayout<R>) -> Result<(), E>,
    suppress: impl FnOnce(&NativeLayout<R>),
) -> Result<bool, E> {
    if next.seq <= stored.as_ref().map_or(0, |layout| layout.seq) {
        return Ok(false);
    }
    if let Err(error) = apply(&next) {
        let closed = NativeLayout {
            rect: empty,
            visible: false,
            seq: next.seq,
        };
        suppress(&closed);
        *stored = Some(closed);
        return Err(error);
    }
    *stored = Some(next);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(seq: u64, visible: bool, size: u32) -> NativeLayout<u32> {
        NativeLayout {
            rect: size,
            visible,
            seq,
        }
    }
    #[test]
    fn failed_show_or_hide_never_leaves_a_measured_transfer_target() {
        for visible in [true, false] {
            let mut slot = Some(frame(1, true, 640));
            let mut attempted_hide = false;
            let result = deliver(
                &mut slot,
                frame(3, visible, 820),
                0,
                |_| Err("original dispatch failed"),
                |closed| {
                    assert!(!closed.visible && closed.rect == 0 && closed.seq == 3);
                    attempted_hide = true;
                },
            );
            assert_eq!(result, Err("original dispatch failed"));
            assert!(attempted_hide);
            let last = slot.as_ref().unwrap();
            assert_eq!((last.seq, last.visible, last.rect), (3, false, 0));
            let stale: Result<_, ()> = deliver(
                &mut slot,
                frame(2, true, 400),
                0,
                |_| panic!("stale native mutation"),
                |_| panic!(),
            );
            assert_eq!(stale, Ok(false));
            assert_eq!(slot.as_ref().unwrap().rect, 0);
        }
    }
    #[test]
    fn fresh_measurement_recovers_without_replaying_old_shows_or_hiding_other_windows() {
        let mut slot = None;
        assert_eq!(
            deliver(
                &mut slot,
                frame(1, true, 300),
                0,
                |_| Err("view not ready"),
                |_| {}
            ),
            Err("view not ready")
        );
        let result: Result<_, ()> = deliver(
            &mut slot,
            frame(2, false, 650),
            0,
            |f| {
                assert!(!f.visible && f.rect == 650);
                Ok(())
            },
            |_| panic!(),
        );
        assert_eq!(result, Ok(true));
        let repeated: Result<_, ()> = deliver(
            &mut slot,
            frame(2, true, 720),
            0,
            |_| panic!("duplicate"),
            |_| panic!(),
        );
        assert_eq!(repeated, Ok(false));
        assert_eq!(
            (slot.as_ref().unwrap().visible, slot.as_ref().unwrap().rect),
            (false, 650)
        );
    }
}
