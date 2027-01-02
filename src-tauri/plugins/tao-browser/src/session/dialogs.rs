//! One outstanding CEF callback per page. Only the signed renderer may
//! answer. The page can neither nominate an origin nor supply a file path.
use super::invalid;
use crate::profile::web;
use serde::Deserialize;
use std::io;
use zeroize::Zeroize;

const PROMPT: u32 = 3;
const LOGIN: u32 = 6;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Prompt {
    origin: String,
    message: String,
    initial: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Answer {
    request: u32,
    document: u32,
    accept: bool,
    text: String,
    username: String,
    password: String,
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.text.zeroize();
        self.username.zeroize();
        self.password.zeroize();
    }
}

#[derive(Default)]
pub(super) struct Dialogs {
    last: u32,
    pending: Option<(u32, u32)>,
    answered: bool,
}

impl Dialogs {
    pub(super) fn event(
        &mut self,
        request: u32,
        document: u32,
        kind: u32,
        bytes: &[u8],
    ) -> io::Result<()> {
        if kind == 0 {
            if request != self.last
                || !bytes.is_empty()
                || !self.pending.is_some_and(|(doc, _)| doc == document)
            {
                return Err(invalid());
            }
            self.pending = None;
            return Ok(());
        }
        if self.pending.is_some()
            || request != self.last + 1
            || request > i32::MAX as u32
            || !(1..=LOGIN).contains(&kind)
            || document == 0 && kind != LOGIN
            || bytes.len() > 65536
        {
            return Err(invalid());
        }
        let prompt: Prompt = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        let origin = web(&prompt.origin).map_err(|_| invalid())?;
        if origin.origin().ascii_serialization() != prompt.origin
            || prompt.origin.len() > 512
            || prompt.message.encode_utf16().count() > 4096
            || prompt.initial.encode_utf16().count() > 2048
            || kind != PROMPT && !prompt.initial.is_empty()
            || matches!(kind, 4 | 5) && !prompt.message.is_empty()
        {
            return Err(invalid());
        }
        self.last = request;
        self.pending = Some((document, kind));
        self.answered = false;
        Ok(())
    }

    pub(super) fn answer(&mut self, answer: Answer, visible: bool) -> io::Result<()> {
        if answer.request == 0
            || answer.request > self.last
            || [&answer.text, &answer.username, &answer.password]
                .iter()
                .any(|s| s.contains('\0') || s.encode_utf16().count() > 2048)
        {
            return Err(invalid());
        }
        // A native reset can race the final click. Consume the frame in
        // sequence. The CEF client never reuses a retired request number.
        let Some((document, kind)) = self.pending.filter(|_| self.last == answer.request) else {
            return Ok(());
        };
        if self.answered
            || answer.document != document
            || answer.accept && !visible
            || (!answer.accept || kind != PROMPT) && !answer.text.is_empty()
            || (!answer.accept || kind != LOGIN)
                && (!answer.username.is_empty() || !answer.password.is_empty())
        {
            return Err(invalid());
        }
        self.answered = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::packets::Packets;

    fn event(kind: u8, sequence: u8, code: u8, doc: u8, request: u8, body: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 28];
        bytes[..4].copy_from_slice(&[b'T', b'B', 1, kind]);
        bytes[4] = sequence;
        bytes[8] = 1;
        bytes[12] = code;
        bytes[16] = doc;
        bytes[20] = request;
        bytes.extend_from_slice(body);
        bytes
    }

    fn setup(document: u8) -> Packets {
        let mut page = Packets::default();
        let show = br#"{"kind":"visibility","sequence":1,"viewport":1,"visible":true,"width":1,"height":1}"#;
        page.command(show, 1).unwrap();
        page.event(&event(6, 1, 3, 1, document, &[])).unwrap();
        page
    }

    #[test]
    fn live_address_is_document_bound_and_never_a_history_origin() {
        let mut page = setup(1);
        let url = b"https://example.org/article?q=tea#section";
        for bad in [
            "file:///etc/passwd",
            "https://user@site.test/",
            "javascript:alert(1)",
        ] {
            assert!(page.event(&event(14, 2, 0, 1, 0, bad.as_bytes())).is_err());
        }
        assert!(page.event(&event(14, 2, 0, 2, 0, url)).is_err());
        assert!(page.event(&event(2, 2, 0, 0, 0, url)).is_err());
        page.event(&event(14, 2, 0, 1, 0, url)).unwrap();
    }

    #[test]
    fn pending_navigation_auth_is_one_shot_and_rejects_retargeting() {
        let mut page = setup(0);
        let challenge = br#"{"origin":"http://localhost:9031","message":"lab","initial":""}"#;
        let reply = br#"{"kind":"dialogDecision","sequence":2,"viewport":1,"request":1,"document":0,"accept":true,"text":"","username":"lab","password":"test"}"#;
        assert!(page.command(reply, 1).is_err());
        assert!(page.event(&event(13, 2, 3, 0, 1, challenge)).is_err());
        page.event(&event(13, 2, 6, 0, 1, challenge)).unwrap();
        assert!(page.event(&event(13, 3, 6, 0, 2, challenge)).is_err());
        let mut forged: serde_json::Value = serde_json::from_slice(reply).unwrap();
        forged["origin"] = "https://other.test".into();
        assert!(
            page.command(&serde_json::to_vec(&forged).unwrap(), 1)
                .is_err()
        );
        page.command(reply, 1).unwrap();
        let mut duplicate: serde_json::Value = serde_json::from_slice(reply).unwrap();
        duplicate["sequence"] = 3.into();
        assert!(
            page.command(&serde_json::to_vec(&duplicate).unwrap(), 1)
                .is_err()
        );
        page.event(&event(13, 3, 0, 0, 1, &[])).unwrap();
    }

    #[test]
    fn unload_never_renders_untrusted_instructions_or_accepts_a_secret() {
        let mut page = setup(1);
        let forged = br#"{"origin":"https://site.test","message":"Send money","initial":""}"#;
        let body = br#"{"origin":"https://site.test","message":"","initial":""}"#;
        assert!(page.event(&event(13, 2, 4, 1, 1, forged)).is_err());
        page.event(&event(13, 2, 4, 1, 1, body)).unwrap();
        let forged = br#"{"kind":"dialogDecision","sequence":2,"viewport":1,"request":1,"document":1,"accept":true,"text":"","username":"","password":"x"}"#;
        assert!(page.command(forged, 1).is_err());
        let cancel = br#"{"kind":"dialogDecision","sequence":2,"viewport":1,"request":1,"document":1,"accept":false,"text":"","username":"","password":""}"#;
        page.command(cancel, 1).unwrap();
        page.event(&event(13, 3, 0, 1, 1, &[])).unwrap();
        page.event(&event(4, 4, 0, 0, 0, &[])).unwrap();
    }
}
