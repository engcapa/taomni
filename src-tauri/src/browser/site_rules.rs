//! Website choices belong to the physical browser actor, not to the shell,
//! account name, engine default profile or portable archive. An empty or
//! private-context inspection never creates storage. Writers hold Inner.
use super::{
    crypto,
    model::BrowserError,
    paths,
    service::{BrowserService, Inner},
};
use serde::Serialize;
use std::{collections::BTreeSet, io::Read};
use taomni_browser_routing::site_permissions::{Book, Capability, Choice, Key, Ledger, Rule};
const FILE: &str = "site-decisions-v1.sealed";
const AAD: &str = "browser-site-decisions:v1";
const OLD: &str = "browser-popup-origins-v1";
const MAX: u64 = 2 * 1024 * 1024;
fn disk() -> BrowserError {
    BrowserError::storage("site-permissions-storage")
}
fn bytes(s: &BrowserService, name: &str) -> Result<Option<Vec<u8>>, BrowserError> {
    let dir = paths::private_dir(&s.paths);
    if !paths::ensure_beneath(&s.paths.data, &dir, false)? {
        return Ok(None);
    }
    let p = dir.join(name);
    match std::fs::symlink_metadata(&p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if !crate::plugin::data_contract::is_link(&m) && m.is_file() && m.len() <= MAX => {}
        _ => return Err(disk()),
    }
    let mut v = Vec::new();
    crate::plugin::data_contract::open_regular(&p)
        .map_err(|_| disk())?
        .take(MAX + 1)
        .read_to_end(&mut v)
        .map_err(|_| disk())?;
    if v.len() as u64 > MAX {
        return Err(disk());
    }
    Ok(Some(v))
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SiteRuleRow {
    pub capability: Capability,
    pub allow: bool,
    pub duration: &'static str,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SiteRules {
    pub revision: u64,
    pub rows: Vec<SiteRuleRow>,
}
impl BrowserService {
    pub(super) fn site_ledger(&self) -> Result<Ledger, BrowserError> {
        if self.paths.private_browser() {
            return Ok(Ledger::default());
        }
        if let Some(sealed) = bytes(self, FILE)? {
            let l: Ledger = serde_json::from_slice(&crypto::open_bytes(&self.paths, AAD, &sealed)?)
                .map_err(|_| disk())?;
            l.validate().map_err(|_| disk())?;
            return Ok(l);
        }
        // A pre-upgrade allow list had no timestamps. Preserve only exact
        // HTTP(S) origins for its original popup capability; never widen it.
        let mut l = Ledger::default();
        if let Some(sealed) = bytes(self, OLD)? {
            let rows: BTreeSet<String> =
                serde_json::from_slice(&crypto::open_bytes(&self.paths, OLD, &sealed)?)
                    .map_err(|_| disk())?;
            if rows.len() > 2048 {
                return Err(disk());
            }
            for origin in rows {
                let key = Key::at(&origin, Capability::Popup).map_err(|_| disk())?;
                if key.origin != origin {
                    return Err(disk());
                }
                l.rules.push(Rule {
                    key,
                    allow: true,
                    since: 0,
                });
            }
        }
        l.validate().map_err(|_| disk())?;
        Ok(l)
    }
    fn save_site_rules(&self, l: &Ledger) -> Result<(), BrowserError> {
        if self.paths.private_browser() {
            return Err(BrowserError::policy_denied("private-site-storage"));
        }
        l.validate().map_err(|_| disk())?;
        let data = serde_json::to_vec(l).map_err(|_| disk())?;
        if data.len() as u64 > MAX - 128 {
            return Err(disk());
        }
        let sealed = crypto::seal_bytes(&self.paths, AAD, &data)?;
        let dir = paths::ensure_private_dir(&self.paths, None)?;
        // Write the empty ledger too: a revoked legacy allow must never be
        // reimported on restart. Drop the retired file after durable replacement.
        super::download::write_private_atomic(&dir, FILE, &sealed)?;
        let _ = std::fs::remove_file(dir.join(OLD));
        Ok(())
    }
    fn edit_site_rules<R>(
        &self,
        i: &mut Inner,
        f: impl FnOnce(&mut Book, &mut Ledger) -> Result<R, BrowserError>,
    ) -> Result<R, BrowserError> {
        let before = self.site_ledger()?;
        let mut after = before.clone();
        let mut book = i.site_rules.clone();
        let r = f(&mut book, &mut after)?;
        if before != after {
            self.save_site_rules(&after)?;
        }
        i.site_rules = book;
        Ok(r)
    }
    pub(super) fn site_decide(
        &self,
        i: &mut Inner,
        k: Key,
        c: Choice,
    ) -> Result<bool, BrowserError> {
        self.edit_site_rules(i, |b, l| {
            b.apply(
                l,
                k,
                c,
                self.paths.private_browser(),
                super::store::now_ms(),
            )
            .map_err(BrowserError::policy_denied)
        })
    }
    pub(super) fn site_decide_many(
        &self,
        i: &mut Inner,
        keys: &[Key],
        choice: Choice,
    ) -> Result<(), BrowserError> {
        self.edit_site_rules(i, |b, l| {
            let now = super::store::now_ms();
            for k in keys {
                b.apply(l, k.clone(), choice, self.paths.private_browser(), now)
                    .map_err(BrowserError::policy_denied)?;
            }
            Ok(())
        })
    }
    pub(super) fn site_decision(&self, i: &Inner, k: &Key) -> Result<Option<bool>, BrowserError> {
        Ok(i.site_rules.decision(&self.site_ledger()?, k))
    }
    pub(super) fn forget_site_rule(&self, i: &mut Inner, k: &Key) -> Result<(), BrowserError> {
        self.edit_site_rules(i, |b, l| {
            b.forget(l, k);
            Ok(())
        })
    }
    pub(super) fn clear_site_rule_category(
        &self,
        i: &mut Inner,
        since: u64,
        until: u64,
        external: bool,
    ) -> Result<(), BrowserError> {
        self.edit_site_rules(i, |b, l| {
            b.clear_category(l, since, until, external);
            Ok(())
        })
    }
    pub(super) fn clear_site_rules_since(
        &self,
        i: &mut Inner,
        since: u64,
    ) -> Result<(), BrowserError> {
        self.edit_site_rules(i, |b, l| {
            b.clear_since(l, since);
            Ok(())
        })
    }
    pub(super) fn site_rule_rows(
        &self,
        i: &Inner,
        origin: &str,
    ) -> Result<SiteRules, BrowserError> {
        super::session_ops::ensure_not_vault_locked(i)?;
        let rows = i
            .site_rules
            .list(&self.site_ledger()?, origin)
            .into_iter()
            .map(|(r, duration)| SiteRuleRow {
                capability: r.key.capability,
                allow: r.allow,
                duration,
            })
            .collect();
        Ok(SiteRules {
            revision: i.site_rules.revision(),
            rows,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::tests::harness::{GENERATION, Harness};
    #[test]
    fn sealed_choices_survive_actor_restart_but_session_and_private_choices_do_not() {
        let h = Harness::new();
        let k = Key::at(
            "https://fixture.test/path?secret-fixture",
            Capability::Popup,
        )
        .unwrap();
        let s = &h.service;
        assert!(s.site_decision(&s.lock(), &k).unwrap().is_none());
        assert!(!paths::key_path(&s.paths).exists());
        s.site_decide(&mut s.lock(), k.clone(), Choice::AllowSession)
            .unwrap();
        assert!(!paths::private_dir(&s.paths).join(FILE).exists());
        let restarted = BrowserService::new(h.paths.clone(), GENERATION.into());
        assert_eq!(
            restarted.site_decision(&restarted.lock(), &k).unwrap(),
            None
        );
        s.site_decide(&mut s.lock(), k.clone(), Choice::AlwaysDeny)
            .unwrap();
        let file = std::fs::read(paths::private_dir(&s.paths).join(FILE)).unwrap();
        assert!(!file.windows(7).any(|w| w == b"fixture"));
        assert_eq!(
            restarted.site_decision(&restarted.lock(), &k).unwrap(),
            Some(false)
        );
        let mut pp = h.paths.clone();
        pp.browser_partition = Some(pp.data.join("browser/private-sessions/mock-private"));
        let privs = BrowserService::new(pp, GENERATION.into());
        privs
            .site_decide(&mut privs.lock(), k.clone(), Choice::AlwaysAllow)
            .unwrap();
        assert_eq!(privs.site_decision(&privs.lock(), &k).unwrap(), Some(true));
        assert!(!paths::private_dir(&privs.paths).exists());
        assert_eq!(s.site_decision(&s.lock(), &k).unwrap(), Some(false));
        s.forget_site_rule(&mut s.lock(), &k).unwrap();
        assert_eq!(
            restarted.site_decision(&restarted.lock(), &k).unwrap(),
            None
        );
    }
    #[test]
    fn revoking_legacy_popup_tombstones_it_and_corrupt_records_never_grant() {
        let h = Harness::new();
        let s = &h.service;
        let k = Key::at("https://fixture.test", Capability::Popup).unwrap();
        let v = crypto::seal_bytes(&s.paths, OLD, br#"["https://fixture.test"]"#).unwrap();
        let dir = paths::private_dir(&s.paths);
        std::fs::write(dir.join(OLD), &v).unwrap();
        assert_eq!(s.site_decision(&s.lock(), &k).unwrap(), Some(true));
        s.forget_site_rule(&mut s.lock(), &k).unwrap();
        // Simulate undeletable legacy data after the replacement was flushed.
        std::fs::write(dir.join(OLD), v).unwrap();
        assert_eq!(s.site_decision(&s.lock(), &k).unwrap(), None);
        std::fs::write(dir.join(FILE), b"invalid-fixture").unwrap();
        assert!(s.site_decision(&s.lock(), &k).is_err());
    }
}
