//! The SDK lease is installation-wide. Each simultaneously running identity
//! additionally needs its own CEF singleton, process tree and runtime proof.
use super::contexts::{Root, Ticket, directory, ordinary};
use crate::{runtime::Owner, store::Store};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

const PRIMARY: &str = ".cef-primary.json";
pub(super) const ENGINES: &str = "engines";

fn denied() -> io::Error {
    io::Error::other("browser-profile-owner")
}

fn primary(store: &Store, default_id: &str) -> io::Result<Uuid> {
    if let Some(bytes) = store.read(PRIMARY)? {
        let value: String = serde_json::from_slice(&bytes).map_err(|_| denied())?;
        return super::id(&value).map_err(|_| denied());
    }
    let id = super::id(default_id).map_err(|_| denied())?;
    store
        .write(PRIMARY, &default_id, || Ok(()))
        .map_err(|_| denied())?;
    Ok(id)
}

#[cfg(any(
    test,
    all(unix, feature = "posix-cef-candidate"),
    all(
        windows,
        any(target_arch = "x86_64", target_arch = "aarch64"),
        feature = "windows-cef-candidate"
    )
))]
pub(super) fn recover(
    data: &Path,
    mut inspect: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    for name in [ENGINES, super::temporary::VOLATILE] {
        let folder = data.join(name);
        if !folder.try_exists()? {
            continue;
        }
        if !ordinary(&folder) {
            return Err(denied());
        }
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let id = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(denied)?;
            if super::id(id).is_err() || !ordinary(&path) {
                return Err(denied());
            }
            inspect(&path)?;
        }
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Owners {
    tickets: HashMap<Uuid, Ticket>,
}

impl Owners {
    pub(super) fn idle(&self) -> bool {
        self.tickets.is_empty()
    }
    pub(super) fn available(&self) -> bool {
        self.tickets
            .values()
            .filter(|t| t.shared())
            .all(Ticket::available)
    }

    pub(super) fn blocked(&self) -> Option<&'static str> {
        if self.tickets.values().any(|t| t.shared() && t.quarantined()) {
            Some("browser-profile-quarantined")
        } else {
            (!self.available()).then_some("browser-profile-retiring")
        }
    }

    pub(super) fn issue(&self, identity: Uuid) -> Option<&'static str> {
        let ticket = self.tickets.get(&identity)?;
        if ticket.quarantined() {
            Some("browser-profile-quarantined")
        } else {
            (!ticket.available()).then_some("browser-profile-retiring")
        }
    }

    pub(super) fn existing(&self, owner: &Owner) -> io::Result<Option<Uuid>> {
        if self.issue(owner.identity).is_some() {
            return Err(denied());
        }
        let Some(root) = self.tickets.get(&owner.identity).and_then(Ticket::active) else {
            return Ok(None);
        };
        root.pool.existing(owner)
    }

    pub(super) fn acquire(
        &mut self,
        store: &Store,
        default_id: &str,
        owner: &Owner,
        private: bool,
    ) -> io::Result<Arc<Root>> {
        self.tickets.retain(|_, ticket| !ticket.released());
        if !self.available() || self.issue(owner.identity).is_some() {
            return Err(denied());
        }
        if let Some(ticket) = self.tickets.get(&owner.identity) {
            return ticket.active().filter(|_| !private).ok_or_else(denied);
        }
        let data = store.data_path();
        let root = if private {
            Root::temporary(data, owner)?
        } else if owner.identity == primary(store, default_id)? {
            // Preserve the first V2 root, including its existing Local State
            // and the original recovery marker path and Windows Job nonce.
            Root::claim(data, owner)?
        } else {
            let base = directory(data, ENGINES)?;
            let owner_root = directory(&base, &owner.identity.to_string())?;
            let root = Root::claim(&owner_root, owner)?;
            root.adopt(data, owner)?
        };
        self.tickets.insert(owner.identity, root.ticket());
        Ok(root)
    }
}

// A V2 installation may already contain a secondary cache. Move that exact
// directory only while the isolated root is leased. Return it on clean
// release so that an explicit rollback can open it. Never merge two trees.
pub(super) struct Borrowed {
    original: PathBuf,
    leased: PathBuf,
}

impl Borrowed {
    pub(super) fn acquire(
        data: &Path,
        isolated: &Path,
        identity: Uuid,
    ) -> io::Result<Option<Self>> {
        let id = identity.to_string();
        let original = directory(data, "cef")?.join(&id);
        let leased = isolated.join(&id);
        let marker = isolated.parent().ok_or_else(denied)?.join(".v2-cache");
        let returning = marker.try_exists()?;
        if returning
            && (!crate::store::unique(&fs::File::open(&marker)?)
                || marker.canonicalize()? != marker
                || fs::symlink_metadata(&marker)?.len() != 36
                || fs::read_to_string(&marker)? != id)
        {
            return Err(denied());
        }
        match (
            fs::symlink_metadata(&original),
            fs::symlink_metadata(&leased),
        ) {
            (Ok(_), Err(e)) if e.kind() == io::ErrorKind::NotFound && ordinary(&original) => {
                if !returning {
                    use std::io::Write;
                    let mut proof = fs::File::create_new(&marker)?;
                    proof.write_all(id.as_bytes())?;
                    proof.sync_all()?;
                }
                fs::rename(&original, &leased)?;
            }
            (Err(e), Ok(_)) if e.kind() == io::ErrorKind::NotFound && ordinary(&leased) => {
                if !returning {
                    return Ok(None);
                }
            }
            (Err(a), Err(b))
                if !returning
                    && a.kind() == io::ErrorKind::NotFound
                    && b.kind() == io::ErrorKind::NotFound =>
            {
                return Ok(None);
            }
            _ => return Err(denied()),
        }
        Ok(Some(Self { original, leased }))
    }

