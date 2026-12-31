//! One owner-only, metadata-only comparison. Shares the file dialog,
//! authority and revocation gates, never a document or a Worker input.
use super::*;
use crate::orchestration::{picker_input, search_projection::sensitive_name};

mod snapshot;
#[cfg(test)]
mod tests;

const TYPES: &[&str] = &["txt", "md", "csv", "pdf", "docx", "xlsx", "zip", "png"];
const SAMPLE: [&str; 2] = ["alpha.csv", "beta.csv"];

pub(super) enum Input {
    Picker([PathBuf; 2]),
    Fixture(PathBuf),
}

fn sample(
    active: bool,
    identifier: &str,
    cache: impl FnOnce() -> Option<PathBuf>,
) -> Result<Option<Input>> {
    if !active || identifier != crate::QA_APP_ID {
        return Ok(None);
    }
    let dir = cache().ok_or_else(denied)?.join("agent-owner-file-pair");
    match dir.symlink_metadata() {
        Ok(md) if md.is_dir() && !md.is_symlink() => Ok(Some(Input::Fixture(dir))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(denied()),
    }
}

pub(super) fn select(window: &tauri::WebviewWindow) -> Result<Option<Input>> {
    use tauri::Manager as _;
    use tauri_plugin_dialog::DialogExt;
    if let Some(pair) = sample(
        crate::qa_profile_active(),
        &window.app_handle().config().identifier,
        crate::resolved_cache_dir,
    )? {
        return Ok(Some(pair));
    }
    let Some(paths) = window
        .dialog()
        .file()
        .set_parent(window)
        .add_filter("TXT MD CSV PDF DOCX XLSX ZIP PNG", TYPES)
        .blocking_pick_files()
    else {
        return Ok(None);
    };
    if paths.len() != 2 {
        return Err(denied());
    }
    let files = paths
        .into_iter()
        .map(|p| p.into_path().map_err(|_| denied()))
        .collect::<Result<Vec<_>>>()?
        .try_into()
        .map_err(|_| denied())?;
    Ok(Some(Input::Picker(files)))
}

fn safe_name(name: &str, epoch: u64) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if !picker_input::normal(name)
        || name.len() > 72
        || !name.is_ascii()
        || !TYPES.contains(&ext.to_ascii_lowercase().as_str())
        || !stem
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !stem
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_'))
        || sensitive_name(name)
        || sensitive_name(stem)
        || !source::permitted(name, epoch)
    {
        return false;
    }
    let flat = stem.to_ascii_lowercase().replace([' ', '-', '_'], "");
    ![
        "secret",
        "passw",
        "passcode",
        "passphrase",
        "credential",
        "token",
        "bearer",
        "apikey",
        "accesskey",
        "privatekey",
        "idrs",
        "cookie",
        "vault",
        "authkey",
        "sessionkey",
    ]
    .iter()
    .any(|blocked| flat.contains(*blocked))
}

fn split(paths: [PathBuf; 2], epoch: u64) -> Result<(PathBuf, [String; 2])> {
    let [a, b] = &paths;
    let root = a.parent().ok_or_else(denied)?;
    if !root.is_absolute()
        || root.parent().is_none()
        || root.components().count() > 48
        || root.components().any(|p| {
            matches!(
                p,
                std::path::Component::CurDir | std::path::Component::ParentDir
            )
        })
        || b.parent().map(Path::as_os_str) != Some(root.as_os_str())
        || root.components().collect::<PathBuf>().as_os_str() != root.as_os_str()
    {
        return Err(denied());
    }
    let name = |path: &Path| -> Result<String> {
        let slug = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(denied)?;
        if !safe_name(slug, epoch) || root.join(slug).as_os_str() != path.as_os_str() {
            return Err(denied());
        }
        Ok(slug.to_owned())
    };
    let mut names = [name(a)?, name(b)?];
    names.sort();
    if names[0].eq_ignore_ascii_case(&names[1]) {
        return Err(denied());
    }
    Ok((root.to_owned(), names))
}

pub(super) struct Selection {
    root: PathBuf,
    names: [String; 2],
    initial: snapshot::Snapshot,
    decision: OnceLock<String>,
    consent: OnceLock<String>,
}

impl Selection {
    fn choose(profile: &Path, input: Input, epoch: u64) -> Result<Self> {
        let fixture = matches!(input, Input::Fixture(_));
        let paths = match input {
            Input::Picker(p) => p,
            Input::Fixture(dir) => SAMPLE.map(|name| dir.join(name)),
        };
        let (root, names) = split(paths, epoch)?;
        let initial = snapshot::Snapshot::capture(profile, &root, &names)?;
        let pair = Self {
            root,
            names,
            initial,
            decision: OnceLock::new(),
            consent: OnceLock::new(),
        };
        if fixture && !pair.initial.sample() {
            return Err(denied());
        }
        pair.verify(profile)?;
        Ok(pair)
    }

    fn verify(&self, profile: &Path) -> Result<()> {
        self.initial.verify(profile, &self.root, &self.names)
    }
}

impl Ticket {
    fn pair_target(&self) -> Result<&Selection> {
        self.confirm_format(Format::FilePair)?;
        self.pair.get().ok_or_else(denied)
    }

