//! A one-use desktop selection. No pixels, display identifiers, geometry or
//! recognition result are stored by the service or accepted as image input.
use super::*;
use crate::orchestration::store::OrchestrationStore;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

mod access;
pub(super) use access::record_png;
mod native;
#[cfg(test)]
mod tests;

const CAPTURE: &str = "capture.screenshot";
const CAPTURED: u8 = 4;
const APPROVING: u8 = 5;
const MAX_DISPLAYS: usize = 8;
const MAX_SIDE: u32 = 2048;
const PIXELS: u32 = 1_048_576;

pub(in crate::orchestration) fn available() -> bool {
    native::allowed_session()
}

#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Rect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Display {
    id: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    primary: bool,
    // Physical pixels per native coordinate. Only whole steps are accepted.
    step: u32,
    scale: u32,
}

impl Display {
    fn accepts(&self, rect: Rect) -> bool {
        matches!(self.step, 1 | 2)
            && [rect.width, rect.height, rect.x, rect.y]
                .iter()
                .all(|v| v.is_multiple_of(self.step))
            && (1..=MAX_SIDE).contains(&rect.width)
            && (1..=MAX_SIDE).contains(&rect.height)
            && rect.width * rect.height <= PIXELS
            && (rect.width != self.width || rect.height != self.height)
            && rect
                .x
                .checked_add(rect.width)
                .is_some_and(|v| v <= self.width)
            && rect
                .y
                .checked_add(rect.height)
                .is_some_and(|v| v <= self.height)
            && self
                .x
                .checked_add_unsigned(rect.x)
                .is_some_and(|v| i16::try_from(v).is_ok())
            && self
                .y
                .checked_add_unsigned(rect.y)
                .is_some_and(|v| i16::try_from(v).is_ok())
    }

    fn native_area(&self, area: Rect) -> Result<Rect> {
        if !self.accepts(area) {
            return Err(denied());
        }
        Ok(Rect {
            x: area.x / self.step,
            y: area.y / self.step,
            width: area.width / self.step,
            height: area.height / self.step,
        })
    }

    fn overlaps(&self, other: &Self) -> bool {
        let right = |d: &Self| i64::from(d.x) + i64::from(d.width);
        let bottom = |d: &Self| i64::from(d.y) + i64::from(d.height);
        right(self) > i64::from(other.x)
            && right(other) > i64::from(self.x)
            && bottom(self) > i64::from(other.y)
            && bottom(other) > i64::from(self.y)
    }
}

struct Layout(Vec<(Display, String)>);

impl Layout {
    fn new(all: &[Display]) -> Result<Self> {
        if !(1..=MAX_DISPLAYS).contains(&all.len()) || all.iter().filter(|d| d.primary).count() > 1
        {
            return Err(denied());
        }
        for (i, display) in all.iter().enumerate() {
            if !matches!(display.step, 1 | 2)
                || display.step != all[0].step
                || !(1..=32768).contains(&display.width)
                || !(1..=32768).contains(&display.height)
                || !(-32768..=32767).contains(&display.x)
                || !(-32768..=32767).contains(&display.y)
                || all[..i]
                    .iter()
                    .any(|d| d.id == display.id || d.overlaps(display))
            {
                return Err(denied());
            }
        }
        Ok(Self(
            all.iter()
                .map(|&d| (d, Uuid::new_v4().to_string()))
                .collect(),
        ))
    }

    fn project(&self) -> Vec<Value> {
        self.0
            .iter()
            .map(|(d, token)| {
                json!({
                    "display":token,"width":d.width,"height":d.height,
                    "left":d.x,"top":d.y,"primary":d.primary,"step":d.step
                })
            })
            .collect()
    }

    fn resolve(&self, current: &[Display], token: &str, area: Rect) -> Result<usize> {
        if !self.0.iter().map(|v| &v.0).eq(current) {
            return Err(denied());
        }
        self.0
            .iter()
            .position(|(d, id)| id == token && d.accepts(area))
            .ok_or_else(denied)
    }
}

pub(super) struct Ticket {
    pub(super) subscription: String,
    layout: OnceLock<Layout>,
    digest: OnceLock<String>,
    capture_operation: String,
    ocr_operation: String,
}

