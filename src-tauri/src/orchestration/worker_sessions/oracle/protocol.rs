//! Only an empty, operation-bound request can leave the desktop. Do not
//! follow a link, retry a POST or interpret arbitrary service error bodies.
use super::super::verified_http::unique;
use super::{Failure, Observation, Pin, Target, approved, binding};
use Failure::{Permissions, Revoked, Unconfirmed};
use axum::body::Body;
use hyper::{HeaderMap, Method, Request, StatusCode, Version, header::HeaderValue};
use serde::Deserialize;
use zeroize::Zeroizing;

const ENDPOINT: &str = "/taomni/oracle/v1/columns";
const MIME: &str = "application/vnd.taomni.oracle-columns.v1+json";
const LIMIT: usize = 12288;

pub(super) fn request(
    t: &Target,
    id: &str,
    token: &str,
    stop: bool,
) -> Result<Request<Body>, Failure> {
    let pin = approved(t)?;
    if !binding::matches(pin, token)
        || !uuid::Uuid::parse_str(id).is_ok_and(|v| {
            v.to_string() == id
                && v.get_version_num() == 4
                && v.get_variant() == uuid::Variant::RFC4122
        })
        || id == pin.service_id
    {
        return Err(Revoked);
    }
    let raw = Zeroizing::new(format!("Bearer {token}"));
    let mut grant = HeaderValue::from_str(&raw).map_err(|_| Revoked)?;
    grant.set_sensitive(true);
    Request::builder()
        .method(if stop { Method::DELETE } else { Method::POST })
        .uri(ENDPOINT)
        .header("Host", format!("{}:{}", t.host, t.port))
        .header("Authorization", grant)
        .header("Accept", MIME)
        .header("Cache-Control", "no-store")
        .header("Content-Length", "0")
        .header("X-Taomni-Service", &pin.service_id)
        .header("X-Taomni-Operation", id)
        .header("X-Taomni-Target", t.digest())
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Receipt {
    operation_id: String,
    target_ref: String,
    service_id: String,
    driver: String,
    host: String,
    principal: String,
    database: String,
    schema: String,
    table: String,
    columns: Vec<String>,
    oracle: Pin,
    read_only_first: bool,
    direct_read_only: bool,
    checked_twice: bool,
    rolled_back: bool,
    closed: bool,
}
pub(super) fn result(
    t: &Target,
    ticket: &str,
    id: &str,
    length: usize,
    bytes: &[u8],
) -> Result<Observation, Failure> {
    let p = approved(t)?;
    if bytes.len() != length || length > LIMIT || bytes.first() != Some(&b'{') {
        return Err(Unconfirmed);
    }
    let r: Receipt = serde_json::from_slice(bytes).map_err(|_| Unconfirmed)?;
    if !r.closed
        || !r.rolled_back
        || !r.read_only_first
        || !r.checked_twice
        || !r.direct_read_only
        || r.operation_id != id
        || r.service_id != p.service_id
        || r.target_ref != t.digest()
        || r.driver != "python-oracledb/3.4.2"
    {
        return Err(Unconfirmed);
    }
    if r.host != t.host
        || r.principal != t.principal
        || r.database != t.database
        || r.schema != t.schema
        || r.table != t.table
        || r.columns != t.columns
        || &r.oracle != p
    {
        return Err(Permissions);
    }
    Observation::checked(ticket, t, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    const ID: &str = "33b9ce9a-c673-46ad-9669-36850157797e";
    fn target() -> Target {
        serde_json::from_value(super::super::example()).unwrap()
    }
    #[test]
    fn r1136_empty_bearer_posts_and_stops_bind_one_registered_service() {
        let t = target();
        let pin = approved(&t).unwrap();
        for stop in [true, false] {
            let req = request(&t, ID, &"a".repeat(64), stop).unwrap();
            assert_eq!(
                req.method(),
                if stop { Method::DELETE } else { Method::POST }
            );
            assert_eq!(req.uri().path_and_query().unwrap().as_str(), ENDPOINT);
            let h = req.headers();
            assert_eq!(h["x-taomni-target"], t.digest());
            assert_eq!(h["x-taomni-operation"], ID);
            assert_eq!(h["x-taomni-service"], pin.service_id);
            assert_eq!(h["host"], "oracle.invalid:9443");
            assert_eq!(h["content-length"], "0");
            assert!(h["authorization"].is_sensitive());
            assert_eq!(h["authorization"], format!("Bearer {}", "a".repeat(64)));
            assert!(!format!("{h:?}").contains(&"a".repeat(64)));
            for bad in ["", "db-password", &"b".repeat(64)] {
                assert!(request(&t, ID, bad, stop).is_err())
            }
            for bad in ["other", &pin.service_id, &ID.to_uppercase()] {
                assert!(request(&t, bad, &"a".repeat(64), stop).is_err())
            }
        }
    }
    #[test]
    fn r1136_https_no_redirect_content_negotiation_cookie_or_partial_ack() {
        let mut h = HeaderMap::new();
        h.insert("cache-control", "no-store".parse().unwrap());
        let check = |h: &HeaderMap, stop| {
            headers(
                if stop {
                    StatusCode::NO_CONTENT
                } else {
                    StatusCode::OK
                },
                Version::HTTP_11,
                h,
                stop,
            )
        };
        assert_eq!(check(&h, true).unwrap(), 0);
        h.insert("content-type", MIME.parse().unwrap());
        h.insert("content-length", "1012".parse().unwrap());
        assert!(check(&h, true).is_err());
        assert_eq!(check(&h, false).unwrap(), 1012);
        for key in [
            "location",
            "set-cookie",
            "content-type",
            "content-length",
            "transfer-encoding",
            "trailer",
            "content-encoding",
            "www-authenticate",
            "x-redirect",
            "cache-control",
        ] {
            let mut copy = h.clone();
            copy.append(key, "other".parse().unwrap());
            assert!(check(&copy, false).is_err());
        }
        for v in ["0", "01", "12289", "-1"] {
            let mut copy = h.clone();
            copy.insert("content-length", v.parse().unwrap());
            assert!(check(&copy, false).is_err());
        }
        assert!(headers(StatusCode::FOUND, Version::HTTP_11, &h, false).is_err());
        assert!(headers(StatusCode::OK, Version::HTTP_10, &h, false).is_err());
    }
    #[test]
    fn r1136_reply_is_exact_ordered_and_requires_two_closed_observations() {
        let t = target();
        let pin = approved(&t).unwrap();
        let body = json!({"operationId":ID,"targetRef":t.digest(),"serviceId":pin.service_id,"driver":"python-oracledb/3.4.2",
          "host":t.host,"principal":t.principal,"database":t.database,"schema":t.schema,"table":t.table,"columns":t.columns,"oracle":pin,
          "readOnlyFirst":true,"directReadOnly":true,"checkedTwice":true,"rolledBack":true,"closed":true});
        let parse = |v: &Value| {
            let b = serde_json::to_vec(v).unwrap();
            result(&t, "review", ID, b.len(), &b)
        };
        let obs = parse(&body).unwrap();
        assert_eq!(obs.response(&t, ID).unwrap()["columns"][1]["name"], "name");
        for key in body.as_object().unwrap().keys() {
            let mut v = body.clone();
            v[key] = if v[key].is_boolean() {
                json!(false)
            } else {
                json!("changed")
            };
            assert!(parse(&v).is_err(), "{key}");
        }
        for (path, replacement) in [
            ("/oracle/columns/0/nullable", json!(true)),
            ("/oracle/userId", json!(420)),
            ("/oracle/lastDdlAt", json!("2026-01-04 00:00:00")),
            ("/columns", json!(["name", "shape_id"])),
        ] {
            let mut v = body.clone();
            *v.pointer_mut(path).unwrap() = replacement;
            assert!(parse(&v).is_err());
        }
        let mut v = body.clone();
        v["rows"] = json!([]);
        assert!(parse(&v).is_err());
        let raw = body.to_string().replacen('{', "{\"closed\":true,", 1);
        assert!(result(&t, "review", ID, raw.len(), raw.as_bytes()).is_err());
        assert!(result(&t, "review", ID, 0, body.to_string().as_bytes()).is_err());
    }
}
