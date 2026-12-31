//! Keep the chronological tail while projecting a filtered terminal view.
//! Split UTF-8 sequences and split control strings survive read boundaries.
//! Display only completed OSC counts and a fixed untrusted phase hint.
//! Payloads, including any reported status code, never leave the parser.
use super::{Result, denied, viewport};
use zeroize::Zeroizing;

#[path = "shell_indicator.rs"]
mod shell;

const TAIL: usize = 16 * 1024;
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Default, Clone, Copy)]
enum Control {
    #[default]
    Plain,
    Escape,
    Csi,
    SkipCsi,
    String {
        osc: bool,
        escape: bool,
    },
}

#[derive(Default)]
pub(super) struct Screen {
    control: Control,
    carry: Vec<u8>,
    csi: Zeroizing<String>,
    pub(super) display: viewport::Display,
    tail: Zeroizing<String>,
    capture: Option<Zeroizing<String>>,
    pub bytes: u64,
    rendered: usize,
    pub truncated: bool,
    pub hints: u64,
    osc: shell::Parser,
    pub(super) shell_hint: Option<shell::Hint>,
    pub blocked: bool,
}

// Track rendered text across truncation. An echo or a control-only change
// never suffices to offer another line. Output still requires human review.
pub(super) struct Anchor {
    at: usize,
    echo: [u8; 32],
    lines: Vec<[u8; 32]>,
}

impl Screen {
    pub(super) fn for_session(allow_capture: bool) -> Self {
        Self {
            capture: allow_capture.then(|| Zeroizing::new(String::with_capacity(65536))),
            ..Default::default()
        }
    }

    pub(super) fn captured(&self) -> Option<(&str, bool)> {
        let value = self.capture.as_ref()?;
        (!self.blocked
            && self.carry.is_empty()
            && matches!(self.control, Control::Plain)
            && !value.is_empty()
            && !viewport::restricted(value))
        .then_some((value.as_str(), self.rendered > value.len()))
    }

    pub(super) fn anchor(&self, prompt: &str) -> Anchor {
        use sha2::{Digest, Sha256};
        Anchor {
            at: self.rendered,
            lines: self.display.lines(),
            echo: Sha256::digest(prompt.as_bytes()).into(),
        }
    }

    pub(super) fn changed_since(&self, anchor: &Anchor) -> bool {
        use sha2::{Digest, Sha256};
        let mut prior = anchor.lines.clone();
        let appeared = self.display.lines().into_iter().any(|line| {
            if line == anchor.echo {
                return false;
            }
            if let Some(index) = prior.iter().position(|item| *item == line) {
                prior.swap_remove(index);
                return false;
            }
            true
        });
        if !appeared {
            return false;
        }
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
        self.capture = None;
        self.carry.zeroize();
        self.csi.zeroize();
        self.display = viewport::Display::default();
        self.osc = shell::Parser::default();
        self.shell_hint = None;
        self.blocked = true;
    }

    pub(super) fn readable(&self) -> bool {
        !self.blocked
            && self.carry.is_empty()
            && matches!(self.control, Control::Plain)
            && !self.tail.trim().is_empty()
            && !self.display.blank()
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<()> {
        if self.blocked {
            return Err(denied());
        }
        self.bytes = self
            .bytes
            .checked_add(bytes.len() as u64)
            .ok_or_else(denied)?;
        if self.bytes > MAX_BYTES || bytes.len() > 32 * 1024 {
            self.clear();
            return Err(denied());
        }
        let mut visible = Zeroizing::new(String::new());
        let before = self.tail.len();
        let mut data = Zeroizing::new(std::mem::take(&mut self.carry));
        data.extend_from_slice(bytes);
        let mut rest = data.as_slice();
        while !rest.is_empty() {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    self.append(text, &mut visible);
                    break;
                }
                Err(bad) => {
                    let (valid, invalid) = rest.split_at(bad.valid_up_to());
                    self.append(
                        std::str::from_utf8(valid).map_err(|_| denied())?,
                        &mut visible,
                    );
                    if let Some(len) = bad.error_len() {
                        // Replacement text may expand beyond the original byte
                        // count. Keep the existing display behavior, but there
                        // is no longer an exact UTF-8 capture for this session.
                        self.capture = None;
                        self.append("\u{fffd}", &mut visible);
                        rest = &invalid[len..];
                    } else {
                        self.carry.extend_from_slice(invalid);
                        break;
                    }
                }
            }
        }
        if viewport::restricted(&self.tail) || !self.display.update(&visible) {
            self.clear();
            return Err(denied());
        }
        // Append only bytes that passed the same chronological and display
        // checks as the visible tail. Never feed escape sequences to history.
        if let Some(history) = self.capture.as_mut() {
            let add = &self.tail[before..];
            let excess = (history.len() + add.len()).saturating_sub(65536);
            if excess > 0 {
                let cut = history.ceil_char_boundary(excess);
                history.drain(..cut);
            }
            history.push_str(add);
        }
        self.rendered += self.tail.len() - before;
        if self.tail.len() > TAIL {
            let at = self.tail.ceil_char_boundary(self.tail.len() - TAIL);
            self.tail.drain(..at);
            self.truncated = true;
        }
        Ok(())
    }

    fn append(&mut self, text: &str, visible: &mut String) {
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
                    '\r' | '\x08' => {
                        visible.push(ch);
                        Plain
                    }
                    c if (c.is_control() && !matches!(c, '\n' | '\t'))
                        || matches!(c,'\u{2028}'..='\u{202e}'|'\u{061c}'|'\u{2060}'..='\u{206f}'|'\u{200b}'..='\u{200f}'|'\u{feff}') =>
                    {
                        Plain
                    }
                    _ => {
                        self.tail.push(ch);
                        visible.push(ch);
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
                    '7' | '8' | 'M' | 'c' => {
                        visible.extend(['\x1b', ch]);
                        Plain
                    }
                    'D' | 'E' => {
                        if ch == 'E' {
                            visible.push('\r');
                        }
                        visible.push('\n');
                        Plain
                    }
                    '\x1b' | ' '..='/' => Escape,
                    _ => Plain,
                },
                Csi | SkipCsi => match ch {
                    '@'..='~' => {
                        if matches!(self.control, Csi) {
                            viewport::instruction(&self.csi, ch, visible);
                        }
                        self.csi.clear();
                        Plain
                    }
                    '\x1b' => {
                        self.csi.clear();
                        Escape
                    }
                    '0'..='9' | ';' | '?' if matches!(self.control, Csi) && self.csi.len() < 64 => {
                        self.csi.push(ch);
                        Csi
                    }
                    _ => SkipCsi,
                },
                String { osc, escape } => {
                    let st = escape && ch == '\\';
                    // A pending ESC belongs to the payload unless followed
                    // by a backslash. Never silently discard an extra byte.
                    if osc && escape && !st {
                        self.osc.feed('\x1b');
                    }
                    if ch == '\u{9c}' || (osc && ch == '\x07') || st {
                        if osc {
                            self.hints += 1;
                            if let Some(hint) = self.osc.finish(self.hints) {
                                self.shell_hint = Some(hint);
                            }
                        }
                        Plain
                    } else {
                        if osc && ch != '\x1b' {
                            self.osc.feed(ch);
                        }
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
