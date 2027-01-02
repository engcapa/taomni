//! Strict, bounded device prompts. A response refers to an issued, local
//! request only. Origins, embedding and document IDs come from CEF.
use super::invalid;
use serde::Deserialize;
use std::{collections::BTreeMap, io};
use taomni_browser_routing::media::Target;

#[derive(Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Action {
    Deny,
    Block,
    AllowOnce,
    AllowSession,
    ShareDesktop,
    Revoke,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Answer {
    pub request: u32,
    pub document: u32,
    pub action: Action,
}

struct Prompt {
    document: u32,
    bit: u32,
    answered: bool,
    approved: bool,
}

#[derive(Default)]
pub(super) struct Requests {
    last: u32,
    prompts: BTreeMap<u32, Prompt>,
}

impl Requests {
    pub(super) fn issue(
        &mut self,
        document: u32,
        request: u32,
        bit: u32,
        body: &[u8],
    ) -> io::Result<()> {
        if document == 0
            || request != self.last + 1
            || request > i32::MAX as u32
            || self.prompts.len() >= 4
            || Target::parse(bit, body).is_none()
            || self.prompts.values().any(|p| p.bit == bit)
        {
            return Err(invalid());
        }
        self.last = request;
        self.prompts.insert(
            request,
            Prompt {
                document,
                bit,
                answered: false,
                approved: false,
            },
        );
        Ok(())
    }

    pub(super) fn command(&mut self, response: Answer, visible: bool) -> io::Result<()> {
        let Answer {
            request,
            document,
            action,
        } = response;
        if request == 0 || document == 0 || request > self.last {
            return Err(invalid());
        }
        // A reply can cross a cancellation in the other pipe. Keep the page
        // sequence, let CEF quietly discard it and never rebind the ID.
        let Some(pending) = self.prompts.get_mut(&request) else {
            return Ok(());
        };
        if pending.document != document
            || match action {
                Action::AllowOnce | Action::AllowSession => {
                    pending.bit == 8 || !visible || pending.answered
                }
                Action::ShareDesktop => pending.bit != 8 || !visible || pending.answered,
                Action::Block => !visible || pending.answered,
                Action::Deny => pending.answered,
                Action::Revoke => !pending.answered,
            }
        {
            return Err(invalid());
        }
        pending.answered = true;
        Ok(())
    }

    pub(super) fn outcome(&mut self, request: u32, document: u32, code: u32) -> io::Result<()> {
        let prompt = self.prompts.get(&request).ok_or_else(invalid)?;
        if code == 11
            && (!prompt.approved
                || !self.prompts.values().any(|other| {
                    other.document == document
                        && other.approved
                        && matches!((prompt.bit, other.bit), (2, 8) | (8, 2))
                }))
        {
            return Err(invalid());
        }
        if prompt.document != document
            // 7 is reserved for the host's local rule persistence error.
            || !matches!(code, 0..=6 | 8 | 9 | 11)
            || code == 11 && !matches!(prompt.bit, 2 | 8)
            || code == 9 && prompt.bit != 8
            || matches!(code, 1..=3 | 6 | 8 | 9 | 11) && !prompt.answered
        {
            return Err(invalid());
        }
        // 1 = approved but not capturing, 2 = native stream started,
        // 6 = revoking, 11 = aggregate video, no individual proof of start.
        if code == 1 {
            self.prompts.get_mut(&request).unwrap().approved = true;
        } else if !matches!(code, 2 | 6 | 11) {
            self.prompts.remove(&request);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn answer(action: Action) -> Answer {
        Answer {
            request: 1,
            document: 4,
            action,
        }
    }
    #[test]
    fn aggregate_video_needs_two_separately_approved_grants_in_one_document() {
        let mut flow = Requests::default();
        let text = b"https://a.test\nhttps://b.test";
        flow.issue(4, 1, 2, text).unwrap();
        flow.command(answer(Action::AllowOnce), true).unwrap();
        flow.outcome(1, 4, 1).unwrap();
        assert!(flow.outcome(1, 4, 11).is_err());
        flow.issue(4, 2, 8, text).unwrap();
        assert!(flow.outcome(2, 4, 11).is_err());
        let screen = |action| Answer {
            request: 2,
            ..answer(action)
        };
        flow.command(screen(Action::ShareDesktop), true).unwrap();
        assert!(flow.outcome(1, 4, 11).is_err());
        flow.outcome(2, 4, 1).unwrap();
        flow.outcome(1, 4, 11).unwrap();
        flow.outcome(2, 4, 11).unwrap();
        flow.command(screen(Action::Revoke), true).unwrap();
        flow.outcome(2, 4, 6).unwrap();
        flow.outcome(2, 4, 3).unwrap();
        assert!(flow.outcome(1, 4, 11).is_err());
        flow.outcome(1, 4, 3).unwrap();
    }

    #[test]
    fn screen_never_accepts_a_device_grant_and_late_replies_cannot_start_capture() {
        let mut flow = Requests::default();
        let text = b"https://a.test\nhttps://b.test";
        assert!(flow.issue(4, 1, 12, text).is_err());
        flow.issue(4, 1, 8, text).unwrap();
        assert!(flow.command(answer(Action::AllowSession), true).is_err());
        assert!(flow.command(answer(Action::AllowOnce), true).is_err());
        assert!(flow.command(answer(Action::ShareDesktop), false).is_err());
        assert!(flow.outcome(1, 4, 2).is_err());
        assert!(flow.outcome(1, 4, 8).is_err());
        assert!(flow.outcome(1, 4, 9).is_err());
        assert!(
            flow.command(
                Answer {
                    request: 2,
                    ..answer(Action::ShareDesktop)
                },
                true
            )
            .is_err()
        );
        flow.command(answer(Action::ShareDesktop), true).unwrap();
        assert!(flow.command(answer(Action::ShareDesktop), true).is_err());
        flow.outcome(1, 4, 1).unwrap();
        flow.outcome(1, 4, 2).unwrap();
        flow.command(answer(Action::Revoke), false).unwrap();
        flow.outcome(1, 4, 6).unwrap();
        flow.outcome(1, 4, 3).unwrap();
        flow.issue(5, 2, 1, text).unwrap();
        flow.command(answer(Action::AllowOnce), true).unwrap();
        assert!(flow.outcome(2, 5, 1).is_err());
        assert!(flow.outcome(2, 5, 7).is_err());
        assert!(flow.outcome(2, 5, 9).is_err());
        assert!(flow.outcome(2, 5, 10).is_err());
        assert!(flow.outcome(2, 5, 8).is_err());
        flow.command(
            Answer {
                request: 2,
                document: 5,
                action: Action::AllowOnce,
            },
            true,
        )
        .unwrap();
        assert!(flow.outcome(2, 5, 9).is_err());
        flow.outcome(2, 5, 8).unwrap();
        assert!(flow.outcome(2, 5, 2).is_err());
        assert!(
            serde_json::from_str::<Answer>(
                r#"{"request":1,"document":4,"action":"shareDesktop","source":"other"}"#
            )
            .is_err()
        );
    }
}