    fn prepare_pair(&self) -> Result<Value> {
        self.expect(CHOICE)?;
        let p = self.pair_target()?;
        let decision = fresh();
        p.decision.set(decision.clone()).map_err(|_| denied())?;
        self.transition(CHOICE, REVIEW)?;
        Ok(
            json!({"review":self.id,"context":self.context,"expiresAtMs":self.expires(),
            "decision":decision,"names":p.names}),
        )
    }

    fn approve_pair(&self, id: &str, confirmed: bool, private_only: bool) -> Result<()> {
        self.expect(REVIEW)?;
        let p = self.pair_target()?;
        if !confirmed
            || !private_only
            || p.decision.get().map(String::as_str) != Some(id)
            || self.authorized.get().is_some()
            || p.consent.get().is_some()
        {
            return Err(denied());
        }
        self.transition(REVIEW, READING)?;
        p.consent.set(id.into()).map_err(|_| denied())
    }

    pub(super) fn approved_pair(&self) -> Result<&Selection> {
        let p = self.pair_target()?;
        if p.decision.get().is_none()
            || p.decision.get() != p.consent.get()
            || !matches!(
                self.phase.load(Ordering::Acquire),
                READING | READY | VISIBLE
            )
        {
            return Err(denied());
        }
        Ok(p)
    }

    fn release_pair(&self, id: &str) -> Result<Value> {
        self.expect(READY)?;
        let p = self.approved_pair()?;
        if p.decision.get().map(String::as_str) != Some(id) || self.authorized.get().is_none() {
            return Err(denied());
        }
        self.transition(READY, VISIBLE)?;
        Ok(
            json!({"review":self.id,"context":self.context,"expiresAtMs":self.expires(),
            "decision":id,"comparison":p.initial.project(&p.names)}),
        )
    }

    fn phase_pair(&self, id: Option<&str>, visible: bool) -> Result<u8> {
        let phase = match (id, visible) {
            (None, false) => CHOICE,
            (Some(_), false) => REVIEW,
            (Some(_), true) => VISIBLE,
            _ => return Err(denied()),
        };
        self.expect(phase)?;
        let p = self.pair_target()?;
        if p.decision.get().map(String::as_str) != id
            || self.authorized.get().is_some() != visible
            || p.consent.get().is_some() != visible
        {
            return Err(denied());
        }
        if visible {
            self.approved_pair()?;
        }
        Ok(phase)
    }
}

impl Job {
    fn verify_pair(&self) -> Result<()> {
        self.live()?;
        self.ticket.pair_target()?.verify(self.profile()?)?;
        self.live()
    }

    pub(super) fn pair_chosen(
        &self,
        picker: impl FnOnce() -> Result<Option<Input>>,
    ) -> Result<Value> {
        self.live()?;
        let t = &self.ticket;
        t.expect(PICKER)?;
        if t.kind != Format::FilePair || !supports_pair() {
            return Err(denied());
        }
        let Some(input) = picker()? else {
            return Ok(json!({"context":t.context,"cancelled":true}));
        };
        self.live()?;
        let pair = Selection::choose(self.profile()?, input, t.epoch)?;
        self.publish(|| {
            t.pair.set(pair).map_err(|_| denied())?;
            t.transition(PICKER, CHOICE)?;
            Ok(
                json!({"context":t.context,"review":t.id,"expiresAtMs":t.expires(),
                "names":t.pair_target()?.names}),
            )
        })
    }

    pub(super) fn review_pair(&self) -> Result<Value> {
        self.ticket.expect(CHOICE)?;
        self.verify_pair()?;
        self.publish(|| self.ticket.prepare_pair())
    }

    pub(super) fn compare_pair(
        &self,
        id: &str,
        confirmed: bool,
        private_only: bool,
    ) -> Result<Value> {
        let t = &self.ticket;
        t.approve_pair(id, confirmed, private_only)?;
        self.verify_pair()?;
        self.authorize()?;
        self.verify_pair()?;
        self.policy()?;
        self.publish(|| {
            t.transition(READING, READY)?;
            Ok(
                json!({"review":t.id,"context":t.context,"expiresAtMs":t.expires(),
                "decision":id,"ready":true}),
            )
        })
    }

    pub(super) fn reveal_pair(&self, id: &str) -> Result<Value> {
        let t = &self.ticket;
        t.expect(READY)?;
        if t.approved_pair()?.decision.get().map(String::as_str) != Some(id) {
            return Err(denied());
        }
        self.policy()?;
        self.verify_pair()?;
        self.policy()?;
        self.publish(|| t.release_pair(id))
    }

    pub(super) fn check_pair(&self, id: Option<&str>, visible: bool) -> Result<Value> {
        let t = &self.ticket;
        let phase = t.phase_pair(id, visible)?;
        self.verify_pair()?;
        if visible {
            self.policy()?;
        }
        self.publish(|| {
            t.expect(phase)?;
            Ok(
                json!({"review":t.id,"context":t.context,"expiresAtMs":t.expires(),
                "decision":id,"visible":visible}),
            )
        })
    }
}
