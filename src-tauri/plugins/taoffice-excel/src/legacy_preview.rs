use crate::{
    OPERATION_TIMEOUT,
    legacy_workbook::{LegacyFormat, LegacyWorkbook},
    workbook_package::invalid,
};
use serde_json::{Value, json};
use std::{
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};
use taomni_plugin_api::{ErrorCode, RpcError};

const MAX_DECODERS: usize = 2;

#[derive(Default)]
pub(crate) struct DecodeSlots {
    count: Mutex<usize>,
    available: Condvar,
}

struct DecodePermit<'a>(&'a DecodeSlots);

impl DecodeSlots {
    fn acquire(
        &self,
        check: impl Fn() -> Result<(), RpcError>,
    ) -> Result<DecodePermit<'_>, RpcError> {
        let mut count = self.count.lock().expect("Excel decoder slots");
        while *count >= MAX_DECODERS {
            check()?;
            count = self
                .available
                .wait_timeout(count, Duration::from_millis(25))
                .expect("Excel decoder slots")
                .0;
        }
        check()?;
        *count += 1;
        Ok(DecodePermit(self))
    }
}

impl Drop for DecodePermit<'_> {
    fn drop(&mut self) {
        *self.0.count.lock().expect("Excel decoder slots") -= 1;
        self.0.available.notify_one();
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Viewport {
    pub sequence: u64,
    pub sheet: String,
    pub row: u32,
    pub column: u32,
}

struct ViewRequest {
    viewport: Viewport,
    deadline: Instant,
    result: Option<Result<Value, RpcError>>,
}

#[derive(Default)]
struct Progress {
    closed: bool,
    open: Option<Result<Value, RpcError>>,
    view: Option<ViewRequest>,
}

#[derive(Default)]
struct Mailbox {
    progress: Mutex<Progress>,
    updated: Condvar,
}

impl Mailbox {
    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().expect("Excel preview progress")
    }

    fn check(&self, sequence: Option<u64>, deadline: Instant) -> Result<(), RpcError> {
        let progress = self.progress();
        if progress.closed
            || sequence.is_some_and(|sequence| {
                progress.view.as_ref().map(|view| view.viewport.sequence) != Some(sequence)
            })
        {
            return Err(RpcError::from_code(ErrorCode::RequestCancelled));
        }
        check_deadline(deadline)
    }

    fn next_view(&self, after: u64) -> Option<(Viewport, Instant)> {
        let progress = self
            .updated
            .wait_while(self.progress(), |progress| {
                !progress.closed
                    && progress
                        .view
                        .as_ref()
                        .is_none_or(|view| view.viewport.sequence <= after)
            })
            .expect("Excel preview progress");
        if progress.closed {
            return None;
        }
        progress
            .view
            .as_ref()
            .map(|view| (view.viewport.clone(), view.deadline))
    }
}

pub(crate) struct LegacyPreview {
    mailbox: Arc<Mailbox>,
    open_deadline: Instant,
}

impl LegacyPreview {
    pub fn open(bytes: Vec<u8>, format: LegacyFormat, slots: Arc<DecodeSlots>) -> io::Result<Self> {
        let mailbox = Arc::new(Mailbox::default());
        let owner = mailbox.clone();
        let open_deadline = Instant::now() + OPERATION_TIMEOUT;
        thread::Builder::new()
            .name("excel-legacy-preview".into())
            .spawn(move || run_preview(owner, slots, bytes, format, open_deadline))?;
        Ok(Self {
            mailbox,
            open_deadline,
        })
    }

    pub fn opened(&self) -> Result<Value, RpcError> {
        result_or_pending(self.mailbox.progress().open.as_ref(), self.open_deadline)
    }

    pub fn is_open(&self) -> bool {
        matches!(self.mailbox.progress().open.as_ref(), Some(Ok(_)))
    }

    pub fn read(&self, viewport: Viewport) -> Result<Value, RpcError> {
        let mut progress = self.mailbox.progress();
        match progress.open.as_ref() {
            Some(Ok(_)) => (),
            Some(Err(error)) => return Err(error.clone()),
            None => return Err(invalid("Workbook preview is still opening")),
        }
        if viewport.sequence == 0 {
            return Err(invalid("Invalid worksheet viewport sequence"));
        }
        if let Some(current) = &progress.view {
            if viewport.sequence < current.viewport.sequence {
                return Err(RpcError::from_code(ErrorCode::RequestCancelled));
            }
            if viewport.sequence == current.viewport.sequence {
                if viewport != current.viewport {
                    return Err(invalid("The worksheet viewport changed during the request"));
                }
                return result_or_pending(current.result.as_ref(), current.deadline);
            }
        }
        progress.view = Some(ViewRequest {
            viewport,
            deadline: Instant::now() + OPERATION_TIMEOUT,
            result: None,
        });
        self.mailbox.updated.notify_one();
        Ok(json!({ "pending": true }))
    }
}

impl Drop for LegacyPreview {
    fn drop(&mut self) {
        self.mailbox.progress().closed = true;
        self.mailbox.updated.notify_one();
    }
}

fn check_deadline(deadline: Instant) -> Result<(), RpcError> {
    if Instant::now() >= deadline {
        return Err(RpcError::from_code(ErrorCode::RequestTimeout));
    }
    Ok(())
}

fn result_or_pending(
    result: Option<&Result<Value, RpcError>>,
    deadline: Instant,
) -> Result<Value, RpcError> {
    if let Some(result) = result {
        return result.clone();
    }
    check_deadline(deadline)?;
    Ok(json!({ "pending": true }))
}

fn run_preview(
    mailbox: Arc<Mailbox>,
    slots: Arc<DecodeSlots>,
    bytes: Vec<u8>,
    format: LegacyFormat,
    deadline: Instant,
) {
    let check = || mailbox.check(None, deadline);
    let result = slots.acquire(check).and_then(|_permit| {
        let workbook = LegacyWorkbook::open(bytes, format, check)?;
        check()?;
        Ok(workbook)
    });
    let mut workbook = match result {
        Ok(workbook) => {
            mailbox.progress().open = Some(Ok(json!({ "sheets": workbook.sheets() })));
            workbook
        }
        Err(error) => {
            mailbox.progress().open = Some(Err(error));
            return;
        }
    };
    let mut last_sequence = 0;
    while let Some((viewport, deadline)) = mailbox.next_view(last_sequence) {
        last_sequence = viewport.sequence;
        let check = || mailbox.check(Some(viewport.sequence), deadline);
        let result = slots.acquire(check).and_then(|_permit| {
            let window = workbook.sheet(&viewport.sheet, viewport.row, viewport.column, check)?;
            check()?;
            serde_json::to_value(window).map_err(invalid)
        });
        let mut progress = mailbox.progress();
        if !progress.closed
            && let Some(current) = progress.view.as_mut()
            && current.viewport == viewport
        {
            current.result = Some(result);
        }
    }
}

#[cfg(test)]
mod tests;
