//! One fixed HTTPS GET over the reviewed route. Do not resolve page URLs
//! supplied by a worker, redirect, send credentials or start a second fetch.
use super::{Failure, Input, MAX, Review, input};
use Failure::*;
use reqwest::{Request, StatusCode, header::*};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, Failure>;

pub(super) fn request(data: &Input, page: &super::Page) -> Result<Request> {
    data.check().map_err(|_| Revoked)?;
    let req = data
        .route
        .client
        .get(&page.url)
        .header(ACCEPT, "text/html")
        .header(ACCEPT_ENCODING, "identity")
        .header(CACHE_CONTROL, "no-cache, no-store")
        .header(USER_AGENT, "Taomni-Document-Reader/1")
        .build()
        .map_err(|_| Route)?;
    if req.url().as_str() != page.url
        || req.body().is_some()
        || [AUTHORIZATION, COOKIE, REFERER, ORIGIN]
            .iter()
            .any(|name| req.headers().contains_key(name))
    {
        return Err(Failed);
    }
    Ok(req)
}

fn single<'a>(headers: &'a HeaderMap, name: HeaderName) -> Result<Option<&'a str>> {
    let mut all = headers.get_all(name).iter();
    let value = all
        .next()
        .map(|v| v.to_str().map_err(|_| Failed))
        .transpose()?;
    if all.next().is_some() {
        return Err(Failed);
    }
    Ok(value)
}

fn length(status: StatusCode, headers: &HeaderMap) -> Result<Option<usize>> {
    if status != StatusCode::OK
        || [
            LOCATION,
            CONTENT_RANGE,
            CONTENT_DISPOSITION,
            SET_COOKIE,
            WWW_AUTHENTICATE,
            PROXY_AUTHENTICATE,
            UPGRADE,
        ]
        .iter()
        .any(|h| headers.contains_key(h))
        || single(headers, CONTENT_ENCODING)?.is_some_and(|v| !v.eq_ignore_ascii_case("identity"))
    {
        return Err(Failed);
    }
    let content = single(headers, CONTENT_TYPE)?.ok_or(Failed)?;
    let mut parts = content.split(';').map(str::trim);
    if !parts
        .next()
        .is_some_and(|v| v.eq_ignore_ascii_case("text/html"))
        || parts.next().is_some_and(|v| {
            !v.eq_ignore_ascii_case("charset=utf-8") && !v.eq_ignore_ascii_case("charset=\"utf-8\"")
        })
        || parts.next().is_some()
    {
        return Err(Failed);
    }
    match single(headers, CONTENT_LENGTH)? {
        None => Ok(None),
        Some(v) => {
            let n = v.parse::<usize>().map_err(|_| Failed)?;
            if !(1..=MAX).contains(&n)
                || v != n.to_string()
                || headers.contains_key(TRANSFER_ENCODING)
            {
                return Err(Failed);
            }
            Ok(Some(n))
        }
    }
}

fn append(out: &mut Vec<u8>, chunk: &[u8], expected: Option<usize>) -> Result<()> {
    if out.len().saturating_add(chunk.len()) > expected.unwrap_or(MAX).min(MAX) {
        return Err(Failed);
    }
    out.extend_from_slice(chunk);
    Ok(())
}

pub(super) async fn load(
    review: &Review,
    stop: &CancellationToken,
    proof: Option<&super::Proof>,
) -> Result<Zeroizing<Vec<u8>>> {
    let data = input(review)?;
    let page = data
        .destination(&review.token, proof)
        .map_err(|_| Revoked)?;
    let req = request(data, page)?;
    review.check().map_err(|_| Revoked)?;
    if stop.is_cancelled() {
        return Err(Cancelled);
    }
    let mut resp = data.route.client.execute(req).await.map_err(|_| Route)?;
    if resp.url().as_str() != page.url {
        return Err(Failed);
    }
    let expected = length(resp.status(), resp.headers())?;
    let mut body = Zeroizing::new(Vec::new());
    while let Some(chunk) = resp.chunk().await.map_err(|_| Route)? {
        if stop.is_cancelled() {
            return Err(Cancelled);
        }
        data.route.check().map_err(|_| Revoked)?;
        append(&mut body, &chunk, expected)?;
    }
    if body.is_empty()
        || expected.is_some_and(|n| n != body.len())
        || std::str::from_utf8(&body).is_err()
    {
        return Err(Failed);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r376_document_headers_deny_redirects_partial_attachments_state_and_ambiguous_lengths() {
        let mut headers = HeaderMap::new();
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=UTF-8"),
        );
        assert_eq!(length(StatusCode::OK, &headers), Ok(None));
        headers.insert(CONTENT_LENGTH, HeaderValue::from_static("123"));
        assert_eq!(length(StatusCode::OK, &headers), Ok(Some(123)));
        for status in [
            StatusCode::MOVED_PERMANENTLY,
            StatusCode::PARTIAL_CONTENT,
            StatusCode::FORBIDDEN,
        ] {
            assert_eq!(length(status, &headers), Err(Failed));
        }
        for (name, value) in [
            (CONTENT_ENCODING, "gzip"),
            (CONTENT_DISPOSITION, "attachment"),
            (CONTENT_RANGE, "text"),
            (LOCATION, "/other"),
            (SET_COOKIE, "private=1"),
            (CONTENT_TYPE, "text/html"),
            (CONTENT_LENGTH, "123"),
            (TRANSFER_ENCODING, "chunked"),
        ] {
            let mut bad = headers.clone();
            bad.append(name, HeaderValue::from_static(value));
            assert_eq!(length(StatusCode::OK, &bad), Err(Failed));
        }
        for value in ["0", "524289", "+1", "text", "999999999999999999999"] {
            headers.insert(CONTENT_LENGTH, HeaderValue::from_static(value));
            assert_eq!(length(StatusCode::OK, &headers), Err(Failed));
        }
        headers.remove(CONTENT_LENGTH);
        for value in [
            "text/html; charset=gbk",
            "application/xhtml+xml",
            "text/plain",
        ] {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static(value));
            assert_eq!(length(StatusCode::OK, &headers), Err(Failed));
        }
    }
    #[test]
    fn r376_missing_content_length_cannot_bypass_the_chunk_limit() {
        let mut out = vec![];
        append(&mut out, &[1, 2], Some(2)).unwrap();
        assert_eq!(append(&mut out, &[3], Some(2)), Err(Failed));
        assert_eq!(out, [1, 2]);
        append(&mut out, &vec![0; MAX - 2], None).unwrap();
        assert_eq!(append(&mut out, &[0], None), Err(Failed));
        assert_eq!(out.len(), MAX);
    }
}
