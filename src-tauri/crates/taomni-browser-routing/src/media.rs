//! Media grants are narrow. The caller owns one session per engine and
//! persists only explicit denials per identity, never camera/screen access.
use crate::site_permissions::{Capability, Key, Ledger};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Device {
    Microphone,
    Camera,
    Screen,
}

impl Device {
    pub fn bit(self) -> u32 {
        match self {
            Self::Microphone => 1,
            Self::Camera => 2,
            Self::Screen => 8,
        }
    }
    fn legacy(self) -> Option<Capability> {
        match self {
            Self::Microphone => Some(Capability::Microphone),
            Self::Camera => Some(Capability::Camera),
            Self::Screen => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Target {
    pub origin: String,
    pub top: String,
    pub device: Device,
}

fn secure(origin: &str) -> bool {
    origin.len() <= 512
        && origin.starts_with("https://")
        && Key::at(origin, Capability::Camera).is_ok_and(|key| key.origin == origin)
}

impl Target {
    pub fn valid(&self) -> bool {
        secure(&self.origin) && secure(&self.top)
    }
    pub fn parse(bit: u32, body: &[u8]) -> Option<Self> {
        if body.len() > 1025 {
            return None;
        }
        let (origin, top) = std::str::from_utf8(body).ok()?.split_once('\n')?;
        let device = match bit {
            1 => Device::Microphone,
            2 => Device::Camera,
            8 => Device::Screen,
            _ => return None,
        };
        let target = Self {
            origin: origin.into(),
            top: top.into(),
            device,
        };
        target.valid().then_some(target)
    }

    pub fn denied_by(&self, legacy: &Ledger) -> bool {
        if !self.valid() || legacy.validate().is_err() {
            return true;
        }
        let Some(capability) = self.device.legacy() else {
            return false;
        };
        legacy.rules.iter().any(|r| {
            !r.allow
                && r.key.origin == self.origin
                && (r.key.capability == capability
                    || r.key.capability == Capability::CameraMicrophone)
        })
    }
}

#[derive(Default)]
pub struct Session {
    allowed: BTreeSet<Target>,
    denied: BTreeSet<Target>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Ask,
    Deny,
    Session,
}

impl Session {
    pub fn decision(&self, target: &Target, explicit_deny: bool) -> Decision {
        if explicit_deny || !target.valid() || self.denied.contains(target) {
            Decision::Deny
        } else if target.device != Device::Screen && self.allowed.contains(target) {
            Decision::Session
        } else {
            Decision::Ask
        }
    }
    // Record session grants only after the native capture actually starts.
    pub fn started(&mut self, target: Target) {
        if target.valid()
            && target.device != Device::Screen
            && self.allowed.len() < 256
            && !self.denied.contains(&target)
        {
            self.allowed.insert(target);
        }
    }
    pub fn revoke_grant(&mut self, target: &Target) {
        self.allowed.remove(target);
    }
    pub fn forget(&mut self, target: &Target) {
        self.allowed.remove(target);
        self.denied.remove(target);
    }
    pub fn block(&mut self, target: Target) {
        self.forget(&target);
        if target.valid() && self.denied.len() < 256 {
            self.denied.insert(target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site_permissions::{Book, Choice, Rule};
    #[test]
    fn strict_origins_and_separate_embedding_and_capture_permissions() {
        for bad in [
            b"http://a.test\nhttps://top.test".as_slice(),
            b"https://a.test/path\nhttps://top.test",
            b"https://a.test\nhttps://user@top.test",
            b"https://a.test\nhttps://top.test\nhttps://other.test",
            b"null\nhttps://top.test",
            b"https://a.test\nhttps://top.test:443",
        ] {
            assert!(Target::parse(1, bad).is_none());
        }
        let body = b"https://a.test\nhttps://top.test";
        for mask in [0, 3, 4, 12, 15] {
            assert!(Target::parse(mask, body).is_none());
        }
        let mic = Target::parse(1, body).unwrap();
        let mut bucket = Session::default();
        bucket.started(mic.clone());
        assert_eq!(bucket.decision(&mic, false), Decision::Session);
        assert_eq!(bucket.decision(&mic, true), Decision::Deny);
        let other = Target::parse(1, b"https://a.test\nhttps://example.org").unwrap();
        assert_eq!(bucket.decision(&other, false), Decision::Ask);
        assert_eq!(
            bucket.decision(&Target::parse(2, body).unwrap(), false),
            Decision::Ask
        );
        let screen = Target::parse(8, body).unwrap();
        bucket.started(screen.clone());
        assert_eq!(bucket.decision(&screen, false), Decision::Ask);
        assert_eq!(Session::default().decision(&mic, false), Decision::Ask);
        bucket.forget(&mic);
        assert_eq!(bucket.decision(&mic, false), Decision::Ask);
        bucket.block(mic.clone());
        assert_eq!(bucket.decision(&mic, false), Decision::Deny);
    }

    #[test]
    fn old_webrtc_rules_are_neither_device_grants_nor_blanket_transport_denials() {
        let mic = Target::parse(1, b"https://site.test\nhttps://site.test").unwrap();
        let key = Key::at(&mic.origin, Capability::Webrtc).unwrap();
        let mut legacy = Ledger {
            rules: vec![Rule {
                key: key.clone(),
                allow: true,
                since: 1,
            }],
        };
        let mut book = Book::default();
        assert!(!mic.denied_by(&legacy));
        assert!(!book.realtime_allowed(&legacy, &key, false));
        assert!(book.realtime_allowed(&legacy, &key, true));
        book.apply(&mut legacy, key.clone(), Choice::AlwaysDeny, false, 2)
            .unwrap();
        assert!(!book.realtime_allowed(&legacy, &key, true));
        book.forget(&mut legacy, &key);
        assert!(book.realtime_allowed(&legacy, &key, true));
        let camera = Key::at(&mic.origin, Capability::Camera).unwrap();
        book.apply(&mut legacy, camera, Choice::AlwaysDeny, false, 3)
            .unwrap();
        assert!(!mic.denied_by(&legacy));
        assert!(
            Target {
                device: Device::Camera,
                ..mic
            }
            .denied_by(&legacy)
        );
        assert!(book.realtime_allowed(&legacy, &key, true));
    }
}
