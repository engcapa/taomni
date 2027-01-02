use super::*;
use std::{io::Cursor, sync::mpsc::Sender};

struct Echo(Sender<Vec<u8>>);
impl Write for Echo {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.send(data.to_vec()).map_err(|_| invalid())?;
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Replies(Receiver<Vec<u8>>, Cursor<Vec<u8>>);
impl Read for Replies {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if self.1.position() == self.1.get_ref().len() as u64 {
            match self.0.recv_timeout(Duration::from_secs(3)) {
                Ok(data) => self.1 = Cursor::new(data),
                Err(_) => return Ok(0),
            }
        }
        self.1.read(bytes)
    }
}

fn next(driver: &mut Driver, now: Instant) -> Event {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(event) = driver.poll(now, true).unwrap() {
            return event;
        }
        thread::sleep(Duration::from_millis(1));
    }
    panic!("missing engine response")
}

#[test]
fn control_pump_handles_heartbeat_and_confirmed_shutdown() {
    let now = Instant::now();
    let (tx, rx) = mpsc::channel();
    let mut driver = Driver::attach(
        super::super::tests::owner(),
        Replies(rx, Cursor::default()),
        Echo(tx),
        now,
    )
    .unwrap();
    assert_eq!(next(&mut driver, now), Event::Paired);
    assert_eq!(next(&mut driver, now + INTERVAL), Event::Heartbeat);
    driver.stop(now + INTERVAL).unwrap();
    assert_eq!(next(&mut driver, now + INTERVAL), Event::Shutdown);
    driver.join_after_exit().unwrap();
}

#[test]
fn no_acknowledgement_for_stalled_or_revoked_owners() {
    for current in [false, true] {
        let now = Instant::now();
        let (tx, rx) = mpsc::channel();
        let mut driver = Driver::attach(
            super::super::tests::owner(),
            Replies(rx, Cursor::default()),
            Echo(tx),
            now,
        )
        .unwrap();
        let time = if current {
            now + super::super::TIMEOUT
        } else {
            now
        };
        assert!(driver.poll(time, current).is_err());
        assert!(driver.stop(time).is_err());
        assert!(driver.join_after_exit().is_err());
    }
}

#[test]
fn commands_revoke_the_outbox_on_timeout_before_another_poll() {
    for operation in ["open", "send", "stop"] {
        let now = Instant::now();
        let (tx, rx) = mpsc::channel();
        let owner = super::super::tests::owner();
        let mut driver =
            Driver::attach(owner.clone(), Replies(rx, Cursor::default()), Echo(tx), now).unwrap();
        assert_eq!(next(&mut driver, now), Event::Paired);
        let revoked = driver.active().unwrap().writer.revoked.clone();
        assert!(driver.send(&owner, b"unopened", now).is_err());
        assert!(!revoked.load(Ordering::Acquire));
        let expired = now + super::super::TIMEOUT;
        let result = match operation {
            "open" => driver.open(owner, expired),
            "send" => driver.send(&owner, b"stale", expired).map(|_| ()),
            _ => driver.stop(expired),
        };
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(revoked.load(Ordering::Acquire));
        assert!(driver.join_after_exit().is_err());
    }
}
