//! Recognize a deliberately small OSC 133 vocabulary while discarding
//! the payload. A child can emit any of these bytes without a shell.
//! Reports are for display only and never supply exit or input authority.
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in super::super) enum Phase {
    PromptStart,
    CommandStart,
    OutputStart,
    CommandEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(in super::super) struct Hint {
    phase: Phase,
    ordinal: u64,
}

// The longest accepted body is 133;D;255. Keep grammar state only, even
// for arbitrarily long titles, clipboard sequences, or malformed controls.
#[derive(Default, Clone, Copy)]
pub(super) enum Parser {
    #[default]
    Start,
    One,
    Thirteen,
    Family,
    Separator,
    Complete(Phase),
    Status,
    Zero,
    Nonzero(u8),
    Discard,
}

impl Parser {
    pub(super) fn feed(&mut self, ch: char) {
        use Parser::*;
        use Phase::*;
        *self = match (*self, ch) {
            (Start, '1') => One,
            (One, '3') => Thirteen,
            (Thirteen, '3') => Family,
            (Family, ';') => Separator,
            (Separator, 'A') => Complete(PromptStart),
            (Separator, 'B') => Complete(CommandStart),
            (Separator, 'C') => Complete(OutputStart),
            (Separator, 'D') => Complete(CommandEnd),
            (Complete(CommandEnd), ';') => Status,
            (Status, '0') => Zero,
            (Status, '1'..='9') => Nonzero(ch as u8 - b'0'),
            (Nonzero(value), '0'..='9') => value
                .checked_mul(10)
                .and_then(|v| v.checked_add(ch as u8 - b'0'))
                .map_or(Discard, Nonzero),
            _ => Discard,
        };
    }

    pub(super) fn finish(&mut self, ordinal: u64) -> Option<Hint> {
        let phase = match std::mem::take(self) {
            Self::Complete(phase) => phase,
            Self::Zero | Self::Nonzero(_) => Phase::CommandEnd,
            _ => return None,
        };
        Some(Hint { phase, ordinal })
    }
}
