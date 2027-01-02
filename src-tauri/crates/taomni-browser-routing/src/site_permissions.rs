//! Origin- and capability-specific website decisions. The owning application
//! supplies one physically independent book per context; this API has no
//! global allow switch, wildcard origin, renderer credentials or future grant.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use url::Url;
const LIMIT: usize = 2048;
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    Camera,
    Microphone,
    CameraMicrophone,
    Geolocation,
    Notifications,
    ClipboardRead,
    Popup,
    AutomaticDownloads,
    LocalNetwork,
    Autoplay,
    Webrtc,
    External(String),
}
impl Capability {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "camera" => Self::Camera,
            "microphone" => Self::Microphone,
            "camera-microphone" => Self::CameraMicrophone,
            "geolocation" => Self::Geolocation,
            "notifications" => Self::Notifications,
            "clipboard-read" => Self::ClipboardRead,
            "popup" => Self::Popup,
            "automatic-downloads" => Self::AutomaticDownloads,
            "local-network" => Self::LocalNetwork,
            "autoplay" => Self::Autoplay,
            "webrtc" => Self::Webrtc,
            _ => return None,
        })
    }
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Key {
    pub origin: String,
    pub capability: Capability,
}
impl Key {
    pub fn at(raw: &str, capability: Capability) -> Result<Self, &'static str> {
        if raw.len() > 8192 || raw.chars().any(char::is_control) {
            return Err("site-origin");
        }
        let u = Url::parse(raw).map_err(|_| "site-origin")?;
        if !matches!(u.scheme(), "https" | "http")
            || u.host().is_none()
            || !u.username().is_empty()
            || u.password().is_some()
        {
            return Err("site-origin");
        }
        if let Capability::External(ref proto) = capability
            && (proto.len() > 32
                || !proto.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                || !proto.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')
                })
                || matches!(
                    proto.as_str(),
                    "file" | "data" | "javascript" | "http" | "https" | "tauri" | "taomni-preview"
                ))
        {
            return Err("site-protocol");
        }
        Ok(Self {
            origin: u.origin().ascii_serialization(),
            capability,
        })
    }
    fn valid(&self) -> bool {
        Self::at(&self.origin, self.capability.clone()).is_ok_and(|v| v == *self)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Choice {
    AllowOnce,
    AllowSession,
    AlwaysAllow,
    Deny,
    AlwaysDeny,
}
impl Choice {
    pub fn allows(self) -> bool {
        matches!(
            self,
            Self::AllowOnce | Self::AllowSession | Self::AlwaysAllow
        )
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Rule {
    pub key: Key,
    pub allow: bool,
    pub since: u64,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    pub rules: Vec<Rule>,
}
impl Ledger {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.rules.len() > LIMIT
            || self.rules.iter().any(|r| !r.key.valid())
            || self.rules.windows(2).any(|w| w[0].key >= w[1].key)
        {
            Err("site-permissions-invalid")
        } else {
            Ok(())
        }
    }
    fn set(&mut self, r: Rule) -> Result<(), &'static str> {
        match self.rules.binary_search_by(|x| x.key.cmp(&r.key)) {
            Ok(n) => self.rules[n] = r,
            Err(n) if self.rules.len() < LIMIT => self.rules.insert(n, r),
            _ => return Err("site-permissions-full"),
        };
        Ok(())
    }
    pub fn clear_since(&mut self, since: u64) {
        self.rules.retain(|r| r.since < since);
    }
}
#[derive(Debug, Clone, Default)]
pub struct Book {
    session: BTreeMap<Key, Rule>,
    revision: u64,
}
impl Book {
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// V3 transport eligibility comes from the verified route. Old origin
    /// exceptions never establish that proof. Explicit denials still win.
    pub fn realtime_allowed(&self, d: &Ledger, k: &Key, chrome_verified: bool) -> bool {
        chrome_verified
            && k.capability == Capability::Webrtc
            && k.valid()
            && d.validate().is_ok()
            && !self.session.get(k).is_some_and(|r| !r.allow)
            && !d.rules.iter().any(|r| &r.key == k && !r.allow)
    }

    pub fn decision(&self, d: &Ledger, k: &Key) -> Option<bool> {
        // Origin-only rules cannot prove the native WebRTC route. Never
        // replay a stored exception, including one from an older ledger.
        if k.capability == Capability::Webrtc {
            return Some(false);
        }
        self.session
            .get(k)
            .or_else(|| {
                d.rules
                    .binary_search_by(|v| v.key.cmp(k))
                    .ok()
                    .map(|i| &d.rules[i])
            })
            .map(|r| r.allow)
    }
    /// A one-time answer is returned only to the original native request by
    /// the caller. A private context never writes a durable row, even for
    /// AlwaysAllow/AlwaysDeny. Session denial is used only for private AlwaysDeny.
    pub fn apply(
        &mut self,
        d: &mut Ledger,
        k: Key,
        choice: Choice,
        temporary: bool,
        now: u64,
    ) -> Result<bool, &'static str> {
        if !k.valid() {
            return Err("site-origin");
        }
        if k.capability == Capability::Webrtc && choice.allows() {
            return Err("webrtc-route-unverified");
        }
        let r = Rule {
            key: k.clone(),
            allow: choice.allows(),
            since: now,
        };
        match choice {
            Choice::AllowOnce | Choice::Deny => {}
            Choice::AllowSession => {
                if !self.session.contains_key(&k) && self.session.len() >= LIMIT {
                    return Err("site-permissions-full");
                }
                self.session.insert(k, r);
            }
            Choice::AlwaysAllow | Choice::AlwaysDeny if temporary => {
                if !self.session.contains_key(&k) && self.session.len() >= LIMIT {
                    return Err("site-permissions-full");
                }
                self.session.insert(k, r);
            }
            _ => {
                d.set(r)?;
                self.session.remove(&k);
            }
        };
        self.revision = self.revision.saturating_add(1);
        Ok(choice.allows())
    }
    pub fn forget(&mut self, d: &mut Ledger, k: &Key) {
        self.session.remove(k);
        d.rules.retain(|r| &r.key != k);
        self.revision = self.revision.saturating_add(1);
    }
    pub fn clear_since(&mut self, d: &mut Ledger, since: u64) {
        self.session.retain(|_, r| r.since < since);
        d.clear_since(since);
        self.revision = self.revision.saturating_add(1);
    }
    pub fn clear_category(&mut self, d: &mut Ledger, since: u64, until: u64, external: bool) {
        let remove = |r: &Rule| {
            (since..=until).contains(&r.since)
                && matches!(r.key.capability, Capability::External(_)) == external
        };
        self.session.retain(|_, r| !remove(r));
        d.rules.retain(|r| !remove(r));
        self.revision = self.revision.saturating_add(1);
    }
    pub fn list(&self, d: &Ledger, origin: &str) -> Vec<(Rule, &'static str)> {
        self.all(d)
            .into_iter()
            .filter(|(r, _)| r.key.origin == origin)
            .collect()
    }
    pub fn all(&self, d: &Ledger) -> Vec<(Rule, &'static str)> {
        let mut rows = d
            .rules
            .iter()
            .map(|r| (r.key.clone(), (r.clone(), "persistent")))
            .collect::<BTreeMap<_, _>>();
        for (k, r) in &self.session {
            rows.insert(k.clone(), (r.clone(), "session"));
        }
        rows.into_values()
            .filter(|(rule, _)| !(rule.allow && rule.key.capability == Capability::Webrtc))
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn webrtc_cannot_be_authorized_by_an_origin_only_decision() {
        let key = Key::at("https://example.test", Capability::Webrtc).unwrap();
        let mut book = Book::default();
        let mut ledger = Ledger::default();
        for private in [false, true] {
            for choice in [Choice::AllowOnce, Choice::AllowSession, Choice::AlwaysAllow] {
                assert_eq!(
                    book.apply(&mut ledger, key.clone(), choice, private, 1),
                    Err("webrtc-route-unverified")
                );
            }
        }
        assert_eq!(book.revision(), 0);
        assert!(book.all(&ledger).is_empty());
        ledger
            .set(Rule {
                key: key.clone(),
                allow: true,
                since: 0,
            })
            .unwrap();
        assert_eq!(book.decision(&ledger, &key), Some(false));
        assert!(book.list(&ledger, &key.origin).is_empty());
        let popup = Key::at(&key.origin, Capability::Popup).unwrap();
        assert!(
            book.apply(&mut ledger, popup.clone(), Choice::AlwaysAllow, false, 2)
                .unwrap()
        );
        assert_eq!(book.decision(&ledger, &popup), Some(true));
        assert!(
            !book
                .apply(&mut ledger, key.clone(), Choice::AlwaysDeny, false, 3)
                .unwrap()
        );
        assert_eq!(book.list(&ledger, &key.origin).len(), 2);
    }

    #[test]
    fn all_five_choices_scope_and_independent_private_lifetime() {
        let key = Key::at("https://Example.test:443/a?fixture", Capability::Camera).unwrap();
        assert_eq!(key.origin, "https://example.test");
        for (choice, persist, session) in [
            (Choice::AllowOnce, false, false),
            (Choice::Deny, false, false),
            (Choice::AllowSession, false, true),
            (Choice::AlwaysAllow, true, false),
            (Choice::AlwaysDeny, true, false),
        ] {
            let mut disk = Ledger::default();
            let mut b = Book::default();
            assert_eq!(
                b.apply(&mut disk, key.clone(), choice, false, 60).unwrap(),
                choice.allows()
            );
            assert_eq!(
                b.decision(&disk, &key),
                if persist || session {
                    Some(choice.allows())
                } else {
                    None
                }
            );
            assert_eq!(
                Book::default().decision(&disk, &key),
                persist.then_some(choice.allows())
            );
            assert_eq!(
                b.decision(
                    &disk,
                    &Key::at("https://example.test", Capability::Microphone).unwrap()
                ),
                None
            );
            assert_eq!(
                b.decision(
                    &disk,
                    &Key::at("https://example.test:444", Capability::Camera).unwrap()
                ),
                None
            );
            b.forget(&mut disk, &key);
            assert!(b.list(&disk, &key.origin).is_empty());
            let mut temporary = Book::default();
            temporary
                .apply(&mut disk, key.clone(), choice, true, 61)
                .unwrap();
            assert!(disk.rules.is_empty());
            assert!(Book::default().decision(&disk, &key).is_none());
        }
    }
    #[test]
    fn untrusted_storage_and_origins_are_rejected_and_time_range_preserves_older_records() {
        let mut b = Book::default();
        let mut d = Ledger::default();
        assert!(Key::at("file:///tmp/test", Capability::Camera).is_err());
        assert!(Key::at("https://u:p@example.test", Capability::Popup).is_err());
        assert!(Key::at("https://example.test", Capability::External("file".into())).is_err());
        for (n, cap) in [(9, Capability::Camera), (10, Capability::Microphone)] {
            let k = Key::at("https://s.example", cap).unwrap();
            b.apply(&mut d, k, Choice::AlwaysAllow, false, n).unwrap();
        }
        b.clear_since(&mut d, 10);
        assert_eq!(d.rules.len(), 1);
        assert_eq!(d.rules[0].key.capability, Capability::Camera);
        d.rules[0].key.origin += "/private";
        assert!(d.validate().is_err());
    }
}
