//! Only an empty, operation-bound request can leave the desktop. Do not
//! follow a link, retry a POST or interpret arbitrary service error bodies.
use super::super::verified_http::unique;
use super::{Failure, Observation, Target, approved, binding};
use Failure::{Revoked, Unconfirmed};
use axum::body::Body;
use hyper::{HeaderMap, Method, Request, StatusCode, Version, header::HeaderValue};
use zeroize::Zeroizing;

use super::PATH;
const MIME: &str = "application/vnd.taomni.hbase-flags.v2";
const LIMIT: usize = 176;

pub(super) fn request(
    t: &Target,
    id: &str,
    token: &str,
    stop: bool,
) -> Result<Request<Body>, Failure> {
    let pin = approved(t)?;
    if !binding::matches(pin, token)
        || !super::uuid(id)
        || id == pin.cluster_id
        || id.replace('-', "") == pin.service_id
    {
        return Err(Revoked);
    }
    let raw = Zeroizing::new(format!("Bearer {token}"));
    let mut grant = HeaderValue::from_str(&raw).map_err(|_| Revoked)?;
    grant.set_sensitive(true);
    Request::builder()
        .method(if stop { Method::DELETE } else { Method::POST })
        .uri(PATH)
        .header("Host", format!("{}:{}", t.host, t.port))
        .header("Authorization", grant)
        .header("Accept", MIME)
        .header("Cache-Control", "no-store")
        .header("Content-Length", "0")
        .header("X-Taomni-Service", &pin.service_id)
        .header("X-Taomni-Operation", id)
        .header("X-Taomni-Target", t.digest())
        .header("X-Taomni-Scope", pin.digest(t))
        .body(Body::empty())
        .map_err(|_| Revoked)
}

pub(super) fn headers(
    status: StatusCode,
    v: Version,
    h: &HeaderMap,
    stop: bool,
) -> Result<usize, Failure> {
    if v != Version::HTTP_11
        || unique(h, "cache-control") != Some("no-store")
        || h.keys().any(|key| {
            !matches!(
                key.as_str(),
                "date"
                    | "server"
                    | "content-length"
                    | "content-type"
                    | "cache-control"
                    | "connection"
                    | "strict-transport-security"
                    | "x-content-type-options"
            ) || unique(h, key.as_str()).is_none()
        })
    {
        return Err(Unconfirmed);
    }
    if stop {
        if status == StatusCode::NO_CONTENT
            && !h.contains_key("content-length")
            && !h.contains_key("content-type")
        {
            return Ok(0);
        }
        return Err(Unconfirmed);
    }
    if status != StatusCode::OK || unique(h, "content-type") != Some(MIME) {
        return Err(Unconfirmed);
    }
    let raw = unique(h, "content-length").ok_or(Unconfirmed)?;
    raw.parse::<usize>()
        .ok()
        .filter(|x| (1..=LIMIT).contains(x) && x.to_string() == raw)
        .ok_or(Unconfirmed)
}

