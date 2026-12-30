//! A bounded, read-only view of a host-enabled capture. Beginning consumes
//! the original screen ticket. Page handles are separate from input and
//! result decisions, rotate on use and never extend the original deadline.
use super::*;
use serde::Deserializer;
use std::ops::Range;

const PAGE: usize = 4096;
const MAX_QUERY: usize = 128;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Request {
    Open { review: String, query: String },
    Older { cursor: String },
    Newer { cursor: String },
    Close { cursor: String },
}

pub(super) fn present<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Request>, D::Error> {
    Request::deserialize(d).map(Some)
}

struct Page {
    range: Range<usize>,
    hits: usize,
}

pub(in crate::orchestration::managed_pty) struct Cursor {
    id: String,
    frame: Ticket,
    digest: [u8; 32],
    pages: Vec<Page>,
    index: usize,
}

fn validate(query: &str) -> Result<()> {
    if query.len() > MAX_QUERY
        || query.trim() != query
        || query.chars().any(|ch| ch.is_control()
            || matches!(ch,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
        || (!query.is_empty() && viewport::restricted(query))
    {
        return Err(denied());
    }
    Ok(())
}

// Use byte offsets within the retained UTF-8 string. A literal crossing the
// nominal page boundary moves as a whole to the next page. No prefix search,
// regex or matching terminal control language is involved.
fn paginate(text: &str, query: &str) -> Vec<Page> {
    let mut matches = text.match_indices(query).peekable();
    let mut start = 0;
    let mut pages = Vec::new();
    while start < text.len() {
        let mut end = text.floor_char_boundary((start + PAGE).min(text.len()));
        let mut hits = 0;
        if !query.is_empty() {
            while let Some(&(offset, _)) = matches.peek() {
                if offset >= end {
                    break;
                }
                if offset + query.len() > end {
                    end = offset;
                    break;
                }
                hits += 1;
                matches.next();
            }
        }
        if query.is_empty() || hits != 0 {
            pages.push(Page {
                range: start..end,
                hits,
            });
        }
        start = end;
    }
    pages
}

impl Panel {
    fn captured(&mut self) -> Result<(&str, bool)> {
        if self.delivery == Delivery::Sending || (!self.read()? && self.exit.is_none()) {
            return Err(denied());
        }
        self.screen.captured().ok_or_else(denied)
    }

    fn open_pages(
        &mut self,
        session: &Session,
        access: &Access,
        now: i64,
        review: &str,
        query: &str,
    ) -> Result<Cursor> {
        validate(query)?;
        let mut frame = self
            .ticket
            .take_if(|t| t.review == review)
            .ok_or_else(denied)?;
        self.captured()?;
        if !self.matches(session, access, &frame, review, now) {
            return Err(denied());
        }
        // A capture holds neither the draft line nor any ability to submit.
        frame.prompt = None;
        frame.can_propose = false;
        frame.nonce = uuid::Uuid::new_v4().to_string();
        frame.review = self.signature(session, access, &frame);
        let (text, _) = self.screen.captured().ok_or_else(denied)?;
        let pages = paginate(text, query);
        let index = pages.len().saturating_sub(1);
        Ok(Cursor {
            id: String::new(),
            frame,
            digest: Sha256::digest(text.as_bytes()).into(),
            pages,
            index,
        })
    }

    fn advance_pages(
        &mut self,
        session: &Session,
        access: &Access,
        now: i64,
        id: &str,
        newer: bool,
    ) -> Result<Cursor> {
        let mut next = self.capture.take_if(|c| c.id == id).ok_or_else(denied)?;
        let (text, _) = self.captured()?;
        if next.digest != <[u8; 32]>::from(Sha256::digest(text.as_bytes()))
            || !self.matches(session, access, &next.frame, &next.frame.review, now)
        {
            return Err(denied());
        }
        next.index = if newer {
            next.index.checked_add(1)
        } else {
            next.index.checked_sub(1)
        }
        .filter(|&i| i < next.pages.len())
        .ok_or_else(denied)?;
        Ok(next)
    }

    pub(super) fn page(
        &mut self,
        session: &Session,
        access: &Access,
        now: i64,
        request: Request,
    ) -> Result<Value> {
        if !session.preset.capture() {
            return Err(denied());
        }
        let (source, mut next) = match request {
            Request::Open { review, query } => {
                let query = Zeroizing::new(query);
                let pages = self.open_pages(session, access, now, &review, &query)?;
                (review, pages)
            }
            Request::Older { cursor } => {
                let pages = self.advance_pages(session, access, now, &cursor, false)?;
                (cursor, pages)
            }
            Request::Newer { cursor } => {
                let pages = self.advance_pages(session, access, now, &cursor, true)?;
                (cursor, pages)
            }
            Request::Close { cursor } => {
                self.capture
                    .take_if(|c| c.id == cursor)
                    .ok_or_else(denied)?;
                return Ok(json!({"status":"closed","source":cursor}));
            }
        };
        let (text, truncated) = self.screen.captured().ok_or_else(denied)?;
        let page = next.pages.get(next.index);
        let start = page.map_or(0, |p| p.range.start);
        let content = page.map_or("", |p| &text[p.range.clone()]);
        let total: usize = next.pages.iter().map(|p| p.hits).sum();
        next.id = uuid::Uuid::new_v4().to_string();
        let result = json!({
            "status":"capture","source":source,"cursor":next.id,"expiresAtMs":next.frame.expires,
            "bytes":self.screen.bytes,"retainedBytes":text.len(),"truncated":truncated,
            "page":page.map_or(0, |_| next.index+1),"pages":next.pages.len(),
            "startByte":start,"text":content,"pageMatches":page.map_or(0,|p|p.hits),"matches":total,
        });
        self.capture = Some(next);
        Ok(result)
    }
}
