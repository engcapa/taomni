//! Comparison-only, bounded admission evidence. Never retain a path, command,
//! process identifier, executable arguments, credentials or profile contents.
use std::{io, path::Path};

#[cfg(all(
    feature = "windows-cef-comparison",
    not(feature = "windows-cef-release")
))]
mod watch;
#[cfg(all(
    feature = "windows-cef-comparison",
    not(feature = "windows-cef-release")
))]
pub(super) use output::observe_watch;

#[cfg(all(
    feature = "windows-cef-comparison",
    not(feature = "windows-cef-release")
))]
mod output {
    use super::*;
    use crate::pages::contexts::directory;
    use std::{cell::Cell, fs, time::Instant};
    use uuid::Uuid;

    #[derive(Clone, Copy, Default)]
    struct State {
        stage: &'static str,
        line: u32,
        wfp: u32,
        children: u32,
    }

    thread_local! {
        static SAMPLE: Cell<Option<State>> = const { Cell::new(None) };
    }

    fn note(update: impl FnOnce(&mut State)) {
        SAMPLE.with(|slot| {
            if let Some(mut record) = slot.get() {
                update(&mut record);
                slot.set(Some(record));
            }
        });
    }

    pub(super) fn stage(value: &'static str) {
        note(|s| {
            s.stage = value;
            s.line = 0;
        });
    }

    pub(super) fn failure(line: u32) {
        note(|s| s.line = line);
    }

    pub(super) fn wfp(code: u32) {
        note(|s| s.wfp = code);
    }

    pub(super) fn child(index: usize) {
        note(|s| s.children |= 1 << index);
    }

    pub(in crate::pages::windows) fn observe_watch(
        install: &Path,
        operation: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let previous = SAMPLE.replace(Some(State {
            stage: "watch-control",
            ..Default::default()
        }));
        let result = operation();
        if let (Some(sample), Err(error)) = (SAMPLE.replace(previous), &result) {
            let _ = super::watch::write(install, sample.stage, sample.line, error);
        }
        result
    }

    fn write(
        install: &Path,
        diagnostic: bool,
        sample: State,
        error: Option<&io::Error>,
        elapsed: u128,
    ) -> io::Result<()> {
        let Some(module) = install.parent().and_then(Path::parent) else {
            return Ok(());
        };
        if !module.ends_with("com.taomni.app.qa/plugins/tao-browser") {
            return Ok(());
        }
        let dir = directory(&module.join("data"), ".qa-browser-metrics")?;
        if fs::read_dir(&dir)?.take(256).count() == 256 {
            return Ok(());
        }
        let record = serde_json::json!({
            "schema": 1, "stage": sample.stage, "diagnostic": diagnostic,
            "elapsedMs": elapsed.min(86_400_000) as u64, "childMask": sample.children,
            "line": sample.line, "admitted": error.is_none(), "win32": error.and_then(io::Error::raw_os_error), "wfp": sample.wfp,
            "timeout": error.is_some_and(|e| e.kind() == io::ErrorKind::TimedOut),
        });
        // Publish only a complete receipt. A concurrent observer never opens
        // a partially written JSON file or follows an existing link.
        let mut file = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer(file.as_file_mut(), &record).map_err(io::Error::other)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(dir.join(format!("{}.json", Uuid::new_v4())))?;
        Ok(())
    }

    pub(super) fn observe<T>(
        install: &Path,
        diagnostic: bool,
        operation: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let start = Instant::now();
        SAMPLE.set(Some(State {
            stage: "entry",
            ..Default::default()
        }));
        let result = operation();
        if let Some(sample) = SAMPLE.take() {
            // Missing telemetry never changes a launch decision.
            let _ = write(
                install,
                diagnostic,
                sample,
                result.as_ref().err(),
                start.elapsed().as_millis(),
            );
        }
        result
    }
}

pub(super) fn observe<T>(
    install: &Path,
    diagnostic: bool,
    operation: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    #[cfg(all(
        feature = "windows-cef-comparison",
        not(feature = "windows-cef-release")
    ))]
    return output::observe(install, diagnostic, operation);
    #[cfg(not(all(
        feature = "windows-cef-comparison",
        not(feature = "windows-cef-release")
    )))]
    {
        let _ = (install, diagnostic);
        operation()
    }
}

macro_rules! observer {
    ($name:ident, $ty:ty) => {
        #[inline]
        pub(super) fn $name(_value: $ty) {
            #[cfg(all(
                feature = "windows-cef-comparison",
                not(feature = "windows-cef-release")
            ))]
            output::$name(_value);
        }
    };
}

observer!(stage, &'static str);
observer!(failure, u32);
observer!(wfp, u32);
observer!(child, usize);
