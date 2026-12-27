//! Binding proof from the *actual* controller before its first navigation.
//! Use only public WebView2 properties and compare opaque UTF-16 values in
//! memory. Never log/open a reported folder or inspect cookies to prove it.
use super::super::windows_store::{expected_profile_mode, same_owned_directory};
use crate::browser::model::BrowserError;
use std::{os::windows::ffi::OsStrExt, path::Path};
use webview2_com::{
    CoTaskMemPWSTR,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2_2, ICoreWebView2_13, ICoreWebView2Environment,
        ICoreWebView2Environment7,
    },
};
use windows::core::{BOOL, Interface, PWSTR};

pub(super) fn check_environment(
    environment: &ICoreWebView2Environment,
    expected: &Path,
) -> Result<(), BrowserError> {
    let unavailable = || BrowserError::storage("site-store-unverified");
    let env = environment
        .cast::<ICoreWebView2Environment7>()
        .map_err(|_| unavailable())?;
    let mut reported = PWSTR::null();
    let result = unsafe { env.UserDataFolder(&mut reported) };
    // Own the SDK allocation on every return path (including a failed getter).
    let allocation = CoTaskMemPWSTR::from(reported);
    result.map_err(|_| unavailable())?;
    if reported.is_null() {
        return Err(unavailable());
    }
    let borrowed = allocation.as_ref();
    // SAFETY: the SDK returned a null-terminated allocated path on success;
    // `allocation` owns that string for the entire comparison.
    let actual = unsafe { borrowed.as_pcwstr().as_wide() };
    let wanted: Vec<_> = expected.as_os_str().encode_wide().collect();
    if same_owned_directory(&wanted, actual) {
        Ok(())
    } else {
        Err(BrowserError::storage("site-store-mismatch"))
    }
}

pub(super) fn check_view(
    webview: &ICoreWebView2,
    expected: &Path,
    private: bool,
) -> Result<(), BrowserError> {
    let unavailable = || BrowserError::storage("site-profile-unverified");
    let env = unsafe {
        webview
            .cast::<ICoreWebView2_2>()
            .and_then(|view| view.Environment())
    }
    .map_err(|_| unavailable())?;
    check_environment(&env, expected)?;
    let profile = unsafe {
        webview
            .cast::<ICoreWebView2_13>()
            .and_then(|view| view.Profile())
    }
    .map_err(|_| unavailable())?;
    let mut mode = BOOL::default();
    let actual = unsafe { profile.IsInPrivateModeEnabled(&mut mode) }
        .ok()
        .map(|()| mode.as_bool());
    if actual.is_none() {
        return Err(unavailable());
    }
    if expected_profile_mode(private, actual) {
        Ok(())
    } else {
        Err(BrowserError::storage("site-profile-mismatch"))
    }
}
