//! Shift-click on a same-origin download anchor explicitly requests an
//! anonymous Core GET. WebKit's default action has already been cancelled.
//! No other native download can enter this path or lend it response facts.
use super::super::PlatformInner;
use super::download::{origin_valid, view_origin};
use crate::browser::download::classify::{self, DownloadMetadata, DownloadPlan, InterceptionFacts};
use crate::browser::download::http;
use crate::browser::download::origin::NativeDownloadBinding;
use crate::browser::driver::DriverEvent;
use crate::browser::model::DownloadTransport;
use crate::browser::network::ResolvedEgress;
use crate::browser::platform::decide;
use reqwest::header;
use std::sync::Arc;
use std::time::Duration;
use taomni_browser_routing::address_space::{Space, target};
use webkit2gtk::*;

static PENDING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

fn candidate(raw: &str) -> Option<String> {
    let url = classify::normalized_url_key(raw)?;
    let parsed = url::Url::parse(&url).ok()?;
    (target(&parsed) == Space::Loopback
        && !classify::one_time_url(&url)
        && !classify::login_like_url(&url))
    .then_some(url)
}

fn direct(inner: &PlatformInner) -> Option<ResolvedEgress> {
    let state = inner.route.lock().ok()?;
    let route = state.direct_route.as_ref()?;
    (state.configured
        && !state.blocked
        && state.proxy_url.is_none()
        && route.is_direct()
        && state.route_key.as_ref() == Some(&NativeDownloadBinding::route_key(route)))
    .then(|| route.clone())
}

async fn anonymous(manager: &CookieManager, url: &str) -> bool {
    glib::future_with_timeout(Duration::from_secs(3), manager.cookies_future(url))
        .await
        .is_ok_and(|r| r.is_ok_and(|cookies| cookies.is_empty()))
}

pub(super) fn start(view: &WebView, inner: &Arc<PlatformInner>, tab: &str, href: String) {
    let Some((tab_id, origin)) = view_origin(inner, view) else {
        return;
    };
    if tab_id != tab {
        return;
    }
    let manager = view.website_data_manager().and_then(|m| m.cookie_manager());
    let inner = inner.clone();
    glib::MainContext::default().spawn_local(async move {
        let valid = || origin_valid(&inner, &tab_id, &origin) && inner.admit_sandbox().is_ok();
        let run = async {
            let _slot = PENDING.try_acquire().ok()?;
            let url = candidate(&href)?;
            let manager = manager?;
            if !valid() || !anonymous(&manager, &url).await || !valid() {
                return None;
            }
            let route = direct(&inner)?;
            let worker_url = url.clone();
            let worker_inner = inner.clone();
            let lease = origin.clone();
            let mut task = tauri::async_runtime::spawn(async move {
                inspect(&route, worker_url, || {
                    lease.download_live() && direct(&worker_inner).as_ref() == Some(&route)
                })
                .await
            });
            let offer = loop {
                tokio::select! {
                    result = &mut task => break result.ok()?.ok()?,
                    _ = glib::timeout_future(Duration::from_millis(50)) => {
                        if !valid() {
                            task.abort();
                            return None;
                        }
                    }
                }
            };
            // Recheck the exact profile after the response. Never retry via
            // WebKit if the independent request fails or identity changes.
            if !valid() || !anonymous(&manager, &url).await {
                return None;
            }
            Some(offer)
        }
        .await;
        if !valid() {
            return;
        }
        let event = match run {
            Some((facts, name)) => DriverEvent::DownloadRequested {
                tab_id,
                method: facts.method,
                url: facts.url,
                suggested_name: name,
                size: facts.size,
                mime: facts.mime,
                etag: facts.etag,
                last_modified: facts.last_modified,
                digest_sha256: facts.digest_sha256,
                transport: DownloadTransport::ManagedGet,
                final_url: facts.final_url,
                status: facts.status,
                engine_transfer_id: None,
            },
            None => DriverEvent::DownloadRejected {
                tab_id,
                url: href,
                reason: "unsupported-response".into(),
            },
        };
        inner.emit(origin.wrap_download(event));
    });
}

type Offer = (classify::DownloadEventFacts, String);

async fn inspect(
    route: &ResolvedEgress,
    url: String,
    live: impl Fn() -> bool,
) -> Result<Offer, ()> {
    if !route.is_direct() || candidate(&url).as_deref() != Some(&url) {
        return Err(());
    }
    // This fresh client has no cookie store, ambient proxies, credentials or
    // redirect following. Bind evidence to the response of this exact request.
    let (client, _) = http::build_client(route, true).map_err(|_| ())?;
    let request = client
        .get(&url)
        .header(header::ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| ())?;
    let mut facts = InterceptionFacts {
        method: Some(request.method().to_string()),
        request_url: request.url().to_string(),
        request_has_credentials: [
            header::COOKIE,
            header::AUTHORIZATION,
            header::PROXY_AUTHORIZATION,
        ]
        .iter()
        .any(|key| request.headers().contains_key(key)),
        ..Default::default()
    };
    if facts.request_has_credentials || !live() {
        return Err(());
    }
    let response = client.execute(request).await.map_err(|_| ())?;
    let headers = response.headers();
    let meta = http::read_headers(headers);
    let disposition = headers
        .get(header::CONTENT_DISPOSITION)
        .and_then(|s| s.to_str().ok())
        .ok_or(())?;
    let mut fields = disposition.split(';').map(str::trim);
    if !fields
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("attachment"))
        || meta.content_encoding.is_some()
        || headers.contains_key(header::CONTENT_RANGE)
        || headers.contains_key(header::WWW_AUTHENTICATE)
    {
        return Err(());
    }
    let filename = fields.find_map(|field| {
        let (name, value) = field.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("filename")
            .then(|| value.trim().trim_matches('"'))
    });
    facts.final_url = Some(response.url().to_string());
    facts.status = Some(response.status().as_u16());
    facts.content_type = meta.content_type;
    facts.response_sets_cookie = headers.contains_key(header::SET_COOKIE);
    facts.has_content_disposition = true;
    let metadata = DownloadMetadata {
        etag: meta.etag,
        last_modified: meta.last_modified,
        digest_sha256: meta.digest_sha256.map_err(|_| ())?,
        size: http::content_length(headers),
    };
    match classify::plan_with_chain_evidence(&facts, Some(false), &metadata, false, true) {
        DownloadPlan::ManagedGet(event) => Ok((event, decide::download_file_name(filename, &url))),
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_and_login_links_never_start_anonymous_intake() {
        for url in [
            "https://example.org/path",
            "http://localhost/login",
            "http://localhost/auth/file",
            "http://localhost/a?token=test",
            "http://user@localhost/file",
            "file:///tmp/file",
        ] {
            assert!(candidate(url).is_none(), "{url}");
        }
        assert_eq!(
            candidate("http://127.0.0.1/download#frag").as_deref(),
            Some("http://127.0.0.1/download")
        );
    }
}
