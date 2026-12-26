//! Keep WebView2 environment retirement separate from destructive site-data clear.
//! A native environment can still own storage after its last tab has closed.
pub(super) fn needs_ui_drain(views: usize, ui_thread: u32, cached: Option<bool>) -> bool {
    views != 0 || ui_thread != 0 || cached != Some(false)
}

pub(super) fn drain_in_order<T>(
    views: Vec<T>,
    mut close: impl FnMut(T) -> bool,
    release: impl FnOnce(),
) -> bool {
    let mut complete = true;
    for view in views {
        if !close(view) {
            complete = false;
        }
    }
    release();
    complete
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn cached_idle_and_ambiguous_state_do_not_skip_the_ui_thread() {
        assert!(!needs_ui_drain(0, 0, Some(false)));
        assert!(needs_ui_drain(0, 1, Some(false)));
        assert!(needs_ui_drain(0, 0, Some(true)));
        assert!(needs_ui_drain(0, 0, None));
        assert!(needs_ui_drain(1, 0, Some(false)));
    }

    #[test]
    fn every_original_controller_closes_before_its_environment_even_after_a_failure() {
        let action = RefCell::new(Vec::new());
        let ok = drain_in_order(
            vec![1, 2, 3],
            |n| {
                action.borrow_mut().push(n);
                n != 2
            },
            || action.borrow_mut().push(4),
        );
        assert!(!ok);
        assert_eq!(action.into_inner(), [1, 2, 3, 4]);
    }

    #[test]
    fn owned_environment_is_released_even_without_a_controller() {
        let mut retired = 0;
        assert!(drain_in_order(
            Vec::<()>::new(),
            |_| panic!("no controller"),
            || retired += 1
        ));
        assert_eq!(retired, 1);
    }
}
