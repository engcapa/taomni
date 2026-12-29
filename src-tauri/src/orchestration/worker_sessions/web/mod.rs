//! Owner-approved text browsing. Core alone selects and fetches an exact
//! public page. The document parser has no HTTP stack, user profile or JS.
//! A worker may consume the audited outline once. It cannot browse itself.
use super::{
    Access, Failure, OrchestrationService, OrchestrationStore, Projection, Resource, Result,
    Review, Scope, WEB_HOST,
    companion::{self, Companion},
    denied,
};
use crate::orchestration::{
    executor::EphemeralSecretFilter,
    https_route::{Choice, Route},
    search_projection::restricted,
};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

mod fetch;
mod link;
use link::{Link, Proof};
#[cfg(test)]
pub(super) mod tests;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX: usize = 512 * 1024;
const NODES: usize = 24;
const KEY: &str = "worker.browser.route.v1";

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Page {
    id: String,
    url: String,
    heading: String,
}

fn pages() -> Result<Vec<Page>> {
    let pages: Vec<Page> =
        serde_json::from_str(include_str!("pages.json")).map_err(|_| denied())?;
    if pages.len() != 3 {
        return Err(denied());
    }
    for (i, page) in pages.iter().enumerate() {
        let url = reqwest::Url::parse(&page.url).map_err(|_| denied())?;
        if url.as_str() != page.url
            || url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.host_str() != WEB_HOST.strip_prefix("browser:host:")
            || !url.path().starts_with("/book/ch04-")
            || !url.path().ends_with(".html")
            || page.url.contains(['%', '@', '\\'])
            || !page.id.starts_with("rust-")
            || !page.id.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
            || pages[..i]
                .iter()
                .any(|other| page.id == other.id || page.url == other.url)
        {
            return Err(denied());
        }
    }
    Ok(pages)
}

fn select(id: &str) -> Result<Page> {
    pages()?.into_iter().find(|p| p.id == id).ok_or_else(denied)
}

pub(super) fn catalog(s: &OrchestrationStore) -> Result<Value> {
    if !companion::configured() {
        return Err(denied());
    }
    let saved: Option<String> = s
        .conn
        .query_row("SELECT value_json FROM settings WHERE key=?1", [KEY], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|_| denied())?;
    let route: Choice = saved
        .map(|v| serde_json::from_str(&v).map_err(|_| denied()))
        .transpose()?
        .unwrap_or_default();
    route.validate()?;
    Ok(json!({"status":"documents","pages":pages()?,"route":route}))
}

pub(super) struct Input {
    page: Page,
    link: Option<Link>,
    pub(super) route: Route,
    pub(super) companion: Companion,
    binding: String,
    vault: u64,
}

