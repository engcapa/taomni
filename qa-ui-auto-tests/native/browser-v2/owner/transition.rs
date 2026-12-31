//! Fixed-size one-shot challenge on the inherited QA owner socket. Neither
//! CEF nor the SDK receives the descriptor. There is no pathname, process
//! identifier, browser input or plugin command on this channel.
use std::io;

pub const ORIGINAL: &str = "0.0.3-qa.1";
pub const UPDATE: &str = "0.0.5-qa.1";

#[derive(Debug, Eq, PartialEq)]
pub struct Stage {
    pub version: &'static str,
    pub previous: Option<&'static str>,
    pub until: Option<u64>,
}

pub fn parse(packet: &[u8], now: u64) -> io::Result<Stage> {
    let malformed = || io::Error::other("unexpected SDK transition");
    let data = packet.strip_prefix(b"switch/sdk/").ok_or_else(malformed)?;
    let (&step, bytes) = data.split_first().ok_or_else(malformed)?;
    let until = u64::from_be_bytes(bytes.try_into().map_err(|_| malformed())?);
    if step == 0 && until == 0 {
        return Ok(Stage {
            version: ORIGINAL,
            previous: None,
            until: None,
        });
    }
    let (version, previous) = match step {
        1 => (UPDATE, ORIGINAL),
        2 => (ORIGINAL, UPDATE),
        _ => return Err(malformed()),
    };
    if !(1..=604800).contains(&until.saturating_sub(now)) {
        return Err(malformed());
    }
    Ok(Stage {
        version,
        previous: Some(previous),
        until: Some(until),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(step: u8, until: u64) -> Vec<u8> {
        [b"switch/sdk/".as_slice(), &[step], &until.to_be_bytes()].concat()
    }

    #[test]
    fn only_three_cold_transitions() {
        let initial = parse(&request(0, 0), 100).unwrap();
        assert_eq!(
            (initial.version, initial.previous, initial.until),
            (ORIGINAL, None, None)
        );
        for (step, current, previous) in [(1, UPDATE, ORIGINAL), (2, ORIGINAL, UPDATE)] {
            let next = parse(&request(step, 604900), 100).unwrap();
            assert_eq!(
                (next.version, next.previous, next.until),
                (current, Some(previous), Some(604900))
            );
            for limit in [0, 99, 100, 604901, u64::MAX] {
                assert!(parse(&request(step, limit), 100).is_err());
            }
        }
        assert!(parse(&request(3, 110), 100).is_err());
        assert!(parse(&request(0, 110), 100).is_err());
    }

    #[test]
    fn reject_other_sessions_truncations_and_suffixes() {
        let mut frame = request(1, 110);
        for n in 0..frame.len() {
            assert!(parse(&frame[..n], 100).is_err());
        }
        frame.push(0);
        assert!(parse(&frame, 100).is_err());
        assert!(parse(b"open/sdk", 100).is_err());
        assert!(parse(b"reopen/sdk", 100).is_err());
    }
}
