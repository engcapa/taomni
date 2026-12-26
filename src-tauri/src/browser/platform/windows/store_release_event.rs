//! Subscribe to the public exit event of one already-owned site environment.
//! All COM references and event tokens stay on the registering UI apartment.
use super::super::windows_release::{StoreRelease, original_exit};
use std::{cell::Cell, num::NonZeroU32};
use tokio::sync::oneshot;
use webview2_com::{
    BrowserProcessExitedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_BROWSER_PROCESS_EXIT_KIND_FAILED,
        COREWEBVIEW2_BROWSER_PROCESS_EXIT_KIND_NORMAL, ICoreWebView2, ICoreWebView2_2,
        ICoreWebView2Environment, ICoreWebView2Environment5,
    },
};
use windows::core::{IUnknown, Interface};

pub(super) struct Subscription {
    environment: ICoreWebView2Environment5,
    token: i64,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // No app or renderer can supply this registration or its event token.
        let _ = unsafe { self.environment.remove_BrowserProcessExited(self.token) };
    }
}

pub(super) fn subscribe(
    environment: &ICoreWebView2Environment,
    original_view: &ICoreWebView2,
) -> Option<(Subscription, oneshot::Receiver<StoreRelease>)> {
    let actual_environment = unsafe {
        original_view
            .cast::<ICoreWebView2_2>()
            .ok()?
            .Environment()
            .ok()?
    };
    let identity = environment.cast::<IUnknown>().ok()?;
    if actual_environment.cast::<IUnknown>().ok()?.as_raw() != identity.as_raw() {
        return None;
    }
    let mut pid = 0;
    unsafe {
        original_view.BrowserProcessId(&mut pid).ok()?;
    }
    let original = NonZeroU32::new(pid)?;
    let environment5 = environment.cast::<ICoreWebView2Environment5>().ok()?;
    let (sender, receiver) = oneshot::channel();
    let sender = Cell::new(Some(sender));
    let handler = BrowserProcessExitedEventHandler::create(Box::new(move |source, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let same = source
            .and_then(|s| s.cast::<IUnknown>().ok())
            .is_some_and(|s| s.as_raw() == identity.as_raw());
        let mut reported = 0;
        let mut kind = COREWEBVIEW2_BROWSER_PROCESS_EXIT_KIND_FAILED;
        let reported = unsafe { args.BrowserProcessId(&mut reported) }
            .ok()
            .map(|()| reported);
        let normal = unsafe { args.BrowserProcessExitKind(&mut kind) }
            .ok()
            .and_then(|()| {
                if kind == COREWEBVIEW2_BROWSER_PROCESS_EXIT_KIND_NORMAL {
                    Some(true)
                } else if kind == COREWEBVIEW2_BROWSER_PROCESS_EXIT_KIND_FAILED {
                    Some(false)
                } else {
                    None
                }
            });
        if let Some(signal) = original_exit(original, same, reported, normal)
            && let Some(sender) = sender.take()
        {
            let _ = sender.send(signal);
        }
        Ok(())
    }));
    let mut token = 0;
    unsafe {
        environment5
            .add_BrowserProcessExited(&handler, &mut token)
            .ok()?;
    }
    Some((
        Subscription {
            environment: environment5,
            token,
        },
        receiver,
    ))
}