impl Input {
    pub(super) fn capture(
        owner: &OrchestrationService,
        access: &Access,
        id: &str,
        from: Option<&str>,
        route: Choice,
    ) -> Result<Self> {
        if !companion::configured() {
            return Err(denied());
        }
        let page = select(id)?;
        let link = match (access.scope, from) {
            (Scope::Web, None) => None,
            (Scope::Link, Some(start)) => Some(Link::capture(start, &page)?),
            _ => return Err(denied()),
        };
        let companion = Companion::capture()?;
        let route = route.download(owner)?;
        let mut hash = Sha256::new();
        hash.update(b"taomni.browser.snapshot.v1\0");
        hash.update(uuid::Uuid::new_v4().as_bytes());
        hash.update(
            serde_json::to_vec(&(&page, &link, &route.choice, &companion.cli_sha, VERSION))
                .map_err(|_| denied())?,
        );
        Ok(Self {
            page,
            link,
            route,
            companion,
            binding: hex::encode(hash.finalize()),
            vault: access.vault,
        })
    }
    pub(super) fn preview(&self) -> Value {
        let mut view = json!({"page":self.page,"version":VERSION,"cliSha256":self.companion.cli_sha,
            "maxBytes":MAX,"maxHeadings":NODES,"action":self.scope().action()});
        if let Some(link) = &self.link {
            view["link"] = json!(link);
        }
        view
    }
    pub(super) fn scope(&self) -> Scope {
        if self.link.is_some() {
            Scope::Link
        } else {
            Scope::Web
        }
    }
    pub(super) fn digest(&self) -> String {
        self.binding.clone()
    }
    fn validate(&self) -> Result<()> {
        self.companion.check()?;
        if let Some(link) = &self.link
            && Link::capture(&link.page.id, &self.page)? != *link
        {
            return Err(denied());
        }
        if select(&self.page.id)? != self.page {
            return Err(denied());
        }
        Ok(())
    }
    pub(super) fn check(&self) -> Result<()> {
        self.validate()?;
        self.route.check()
    }
    pub(super) fn while_current<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.route.while_current(|| {
            self.validate()?;
            f()
        })?
    }
    pub(super) fn save(&self, s: &OrchestrationStore, now: i64) -> Result<()> {
        self.route.choice.validate()?;
        let value = serde_json::to_string(&self.route.choice).map_err(|_| denied())?;
        s.conn.execute("INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
          ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
          rusqlite::params![KEY,value,now]).map_err(|_|denied())?;
        Ok(())
    }
    pub(super) fn response(&self, operation: &str, snapshot: &Snapshot) -> Result<Value> {
        snapshot.validate(&self.page, self.vault)?;
        let mut body = json!({"action":self.scope().action(),"operationId":operation,"url":self.page.url,
           "pageId":self.page.id,"headings":snapshot.headings,"bytes":snapshot.bytes,
           "sha256":snapshot.sha256,"limited":snapshot.limited});
        match (&self.link, &snapshot.proof) {
            (None, None) => {}
            (Some(link), Some(proof)) if proof.sha256 != snapshot.sha256 => {
                proof.verify(link, &self.page, &snapshot.review)?;
                body["source"] = json!({"pageId":link.page.id,"url":link.page.url,"relation":link.relation,
                    "sha256":proof.sha256,"bytes":proof.bytes});
            }
            _ => return Err(denied()),
        }
        Ok(body)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Heading {
    level: u8,
    text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Snapshot {
    #[serde(skip)]
    proof: Option<Proof>,
    version: String,
    pub(super) review: String,
    page_id: String,
    bytes: usize,
    sha256: String,
    headings: Vec<Heading>,
    limited: bool,
}

impl Snapshot {
    fn validate(&self, page: &Page, vault: u64) -> Result<()> {
        let filter = EphemeralSecretFilter::new(vault, vec![]);
        if self.version != VERSION
            || self.page_id != page.id
            || !(1..=MAX).contains(&self.bytes)
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
            || self.sha256.bytes().all(|b| b == b'0')
            || !(1..=NODES).contains(&self.headings.len())
            || self.limited && self.headings.len() != NODES
            || self.headings[0].text != page.heading
        {
            return Err(denied());
        }
        for (i, h) in self.headings.iter().enumerate() {
            let s = &h.text;
            if !matches!((i, h.level), (0, 1) | (1.., 2 | 3))
                || s.is_empty()
                || s.len() > 192
                || s.trim() != s
                || s.contains(['<', '>', '@', '\\'])
                || s.contains("://")
                || !s.chars().all(|c| {
                    c.is_ascii_graphic()
                        || matches!(
                            c,
                            ' ' | '\u{2013}'
                                ..='\u{2015}' | '\u{2018}' | '\u{2019}' | '\u{201c}' | '\u{201d}'
                        )
                })
                || restricted(s, &filter)
            {
                return Err(denied());
            }
        }
        Ok(())
    }
}

fn input(review: &Review) -> std::result::Result<&Input, Failure> {
    match &review.resource {
        Resource::Web(input) => Ok(input),
        _ => Err(Failure::Revoked),
    }
}

fn decode(input: &Input, token: &str, bytes: usize, digest: &str, out: &[u8]) -> Result<Snapshot> {
    let value: Snapshot = serde_json::from_slice(out).map_err(|_| denied())?;
    if out.len() > 16 * 1024
        || value.review != token
        || value.bytes != bytes
        || value.sha256 != digest
    {
        return Err(denied());
    }
    value.validate(&input.page, input.vault)?;
    Ok(value)
}

async fn parse(
    review: &Review,
    stop: CancellationToken,
    doc: &[u8],
) -> std::result::Result<Snapshot, Failure> {
    let input = input(review)?;
    if !(1..=MAX).contains(&doc.len()) {
        return Err(Failure::Failed);
    }
    let sha = hex::encode(Sha256::digest(doc));
    let mut request = Zeroizing::new(
        serde_json::to_vec(&json!({"version":VERSION,
        "review":review.token,"pageId":input.page.id,"bytes":doc.len(),"sha256":sha}))
        .map_err(|_| Failure::Failed)?,
    );
    if request.len() >= 512 {
        return Err(Failure::Failed);
    }
    request.push(b'\n');
    request.extend_from_slice(doc);
    let out = companion::exchange(review, stop, request).await?;
    decode(input, &review.token, doc.len(), &sha, &out).map_err(|_| Failure::Failed)
}

async fn load(
    review: &Review,
    stop: &CancellationToken,
    proof: Option<&Proof>,
) -> std::result::Result<Zeroizing<Vec<u8>>, Failure> {
    tokio::select! {
        biased;
        _=stop.cancelled()=>Err(Failure::Cancelled),
        result=tokio::time::timeout(Duration::from_secs(25),fetch::load(review,stop,proof))=>{
            result.map_err(|_|Failure::Route)?
        }
    }
}

pub(super) async fn run(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Projection, Failure> {
    companion::prepare(review.clone(), stop.clone()).await?;
    let proof = if input(&review)?.link.is_some() {
        let source = load(&review, &stop, None).await?;
        review.check().map_err(|_| Failure::Revoked)?;
        let proof = link::activate(&review, stop.clone(), &source).await?;
        drop(source);
        companion::prepare(review.clone(), stop.clone()).await?;
        Some(proof)
    } else {
        None
    };
    let doc = load(&review, &stop, proof.as_ref()).await?;
    review.check().map_err(|_| Failure::Revoked)?;
    let mut snapshot = parse(&review, stop, &doc).await?;
    snapshot.proof = proof;
    Ok(Projection::Web(snapshot))
}
