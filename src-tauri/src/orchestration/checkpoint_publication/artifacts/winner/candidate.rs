//! The preview is reproducible and read-only. It is never itself a write
//! permission or evidence that an object was durably published.
use super::*;
use sha1::Sha1;
use std::io::ErrorKind;

const IDENTITY: &str = "Taomni review <candidate@taomni.invalid>";
const SUBJECT: &str = "Review saved race winner";

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Candidate {
    pub(super) reference: String,
    parent: String,
    tree: String,
    pub(super) object: String,
    timestamp: i64,
    author: &'static str,
    subject: &'static str,
}

impl Candidate {
    pub(super) fn for_entry(entry: &Entry) -> Result<Self> {
        Self::proposed(
            &entry.task,
            &entry.dispatch,
            &entry.base,
            &entry.tree,
            entry.preserved,
        )
    }

    // Reconciliation has the original candidate, not a trusted Git name.
    // Check both exposed fields again before passing either to Git.
    pub(super) fn checked_body(&self) -> Result<String> {
        let (task, dispatch) = self
            .reference
            .strip_prefix(refs::CANDIDATES)
            .and_then(|value| value.split_once('/'))
            .ok_or_else(changed)?;
        let expected = Self::proposed(
            task,
            dispatch,
            &self.parent,
            &self.tree,
            self.timestamp.checked_mul(1_000).ok_or_else(changed)?,
        )?;
        if *self != expected {
            return Err(changed());
        }
        Ok(self.body())
    }

    pub(super) fn predecessors(&self) -> (&str, &str) {
        (&self.parent, &self.tree)
    }

    fn body(&self) -> String {
        let who = format!("{} {} +0000", self.author, self.timestamp);
        format!(
            "tree {}\nparent {}\nauthor {who}\ncommitter {who}\n\n{}\n",
            self.tree, self.parent, self.subject
        )
    }

    fn proposed(
        task: &str,
        dispatch: &str,
        parent: &str,
        tree: &str,
        preserved: i64,
    ) -> Result<Self> {
        if !refs::segment(task)
            || !refs::segment(dispatch)
            || !refs::oid(parent)
            || !refs::oid(tree)
            || tree.len() != parent.len()
            || tree == parent
            || !(1_000..=253_402_300_799_999).contains(&preserved)
        {
            return Err(changed());
        }
        let mut value = Self {
            reference: format!("{}{task}/{dispatch}", refs::CANDIDATES),
            parent: parent.to_owned(),
            tree: tree.to_owned(),
            object: String::new(),
            timestamp: preserved / 1_000,
            author: IDENTITY,
            subject: SUBJECT,
        };
        let body = value.body();
        let bytes = format!("commit {}\0{body}", body.len());
        // Match the existing Git object format only. The publication seal
        // and the complete text comparison remain independent requirements.
        value.object = match parent.len() {
            40 => hex::encode(Sha1::digest(bytes.as_bytes())),
            64 => hex::encode(Sha256::digest(bytes.as_bytes())),
            _ => return Err(changed()),
        };
        Ok(value)
    }

    pub(super) fn vacant(&self, common: &Path, listing: &[u8]) -> Result<()> {
        if !listing.is_empty() {
            return Err(changed());
        }
        // An empty listing alone misses dangling loose references. Walk
        // from the checked common directory, rejecting links and blockers.
        let mut at = common.to_owned();
        for part in self.reference.split('/') {
            at.push(part);
            match at.symlink_metadata() {
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
                Ok(meta) if meta.is_dir() && !meta.is_symlink() => {}
                _ => return Err(changed()),
            }
        }
        Err(changed())
    }
}

pub(super) fn preview(
    repo: &Repo,
    entry: &Entry,
    check: &impl Fn() -> Result<()>,
) -> Result<Candidate> {
    let candidate = Candidate::for_entry(entry)?;
    let listing = objects::read_object(
        repo,
        &[
            "for-each-ref",
            "--count=1",
            "--format=%(refname)",
            &candidate.reference,
        ],
        1024,
        check,
    )?;
    candidate.vacant(&repo.common, &listing)?;
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2851_plan_has_one_immutable_parent_and_no_project_or_account_text() {
        for (width, object) in [
            (40, "d42750e5d8f4da0d204a5a199dc2b7da187f3743"),
            (
                64,
                "dd9ea681493c36b917be4f1bdc8ae88eb343af430891e6cc77390f8849191aea",
            ),
        ] {
            let parent = "a".repeat(width);
            let tree = "b".repeat(width);
            let value =
                Candidate::proposed("task-1", "original", &parent, &tree, 1_700_000_000_456)
                    .unwrap();
            assert_eq!(
                value.body(),
                format!(
                    "tree {tree}\nparent {parent}\nauthor Taomni review <candidate@taomni.invalid> 1700000000 +0000\ncommitter Taomni review <candidate@taomni.invalid> 1700000000 +0000\n\nReview saved race winner\n"
                )
            );
            assert_eq!(value.object, object);
            assert_eq!(value.reference, "refs/taomni/candidates/task-1/original");
            assert_eq!(
                serde_json::to_value(&value)
                    .unwrap()
                    .as_object()
                    .unwrap()
                    .len(),
                7
            );
            assert_ne!(
                Candidate::proposed("task-1", "original", &tree, &parent, 1_700_000_000_456)
                    .unwrap()
                    .object,
                object
            );
            assert_ne!(
                Candidate::proposed("task-1", "original", &parent, &tree, 1_700_000_001_456)
                    .unwrap()
                    .object,
                object
            );
        }
    }

    #[test]
    fn r2852_never_treat_a_listed_or_ambiguous_destination_as_available() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        for (task, dispatch, old, new, at) in [
            ("../name", "d", &a, &b, 1000),
            ("t", "x.lock", &a, &b, 1000),
            ("t", "d", &a, &a, 1000),
            ("t", "d", &a, &"b".repeat(64), 1000),
            ("t", "d", &"0".repeat(40), &b, 1000),
            ("t", "d", &a, &b, -1),
            ("t", "d", &a, &b, i64::MAX),
        ] {
            assert!(Candidate::proposed(task, dispatch, old, new, at).is_err());
        }
        let candidate = Candidate::proposed("t", "d", &a, &b, 1000).unwrap();
        for listed in [
            "refs/taomni/candidates/t/d\n",
            "refs/taomni/candidates/t/d/other\n",
            "\n",
        ] {
            assert!(candidate.vacant(Path::new("."), listed.as_bytes()).is_err());
        }
    }
}
