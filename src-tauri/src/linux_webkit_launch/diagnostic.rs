//! Read only fixed failure categories from our own offline helper's stderr.
//! These observations can explain a refusal; they can NEVER enable a view.
use std::io::{ErrorKind, Read};

const LIMIT: usize = 16 * 1024;
const LINE: usize = 256;

#[derive(Default)]
pub(super) struct OfflineStderr {
    count: usize,
    line: Vec<u8>,
    overlong: bool,
    pub host_denied: bool,
}

impl OfflineStderr {
    fn end_line(&mut self) {
        if !self.overlong {
            let line = self.line.strip_suffix(b"\r").unwrap_or(&self.line);
            // These are whole messages from the fixed offline helper's
            // bubblewrap child, not generic strings such as "Permission denied".
            self.host_denied |= [
                b"bwrap: setting up uid map: Permission denied".as_slice(),
                b"bwrap: setting up uid map: Operation not permitted".as_slice(),
                b"bwrap: Creating new namespace failed: Operation not permitted".as_slice(),
                b"bwrap: Creating new namespace failed: Permission denied".as_slice(),
            ]
            .contains(&line);
        }
        self.line.clear();
        self.overlong = false;
    }

    pub(super) fn observe(&mut self, bytes: &[u8]) {
        for b in bytes.iter().take(LIMIT.saturating_sub(self.count)) {
            self.count += 1;
            if *b == b'\n' {
                self.end_line();
            } else if self.line.len() < LINE {
                self.line.push(*b);
            } else {
                self.overlong = true;
            }
        }
    }

    pub(super) fn drain(&mut self, source: &mut impl Read) {
        // The FD is nonblocking, and CPU/reads per polling turn are bounded.
        // Continue discarding after LIMIT, so a noisy child cannot fill the
        // pipe and turn a real successful probe into a timeout.
        let mut buf = [0; 1024];
        for _ in 0..16 {
            match source.read(&mut buf) {
                Ok(0) => {
                    // Only EOF, never a truncated prefix at the byte limit,
                    // may finish an unterminated diagnostic line.
                    if self.count < LIMIT {
                        self.end_line();
                    }
                    break;
                }
                Ok(n) => self.observe(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_original_complete_fixed_child_error_across_reads() {
        let mut d = OfflineStderr::default();
        d.observe(b"unrelated\nbwrap: setting up uid");
        assert!(!d.host_denied);
        d.observe(b" map: Permission denied\r\n");
        assert!(d.host_denied);
    }

    #[test]
    fn unrelated_overlong_truncated_and_late_text_cannot_manufacture_a_cause() {
        let signature = b"bwrap: setting up uid map: Permission denied";
        for prefix in [b"unrelated: ".as_slice(), &[b'x'; LINE + 1][..]] {
            let mut d = OfflineStderr::default();
            d.observe(prefix);
            d.observe(signature);
            d.observe(b"\n");
            assert!(!d.host_denied);
        }
        let mut d = OfflineStderr::default();
        d.observe(&vec![b'x'; LIMIT]);
        d.observe(b"\n");
        d.observe(signature);
        d.observe(b"\n");
        assert!(!d.host_denied);
        let mut d = OfflineStderr::default();
        d.observe(signature); // no newline and no EOF
        assert!(!d.host_denied);
        d.drain(&mut &b""[..]);
        assert!(d.host_denied);
    }
}
