//! A bounded plain-text tail, never an ANSI emulator or a command parser.
//! Split UTF-8 sequences and split control strings survive read boundaries.
//! Only completed OSC counts are displayed. Their payloads are discarded.
use super::{Result, denied};
use zeroize::Zeroizing;

const TAIL: usize = 16 * 1024;
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Default, Clone, Copy)]
enum Control {
    #[default]
    Plain,
    Escape,
    Csi,
    String {
        osc: bool,
        escape: bool,
    },
}

#[derive(Default)]
pub(super) struct Screen {
    control: Control,
    carry: Vec<u8>,
    tail: Zeroizing<String>,
    pub bytes: u64,
    rendered: usize,
    pub truncated: bool,
    pub hints: u64,
    pub blocked: bool,
}

// Track rendered text across truncation. An echo or a control-only change
// never suffices to offer another line. Output still requires human review.
pub(super) struct Anchor {
    at: usize,
    echo: [u8; 32],
}

impl Screen {
    pub(super) fn anchor(&self, prompt: &str) -> Anchor {
        use sha2::{Digest, Sha256};
        Anchor {
            at: self.rendered,
            echo: Sha256::digest(prompt.as_bytes()).into(),
        }
    }

    pub(super) fn changed_since(&self, anchor: &Anchor) -> bool {
        use sha2::{Digest, Sha256};
        let changed = self.rendered.saturating_sub(anchor.at);
        let from = self.tail.len().saturating_sub(changed);
        self.tail.get(from..).is_some_and(|text| {
            text.lines().any(|line| {
                let line = line.trim();
                !line.is_empty() && <[u8; 32]>::from(Sha256::digest(line.as_bytes())) != anchor.echo
            })
        })
    }

    pub(super) fn text(&self) -> &str {
        &self.tail
    }

    pub(super) fn clear(&mut self) {
        use zeroize::Zeroize;
        self.tail.zeroize();
        self.carry.zeroize();
        self.blocked = true;
    }

    pub(super) fn readable(&self) -> bool {
        !self.blocked
            && self.carry.is_empty()
            && matches!(self.control, Control::Plain)
            && !self.tail.trim().is_empty()
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<()> {
        self.bytes = self
            .bytes
            .checked_add(bytes.len() as u64)
            .ok_or_else(denied)?;
        if self.bytes > MAX_BYTES || bytes.len() > 32 * 1024 {
            self.clear();
            return Err(denied());
        }
        let before = self.tail.len();
        let mut data = Zeroizing::new(std::mem::take(&mut self.carry));
        data.extend_from_slice(bytes);
        let mut rest = data.as_slice();
        while !rest.is_empty() {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    self.append(text);
                    break;
                }
                Err(bad) => {
                    let (valid, invalid) = rest.split_at(bad.valid_up_to());
                    self.append(std::str::from_utf8(valid).map_err(|_| denied())?);
                    if let Some(len) = bad.error_len() {
                        self.append("\u{fffd}");
                        rest = &invalid[len..];
                    } else {
                        self.carry.extend_from_slice(invalid);
                        break;
                    }
                }
            }
        }
        if super::super::pty_catalog::sensitive(&self.tail) {
            self.clear();
            return Err(denied());
        }
        self.rendered += self.tail.len() - before;
        if self.tail.len() > TAIL {
            let at = self.tail.ceil_char_boundary(self.tail.len() - TAIL);
            self.tail.drain(..at);
            self.truncated = true;
        }
        Ok(())
    }

    fn append(&mut self, text: &str) {
        use Control::*;
        for ch in text.chars() {
            self.control = match self.control {
                Plain => match ch {
                    '\x1b' => Escape,
                    '\u{9b}' => Csi,
                    '\u{9d}' => String {
                        osc: true,
                        escape: false,
                    },
                    '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}' => String {
                        osc: false,
                        escape: false,
                    },
                    '\r' => Plain,
                    '\n' | '\t' => {
                        self.tail.push(ch);
                        Plain
                    }
                    c if c.is_control()
                        || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200b}'..='\u{200f}'|'\u{feff}') =>
                    {
                        Plain
                    }
                    _ => {
                        self.tail.push(ch);
                        Plain
                    }
                },
                Escape => match ch {
                    '[' => Csi,
                    ']' => String {
                        osc: true,
                        escape: false,
                    },
                    'P' | 'X' | '^' | '_' => String {
                        osc: false,
                        escape: false,
                    },
                    '\x1b' | ' '..='/' => Escape,
                    _ => Plain,
                },
                Csi => match ch {
                    '@'..='~' => Plain,
                    '\x1b' => Escape,
                    _ => Csi,
                },
                String { osc, escape } => {
                    if ch == '\u{9c}' || (osc && ch == '\x07') || (escape && ch == '\\') {
                        if osc {
                            self.hints += 1;
                        }
                        Plain
                    } else {
                        String {
                            osc,
                            escape: ch == '\x1b',
                        }
                    }
                }
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r119_all_byte_splits_preserve_unicode_and_quarantine_terminal_controls() {
        let data="简\x1b[31m体\x1b[0m\x1b]52;c;private\x07🧪\x1b]133;D;0\x1b\\\x1bPpayload\x1b\\\u{202e}output\r\n".as_bytes();
        for split in 0..=data.len() {
            let mut s = Screen::default();
            s.push(&data[..split]).unwrap();
            s.push(&data[split..]).unwrap();
            assert_eq!(s.text(), "简体🧪output\n");
            assert_eq!(s.hints, 2);
            assert!(s.readable());
            assert_eq!(s.bytes, data.len() as u64);
        }
        let mut s = Screen::default();
        for b in data {
            s.push(&[*b]).unwrap();
        }
        assert_eq!(s.text(), "简体🧪output\n");
        assert_eq!(s.hints, 2);
    }

    #[test]
    fn r119_terminal_tail_is_bounded_and_hints_never_open_an_input_channel() {
        let mut s = Screen::default();
        s.push(b"\x1b]133;A\x07").unwrap();
        assert!(!s.readable());
        s.push("中".repeat(7000).as_bytes()).unwrap();
        assert!(s.truncated && s.text().len() <= TAIL && s.readable());
        s.push(b"\x1b]").unwrap();
        assert!(!s.readable());
        s.push(b"untrusted\x1b\\ok\xff").unwrap();
        assert!(s.text().ends_with("ok\u{fffd}"));
        s.push(b"sk-\x1b[31m").unwrap();
        assert!(s.push(b"proj-opaque").is_err());
        assert_eq!(s.text(), "");
        assert!(!s.readable());
        let mut s = Screen::default();
        s.bytes = MAX_BYTES;
        assert!(s.push(b"x").is_err() && s.blocked);
    }
}