pub(super) fn result(
    t: &Target,
    ticket: &str,
    id: &str,
    length: usize,
    bytes: &[u8],
) -> Result<Observation, Failure> {
    let pin = approved(t)?;
    if bytes.len() != length || length > LIMIT || !super::uuid(id) {
        return Err(Unconfirmed);
    }
    let prefix = format!("{id} {} {} ", t.digest(), pin.digest(t));
    let bits = bytes
        .strip_prefix(prefix.as_bytes())
        .and_then(|v| v.strip_suffix(b"\n"))
        .ok_or(Unconfirmed)?;
    Observation::checked(ticket, t, id, bits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const ID: &str = "416a337e-4cd6-4002-9bda-ac1b1720e2bd";
    const SCOPE: &str = "6d05ba33f374c9707de2b6413a613fd45b25b18be9462b6ceb2dde2655e66e63";

    fn target() -> Target {
        serde_json::from_value(super::super::example()).unwrap()
    }

    #[test]
    fn r1146_flags_bind_the_operator_digest_and_hide_all_selectors_from_the_wire() {
        let row = target();
        assert_eq!(row.preview()["scopeSha256"], SCOPE);
        for cancel in [true, false] {
            let req = request(&row, ID, &"a".repeat(64), cancel).unwrap();
            assert_eq!(req.uri(), PATH);
            assert_eq!(
                req.method(),
                if cancel {
                    &Method::DELETE
                } else {
                    &Method::POST
                }
            );
            assert_eq!(req.headers().len(), 9);
            assert_eq!(req.headers()["x-taomni-scope"], SCOPE);
            assert_eq!(req.headers()["x-taomni-operation"], ID);
            assert_eq!(req.headers()["x-taomni-target"], row.digest().as_str());
            assert!(req.headers()["authorization"].is_sensitive());
            let raw = format!("{req:?}");
            for field in [
                "flag_alpha",
                "hb_watch",
                "public_qa",
                "flags_demo",
                "status_tests",
                &"a".repeat(64),
            ] {
                assert!(!raw.contains(field));
            }
        }
        for bad in [
            "x".to_owned(),
            "a".repeat(63),
            "b".repeat(64),
            "0".repeat(64),
        ] {
            assert!(request(&row, ID, &bad, false).is_err());
        }
        let p = approved(&row).unwrap();
        assert!(request(&row, &p.cluster_id, &"a".repeat(64), false).is_err());
        assert!(request(&row, &ID.to_uppercase(), &"a".repeat(64), true).is_err());
    }
    #[test]
    fn r1146_flags_full_reply_binds_the_original_order_version_and_operation() {
        let row = target();
        let prefix = format!("{ID} {} {SCOPE} ", row.digest());
        let exact = format!("{prefix}10\n");
        let parse = |s: &str| result(&row, "open", ID, s.len(), s.as_bytes());
        let good = parse(&exact).unwrap();
        assert_eq!(
            good.response(&row, ID).unwrap(),
            json!({"action":"hbase.get_flags","operationId":ID,"flags":[{"name":"status_build","value":true},{"name":"status_tests","value":false}]})
        );
        let mut reordered = super::super::example();
        reordered["hbaseFlags"]["cells"]
            .as_array_mut()
            .unwrap()
            .reverse();
        let other: Target = serde_json::from_value(reordered).unwrap();
        assert_ne!(row.digest(), other.digest());
        assert_ne!(row.preview()["scopeSha256"], other.preview()["scopeSha256"]);
        assert!(result(&other, "open", ID, exact.len(), exact.as_bytes()).is_err());
        assert!(good.response(&other, ID).is_err());
        assert!(good.response(&row, &ID.to_uppercase()).is_err());
        assert!(result(&row, "", ID, exact.len(), exact.as_bytes()).is_err());
        assert!(result(&row, "open", ID, exact.len() + 1, exact.as_bytes()).is_err());
        assert!(parse(&exact.replace(SCOPE, &"f".repeat(64))).is_err());
        assert!(parse(&exact.replace(&row.digest(), &"f".repeat(64))).is_err());
        assert!(parse(&exact.replace(ID, &ID.to_uppercase())).is_err());
        for invalid in [
            "",
            "10",
            "1\n",
            "true,false\n",
            "100\n",
            "1x\n",
            "10\r\n",
            "10\n\n",
            "10\nextra",
        ] {
            assert!(parse(&format!("{prefix}{invalid}")).is_err());
        }
    }
    #[test]
    fn r1146_flags_headers_reject_redirects_duplicate_lengths_and_cancel_body_confusion() {
        let mut h = HeaderMap::new();
        h.insert("cache-control", HeaderValue::from_static("no-store"));
        assert_eq!(
            headers(StatusCode::NO_CONTENT, Version::HTTP_11, &h, true),
            Ok(0)
        );
        assert!(headers(StatusCode::NO_CONTENT, Version::HTTP_11, &h, false).is_err());
        h.insert("content-length", HeaderValue::from_static("170"));
        h.insert("content-type", HeaderValue::from_static(MIME));
        let check = |map: &HeaderMap| headers(StatusCode::OK, Version::HTTP_11, map, false);
        assert_eq!(check(&h), Ok(170));
        assert!(headers(StatusCode::NO_CONTENT, Version::HTTP_11, &h, true).is_err());
        assert!(headers(StatusCode::FOUND, Version::HTTP_11, &h, false).is_err());
        assert!(headers(StatusCode::OK, Version::HTTP_10, &h, false).is_err());
        for k in [
            "content-length",
            "location",
            "transfer-encoding",
            "content-encoding",
            "set-cookie",
            "content-type",
        ] {
            let mut other = h.clone();
            other.append(k, HeaderValue::from_static("170"));
            assert!(check(&other).is_err());
        }
        for bad in ["0", "0170", "177", "-1"] {
            h.insert("content-length", HeaderValue::from_static(bad));
            assert!(check(&h).is_err());
        }
    }
}
