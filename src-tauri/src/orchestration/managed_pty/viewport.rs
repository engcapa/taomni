//! Keep the current terminal presentation separate from the chronological
//! text tail. This parser has no callbacks, host actions or scrollback. Only
//! complete, bounded display instructions reach it from the stream filter.
use crate::orchestration::{executor::EphemeralSecretFilter, pty_catalog, search_projection};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::num::NonZeroU16;
use zeroize::{Zeroize, Zeroizing};

pub(super) const ROWS: u16 = 32;
pub(super) const COLUMNS: u16 = 120;
const MAX_TEXT: usize = 32 * 1024;

pub(super) struct Display(Box<vt100::Parser>);

impl Default for Display {
    fn default() -> Self {
        Self(Box::new(vt100::Parser::new(
            NonZeroU16::new(ROWS).unwrap(),
            NonZeroU16::new(COLUMNS).unwrap(),
            0,
        )))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Frame {
    rows: Vec<String>,
    columns: u16,
    cursor_row: u16,
    cursor_column: u16,
    cursor_visible: bool,
    alternate: bool,
}

impl Drop for Frame {
    fn drop(&mut self) {
        self.rows.zeroize();
    }
}

pub(super) fn restricted(text: &str) -> bool {
    pty_catalog::sensitive(text)
        || search_projection::restricted(text, &EphemeralSecretFilter::new(0, vec![]))
}

impl Display {
    pub(super) fn update(&mut self, input: &str) -> bool {
        if input.is_empty() {
            return true;
        }
        self.0.process(input.as_bytes());
        let text = Zeroizing::new(self.0.screen().contents());
        // Check both logical lines (including soft wraps) and the physical
        // rows separately. Cursor edits may assemble a marker absent in the tail.
        text.len() <= MAX_TEXT && !restricted(&text) && self.snapshot().valid()
    }

    pub(super) fn snapshot(&self) -> Frame {
        let screen = self.0.screen();
        let (row, col) = screen.cursor_position();
        Frame {
            rows: screen.rows(0, COLUMNS).collect(),
            columns: COLUMNS,
            cursor_row: row + 1,
            // Some terminals report one past the final column while wrap is pending.
            cursor_column: col.min(COLUMNS - 1) + 1,
            cursor_visible: !screen.hide_cursor(),
            alternate: screen.alternate_screen(),
        }
    }

    pub(super) fn blank(&self) -> bool {
        Zeroizing::new(self.0.screen().contents()).trim().is_empty()
    }

    // Retain no second copy of the terminal text in an input anchor. Repainting
    // the same view, moving the cursor, erasing lines or switching to a blank
    // alternate screen must not invite an additional line.
    pub(super) fn lines(&self) -> Vec<[u8; 32]> {
        let text = Zeroizing::new(self.0.screen().contents());
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(|line| Sha256::digest(line.as_bytes()).into())
            .collect()
    }
}

impl Frame {
    fn valid(&self) -> bool {
        self.rows.len() == usize::from(ROWS)
            && (1..=ROWS).contains(&self.cursor_row)
            && self.rows.iter().all(|line| line.len() <= 3072)
            && self.rows.iter().map(String::len).sum::<usize>() <= MAX_TEXT
            && !restricted(&Zeroizing::new(self.rows.join("\n")))
    }
}

// Position, scroll, erase and cursor visibility. Drop device queries, colors,
// links, clipboard, input modes and arbitrary window operations. Ignore large
// counts before terminal arithmetic, especially repeat and scroll operations.
pub(super) fn instruction(args: &str, command: char, out: &mut String) {
    if let Some(modes) = args.strip_prefix('?') {
        if matches!(command, 'h' | 'l') {
            for mode in modes.split(';') {
                if matches!(mode, "6" | "25" | "47" | "1049") {
                    out.push_str("\x1b[?");
                    out.push_str(mode);
                    out.push(command);
                }
            }
        }
        return;
    }
    let max_args = match command {
        'H' | 'f' | 'r' => 2,
        '@' | 'A'..='G' | 'J'..='M' | 'P' | 'S' | 'T' | 'X' | 'd' | '\u{60}' => 1,
        _ => return,
    };
    if args.split(';').count() > max_args
        || args
            .split(';')
            .any(|part| !part.is_empty() && !part.parse::<u16>().is_ok_and(|n| n <= 4096))
    {
        return;
    }
    out.push_str("\x1b[");
    out.push_str(args);
    out.push(command);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::managed_pty::screen::Screen;

    #[test]
    fn r264_cursor_redraw_alternate_buffer_and_quarantined_strings_survive_every_split() {
        let start = "old\rnew\x1b[K\r\ncover\x08t\x1b[?1049h\x1b[2J\x1b[3;4H中🌲\x1b[?25l";
        let data = format!("{start}\x1b]52;c;private\x1b\\\x1bPignored\x1b\\\u{202e}!");
        for at in 0..=data.len() {
            let mut s = Screen::default();
            s.push(&data.as_bytes()[..at]).unwrap();
            s.push(&data.as_bytes()[at..]).unwrap();
            assert_eq!(s.text(), "oldnew\ncovert中🌲!");
            let frame = s.display.snapshot();
            assert!(s.readable() && frame.alternate && !frame.cursor_visible);
            assert_eq!(frame.rows.len(), usize::from(ROWS));
            assert_eq!(frame.rows[2], "   中🌲!");
            assert_eq!((frame.cursor_row, frame.cursor_column), (3, 9));
            assert_eq!(frame.rows.concat(), "   中🌲!");
            s.push(b"\x1b[?1049l\x1b[?25h").unwrap();
            let main = s.display.snapshot();
            assert_eq!(main.rows[0], "new");
            assert_eq!(main.rows[1], "covet");
            assert!(!main.alternate && main.cursor_visible);
            assert_eq!((main.cursor_row, main.cursor_column), (2, 6));
            assert_eq!(s.hints, 1);
        }
    }

    #[test]
    fn r264_view_and_tail_have_separate_bounds_and_do_not_share_omitted_control_payloads() {
        let mut s = Screen::default();
        s.push("Y".repeat(20_000).as_bytes()).unwrap();
        assert!(s.truncated);
        for b in b"\x1b[2J\x1b[H\x1b[?25l\x1b[1;2H" {
            s.push(&[*b]).unwrap();
        }
        assert!(!s.readable());
        s.push(format!("\x1b[{}Hvisible\u{9b}2;4Htest", "2".repeat(8192)).as_bytes())
            .unwrap();
        let frame = s.display.snapshot();
        assert_eq!(&frame.rows[0], " visible");
        assert_eq!(&frame.rows[1], "   test");
        assert!(!frame.cursor_visible && s.readable());
        s.push(b"\x1b[32;120H!").unwrap();
        let edge = s.display.snapshot();
        assert_eq!((edge.cursor_row, edge.cursor_column), (ROWS, COLUMNS));
        assert!(edge.rows[31].ends_with('!'));
        s.clear();
        assert!(s.display.blank() && s.text().is_empty());
        assert!(s.push(b"stop").is_err());
    }

    #[test]
    fn r264_control_edits_cannot_assemble_protected_text_in_the_reviewed_view() {
        for prefix in ["passXXrd=example", "toXXn: example", "sk-xxoj-x"] {
            let repair = match &prefix[..2] {
                "pa" => "\x1b[5Gwo",
                "to" => "\x1b[3Gke",
                _ => "\x1b[4Gpr",
            };
            let mut s = Screen::default();
            s.push(prefix.as_bytes()).unwrap();
            assert!(s.push(repair.as_bytes()).is_err());
            assert!(s.blocked && s.display.blank() && s.text().is_empty());
        }
    }
}