    pub(super) fn restore(&self) -> io::Result<()> {
        if !ordinary(&self.leased)
            || !ordinary(self.original.parent().ok_or_else(denied)?)
            || self.original.try_exists()?
        {
            return Err(denied());
        }
        fs::rename(&self.leased, &self.original)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;

    #[test]
    fn separate_quarantine_preserves_other_identities_but_never_revives_the_failed_marker() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
        let default = &session.settings.profile.default_id;
        let store = &session.store;
        let original = Owner {
            identity: super::super::id(default).unwrap(),
            generation: Uuid::new_v4(),
            surface: Uuid::new_v4(),
            window: Uuid::new_v4(),
            host: Uuid::new_v4(),
            route_revision: 1,
        };
        let mut owners = Owners::default();
        let first = owners.acquire(store, default, &original, false).unwrap();
        let separate = Owner {
            identity: Uuid::new_v4(),
            ..original.clone()
        };
        let root = owners.acquire(store, default, &separate, false).unwrap();
        let context = root.context(&separate, false).unwrap();
        let marker = context.root().parent().unwrap().join(".cef-owner");
        context.quarantine();
        drop((context, root));
        assert_eq!(
            owners.issue(separate.identity),
            Some("browser-profile-quarantined")
        );
        assert!(owners.acquire(store, default, &separate, false).is_err());
        assert!(marker.is_file());
        assert_eq!(owners.blocked(), None);
        assert!(Arc::ptr_eq(
            &first,
            &owners.acquire(store, default, &original, false).unwrap()
        ));
        first.context(&original, false).unwrap().quarantine();
        assert_eq!(owners.blocked(), Some("browser-profile-quarantined"));
        let fresh = Owner {
            identity: Uuid::new_v4(),
            ..original
        };
        assert!(owners.acquire(store, default, &fresh, false).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn overwritten_owner_nonce_invalidates_even_an_independent_root() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
        let owner = Owner {
            identity: Uuid::new_v4(),
            generation: Uuid::new_v4(),
            surface: Uuid::new_v4(),
            window: Uuid::new_v4(),
            host: Uuid::new_v4(),
            route_revision: 1,
        };
        let mut owners = Owners::default();
        let root = owners
            .acquire(
                &session.store,
                &session.settings.profile.default_id,
                &owner,
                false,
            )
            .unwrap();
        let context = root.context(&owner, false).unwrap();
        let marker = context.root().parent().unwrap().join(".cef-owner");
        let foreign = Uuid::new_v4().to_string();
        fs::write(&marker, &foreign).unwrap();
        assert_eq!(owners.blocked(), Some("browser-profile-quarantined"));
        assert!(!context.current());
        drop((context, root));
        assert_eq!(owners.blocked(), Some("browser-profile-quarantined"));
        assert_eq!(fs::read_to_string(marker).unwrap(), foreign);
    }

    #[test]
    fn concurrent_engines_have_distinct_roots_proofs_and_pools_and_do_not_lose_v2_data() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
        let store = &session.store;
        let data = store.data_path();
        let legacy = directory(data, "cef").unwrap();
        let default = &session.settings.profile.default_id;
        let mut owner = Owner {
            identity: super::super::id(default).unwrap(),
            generation: Uuid::new_v4(),
            surface: Uuid::new_v4(),
            window: Uuid::new_v4(),
            host: Uuid::new_v4(),
            route_revision: 1,
        };
        let mut owners = Owners::default();
        let first = owners.acquire(store, default, &owner, false).unwrap();
        let a = first.context(&owner, false).unwrap();
        owner.surface = Uuid::new_v4();
        let again = owners.acquire(store, default, &owner, false).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        owner.identity = Uuid::new_v4();
        let old = directory(&legacy, &owner.identity.to_string()).unwrap();
        fs::write(old.join("sentinel"), b"existing-profile").unwrap();
        let second = owners
            .acquire(store, &owner.identity.to_string(), &owner, false)
            .unwrap();
        let b = second.context(&owner, false).unwrap();
        assert_ne!(a.root(), b.root());
        let mut found = vec![];
        recover(data, |p| {
            found.push(p.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(found, vec![b.root().parent().unwrap().to_owned()]);
        assert!(!Arc::ptr_eq(&first.pool, &second.pool));
        assert!(!old.exists());
        assert_eq!(
            fs::read(b.cache().unwrap().join("sentinel")).unwrap(),
            b"existing-profile"
        );
        owner.identity = Uuid::new_v4();
        let private = owners.acquire(store, default, &owner, true).unwrap();
        let c = private.context(&owner, true).unwrap();
        assert_ne!(a.root(), c.root());
        assert_ne!(b.root(), c.root());
        assert!(c.cache().is_none());
        let temp = c.root().to_path_buf();
        drop((private, c));
        assert!(!temp.exists());
        drop((b, second));
        assert_eq!(fs::read(old.join("sentinel")).unwrap(), b"existing-profile");
        assert!(a.current());
        assert!(data.join(".cef-owner").exists());
        drop((a, first, again));
        assert!(!data.join(".cef-owner").exists());
    }
}