impl Ticket {
    fn new(subscription: String) -> Self {
        Self {
            subscription,
            layout: OnceLock::new(),
            digest: OnceLock::new(),
            capture_operation: Uuid::new_v4().to_string(),
            ocr_operation: Uuid::new_v4().to_string(),
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.layout.get().is_some()
    }

    fn matches(&self, digest: &str) -> bool {
        self.digest.get().is_some_and(|original| original == digest)
    }
}

pub(super) fn screens(
    owner: &Arc<OrchestrationService>,
    context: &str,
    epoch: u64,
    subscription: String,
) -> Result<Value> {
    if !available() || subscription.len() > 64 || owner.is_read_only() {
        return Err(denied());
    }
    owner.with_owner_subscription(&subscription, || Ok(()))?;
    let _single = owner.local_ocr.picker.try_lock().map_err(|_| denied())?;
    let item = begin(
        owner,
        context,
        epoch,
        Source::Region(Ticket::new(subscription)),
    )?;
    let open = (|| {
        item.verify(owner)?;
        let layout = Layout::new(&native::inspect()?)?;
        let ticket = item.source.region().ok_or_else(denied)?;
        let answer = json!({"context":context,"review":item.review,"expiresAtMs":item.expires,
            "subscription":ticket.subscription,"version":VERSION,"displays":layout.project()});
        item.publish(owner, || {
            ticket.layout.set(layout).map_err(|_| denied())?;
            Ok(answer)
        })
    })();
    if open.is_err() {
        owner.local_ocr.clear(context, Some(&item.review));
    }
    open
}

fn authorize(
    owner: &OrchestrationService,
    item: &Review,
    ticket: &Ticket,
    action: &str,
) -> Result<()> {
    owner.commit_admitted(COMMAND, item.epoch, |s| {
        owner.with_owner_subscription(&ticket.subscription, || {
            if !item.live() || owner.is_read_only() {
                return Err(denied());
            }
            access::record(s, ticket, action, item.epoch, item.expires)
        })
    })
}

fn capture(
    owner: &OrchestrationService,
    item: &Review,
    ticket: &Ticket,
    display: &str,
    area: Rect,
) -> Result<Value> {
    let layout = ticket.layout.get().ok_or_else(denied)?;
    item.transition(ISSUED, LOADING)?;
    let index = layout.resolve(&native::inspect()?, display, area)?;
    authorize(owner, item, ticket, CAPTURE)?;
    let bytes = native::read(layout, display, area, || item.verify(owner))?;
    item.verify(owner)?;
    if layout.resolve(&native::inspect()?, display, area)? != index {
        return Err(denied());
    }
    let digest = hex::encode(Sha256::digest(bytes.as_slice()));
    let value = json!({"context":item.context,"review":item.review,"expiresAtMs":item.expires,
        "display":display,"region":area,"digest":digest,"bytes":bytes.len(),
        "png":STANDARD.encode(bytes.as_slice())});
    item.publish(owner, || {
        ticket.digest.set(digest).map_err(|_| denied())?;
        item.transition(LOADING, CAPTURED)?;
        Ok(value)
    })
}

pub(super) fn execute(owner: &OrchestrationService, item: &Review, cmd: &Command) -> Result<Value> {
    let _single = owner.local_ocr.reading.try_lock().map_err(|_| denied())?;
    let ticket = item.source.region().ok_or_else(denied)?;
    if !available() || owner.is_read_only() || item.file.get().is_some() {
        return Err(denied());
    }
    item.verify(owner)?;
    match cmd {
        Command::Capture {
            review,
            display,
            region,
            confirmed: true,
        } if *review == item.review => capture(owner, item, ticket, display, *region),
        Command::RecognizeRegion {
            review,
            digest,
            confirmed: true,
        } if *review == item.review && ticket.matches(digest) => {
            item.transition(CAPTURED, APPROVING)?;
            authorize(owner, item, ticket, ACTION)?;
            item.publish(owner, || {
                item.transition(APPROVING, DELIVERED)?;
                Ok(
                    json!({"context":item.context,"review":review,"digest":digest,
                    "expiresAtMs":item.expires,"approved":true}),
                )
            })
        }
        _ => Err(denied()),
    }
}
