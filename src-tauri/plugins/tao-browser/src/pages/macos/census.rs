use super::*;
use std::{
    collections::BTreeSet,
    ffi::{CString, c_char, c_int},
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Sample {
    birth: u64,
    pid: i32,
    role: u32,
}

unsafe extern "C" {
    fn tao_mac_sample(
        group: c_int,
        app: *const c_char,
        relay: u16,
        result: *mut Sample,
        capacity: c_int,
    ) -> c_int;
    fn tao_mac_retired(app: *const c_char) -> c_int;
}

fn bundle(base: &Path) -> io::Result<CString> {
    CString::new(base.join(APP).as_os_str().as_encoded_bytes()).map_err(|_| denied())
}

pub(in crate::pages) fn verify_retired(base: &Path) -> io::Result<()> {
    let app = bundle(base)?;
    let until = Instant::now() + Duration::from_secs(4);
    while Instant::now() < until {
        // SAFETY: the literal canonical app path is NUL terminated and live.
        if unsafe { tao_mac_retired(app.as_ptr()) } == 1 {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(denied())
}

pub(in crate::pages) struct Guard {
    group: i32,
    app: CString,
    relay: u16,
    intents: BTreeMap<u8, u32>,
    observed: BTreeMap<(i32, u64), u8>,
    required: BTreeSet<(i32, u64)>,
    ready: bool,
}

impl Guard {
    pub fn attach(
        _: &UnixStream,
        route: Route,
        pid: u32,
        base: &Path,
        diagnostic: bool,
        restricted: bool,
    ) -> io::Result<Self> {
        let Route::AuthenticatedRelay(relay) = route else {
            return Err(denied());
        };
        if !restricted || diagnostic || pid <= 1 || relay < 1024 {
            return Err(denied());
        }
        Ok(Self {
            group: i32::try_from(pid).map_err(|_| denied())?,
            app: bundle(base)?,
            relay,
            intents: BTreeMap::new(),
            observed: BTreeMap::new(),
            required: BTreeSet::new(),
            ready: false,
        })
    }
    pub fn current(&self) -> bool {
        unsafe { libc::getpgid(self.group) == self.group }
    }
    pub fn context(&self) -> io::Result<()> {
        self.current().then_some(()).ok_or_else(denied)
    }
    pub fn intent(&mut self, role: u8) -> io::Result<()> {
        if !b"gnsrav".contains(&role) {
            return Err(denied());
        }
        let count = self.intents.entry(role).or_default();
        *count = count.checked_add(1).ok_or_else(denied)?;
        if *count > 512 || *count > 1 && b"gn".contains(&role) {
            return Err(denied());
        }
        Ok(())
    }
    pub fn activate(&mut self) -> io::Result<()> {
        let until = Instant::now() + Duration::from_secs(4);
        while Instant::now() < until && self.current() {
            if self.audit().is_ok() {
                self.ready = true;
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
        Err(denied())
    }
    pub fn audit(&mut self) -> io::Result<()> {
        let mut values = [Sample::default(); 256];
        // SAFETY: layout and capacity match native/macos/census.c. The
        // native sampler borrows this buffer only for the duration of the call.
        let n = unsafe {
            tao_mac_sample(
                self.group,
                self.app.as_ptr(),
                self.relay,
                values.as_mut_ptr(),
                256,
            )
        };
        if !(1..=256).contains(&n) {
            return Err(denied());
        }
        let mut required = BTreeSet::new();
        let mut roles = BTreeSet::new();
        for v in &values[..n as usize] {
            let key = (v.pid, v.birth);
            let tag = u8::try_from(v.role).map_err(|_| denied())?;
            if !b"bgnsrav".contains(&tag)
                || !roles.insert(tag) && b"bgn".contains(&tag)
                || v.birth == 0
                || self.observed.insert(key, tag).is_some_and(|r| r != tag)
            {
                return Err(denied());
            }
            if b"bgn".contains(&tag) {
                required.insert(key);
            }
        }
        if required.len() != 3
            || !self.required.is_subset(&required)
            || !self.ready && !roles.contains(&b'r')
        {
            return Err(denied());
        }
        self.required = required;
        Ok(())
    }
    pub fn complete(&self, closed: u32) -> io::Result<()> {
        if !self.ready || closed == 0 {
            return Err(denied());
        }
        for tag in b"gnsrav" {
            if self.intents.get(tag).copied().unwrap_or_default() as usize
                != self.observed.values().filter(|v| **v == *tag).count()
            {
                return Err(denied());
            }
        }
        Ok(())
    }
    pub fn finish(&mut self) -> io::Result<serde_json::Value> {
        let counts: Vec<_> = b"zgnsrav"
            .iter()
            .map(|&tag| {
                [
                    self.intents.get(&tag).copied().unwrap_or_default(),
                    self.observed.values().filter(|v| **v == tag).count() as u32,
                ]
            })
            .collect();
        Ok(serde_json::json!({"intent":counts}))
    }
}
