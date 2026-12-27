//! Bounded admission metadata from the engine's real first request. The body
//! and subsequent HTTP framing remain owned by Hyper.
pub struct IncomingHead {
    pub method: String,
    pub target: String,
    pub proxy_authorization: Option<String>,
}
pub fn read_admission(raw: &[u8]) -> Option<IncomingHead> {
    if raw.len() > 64 * 1024 || !raw.ends_with(b"\r\n\r\n") {
        return None;
    }
    let mut headers = [httparse::EMPTY_HEADER; 100];
    let mut req = httparse::Request::new(&mut headers);
    if req.parse(raw).ok()? != httparse::Status::Complete(raw.len())
        || !matches!(req.version, Some(0 | 1))
    {
        return None;
    }
    let mut auth = req
        .headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case("proxy-authorization"));
    let credential = match auth.next() {
        Some(h) => Some(std::str::from_utf8(h.value).ok()?.to_owned()),
        None => None,
    };
    if auth.next().is_some() {
        return None;
    }
    Some(IncomingHead {
        method: req.method?.to_owned(),
        target: req.path?.to_owned(),
        proxy_authorization: credential,
    })
}
