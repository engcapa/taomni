//! Check the GPU's mapped images, independently of its ANGLE arguments.
//! A loaded system WARP DLL is not evidence that an adapter rendered a frame.
//! The hardware-only qualification still rejects any WARP module.
use super::{Boundary, failed};
use crate::pages::windows::{job, observation};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, OwnedHandle},
    },
    path::PathBuf,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{HMODULE, TRUST_E_NOSIGNATURE},
    Storage::FileSystem::{FILE_SHARE_READ, GetFinalPathNameByHandleW, VOLUME_NAME_NT},
    System::{ProcessStatus::*, SystemInformation::GetSystemDirectoryW},
};
mod catalog;

const REQUIRED: [&str; 2] = ["d3d11.dll", "dxgi.dll"];
const WARP: [&str; 2] = ["d3d10warp.dll", "d3d12warp.dll"];
pub(super) const WARP_BACKEND: &str = "d3d11-warp-webgl";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Backend {
    HardwareOnly,
    D3d11,
    Warp,
}

impl Backend {
    // Only the GPU process that passed role() may commit this choice. The
    // switch selects the backend. It cannot attest to the driver in use.
    pub(super) fn intent(args: &[String]) -> Self {
        if args.iter().any(|arg| {
            matches!(
                arg.split('=').next(),
                Some("--disable-d3d11-warp" | "--disable-software-rasterizer")
            )
        }) {
            return Self::HardwareOnly;
        }
        if args
            .iter()
            .any(|arg| arg.strip_prefix("--use-angle=") == Some(WARP_BACKEND))
        {
            Self::Warp
        } else {
            Self::D3d11
        }
    }
}

fn permits_warp(boundary: &Boundary) -> bool {
    !cfg!(feature = "windows-cef-local-qualification")
        && !matches!(boundary, Boundary::Restricted(_))
}

fn complete(loaded: &BTreeSet<String>, software: bool) -> bool {
    REQUIRED.iter().all(|&name| loaded.contains(name))
        && (!software || loaded.contains("d3d10warp.dll"))
}

fn text(buf: &[u16], count: u32) -> io::Result<String> {
    if count == 0 || count as usize >= buf.len() {
        return Err(failed());
    }
    String::from_utf16(&buf[..count as usize]).map_err(|_| failed())
}

struct Image {
    _lock: File,
    mapped: String,
}

impl Image {
    fn open(name: &str) -> io::Result<Self> {
        if !REQUIRED.contains(&name) && !WARP.contains(&name) {
            return Err(failed());
        }
        let mut buf = [0u16; 1024];
        // SAFETY: the call writes at most the supplied UTF-16 capacity.
        let count = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
        let system = PathBuf::from(text(&buf, count)?);
        let path = system.join(name);
        if !system.is_absolute()
            || [system.as_path(), &path]
                .iter()
                .any(|p| !fs::symlink_metadata(p).is_ok_and(|m| !crate::store::redirected(&m)))
        {
            return Err(failed());
        }
        // Do not accept paths supplied by the DLL loader. Prevent replacing
        // or rewriting the exact system file during the entire Job census.
        let locked = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)?;
        if !locked.metadata()?.is_file() {
            return Err(failed());
        }
        match job::verify_graphics_image(&path, &locked) {
            Ok(()) => (),
            Err(e) if e.raw_os_error() == Some(TRUST_E_NOSIGNATURE) => {
                catalog::verify(&path, &locked)?;
            }
            Err(e) => return Err(e),
        }
        // SAFETY: the handle remains live and the output is bounds checked.
        let count = unsafe {
            GetFinalPathNameByHandleW(
                locked.as_raw_handle(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                VOLUME_NAME_NT,
            )
        };
        Ok(Self {
            _lock: locked,
            mapped: text(&buf, count)?,
        })
    }

    fn check(&self, process: &OwnedHandle, module: HMODULE) -> io::Result<()> {
        let mut buf = [0u16; 1024];
        // SAFETY: this is a borrowed address in a held process. Query the
        // section mapping, not just the child loader's mutable path string.
        let count = unsafe {
            K32GetMappedFileNameW(
                process.as_raw_handle(),
                module,
                buf.as_mut_ptr(),
                buf.len() as u32,
            )
        };
        if !text(&buf, count)?.eq_ignore_ascii_case(&self.mapped) {
            return Err(failed());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Images {
    pinned: BTreeMap<String, Image>,
    backend: Option<Backend>,
    verified_warp: Option<u32>,
    sampled: bool,
    invalid: bool,
}

impl Images {
    pub(super) fn renderer_compositor(&self, boundary: &Boundary, gpu: u32) -> bool {
        permits_warp(boundary)
            && !self.invalid
            && self.sampled
            && matches!(self.backend, Some(Backend::Warp | Backend::D3d11))
            && self.verified_warp == Some(gpu)
            && gpu != 0
    }

    pub(super) fn select(&mut self, backend: Backend, boundary: &Boundary) -> io::Result<()> {
        if self.invalid
            || backend == Backend::Warp && !permits_warp(boundary)
            || self.backend.is_some_and(|selected| selected != backend)
        {
            self.invalid = true;
            return Err(failed());
        }
        self.backend = Some(backend);
        Ok(())
    }

    // D3D11 may use the OS software adapter without changing its ANGLE
    // command line. Accept the renderer hint only if that exact D3D11
    // driver has passed the path, signature and mapping checks. Once it has
    // qualified, every later sample must retain it on the same live GPU.
    fn verified_images(&mut self, current: &BTreeSet<String>, pid: u32) -> io::Result<()> {
        self.sampled = false;
        let backend = self.backend.ok_or_else(failed)?;
        let required = backend == Backend::Warp || self.verified_warp.is_some();
        if self.invalid || pid == 0 || self.verified_warp.is_some_and(|owner| owner != pid) {
            self.invalid = true;
            return Err(failed());
        }
        if !complete(current, required) {
            self.invalid |= self.verified_warp.is_some();
            observation::stage("gpu-missing-d3d11");
            return Err(failed());
        }
        if backend != Backend::HardwareOnly && current.contains("d3d10warp.dll") {
            self.verified_warp = Some(pid);
        }
        self.sampled = true;
        Ok(())
    }

    pub(super) fn check(
        &mut self,
        process: &OwnedHandle,
        boundary: &Boundary,
        pid: u32,
    ) -> io::Result<()> {
        // A partially observed image set is never an authorization. Only
        // the exact Job member whose mappings passed the full audit can
        // account for Chromium's software compositor on a later renderer.
        self.sampled = false;
        if self.invalid {
            return Err(failed());
        }
        let allow_warp =
            permits_warp(boundary) && self.backend.ok_or_else(failed)? != Backend::HardwareOnly;
        observation::stage("gpu-modules");
        let mut modules = [null_mut(); 512];
        let mut size = 0;
        // SAFETY: the process belongs to this Job. These module identifiers
        // are never dereferenced or loaded by the supervisor.
        if unsafe {
            K32EnumProcessModules(
                process.as_raw_handle(),
                modules.as_mut_ptr(),
                size_of_val(&modules) as u32,
                &mut size,
            )
        } == 0
            || size as usize > size_of_val(&modules)
            || !(size as usize).is_multiple_of(size_of::<HMODULE>())
        {
            return Err(failed());
        }
        let mut loaded = BTreeSet::new();
        for &module in modules.iter().take(size as usize / size_of::<HMODULE>()) {
            let mut buf = [0u16; 260];
            // SAFETY: the buffer length is in wide characters.
            let count = unsafe {
                K32GetModuleBaseNameW(
                    process.as_raw_handle(),
                    module,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                )
            };
            let name = text(&buf, count)?.to_ascii_lowercase();
            if name == "vk_swiftshader.dll" {
                observation::stage("gpu-swiftshader");
                self.invalid = true;
                return Err(failed());
            }
            if WARP.contains(&name.as_str()) {
                observation::stage("gpu-warp");
                if !allow_warp {
                    self.invalid = true;
                    return Err(failed());
                }
            } else if !REQUIRED.contains(&name.as_str()) {
                continue;
            }
            // A normal startup can lack a required image temporarily. A
            // duplicate, wrong mapping or untrusted image can never settle.
            self.invalid = true;
            if !loaded.insert(name.clone()) {
                return Err(failed());
            }
            if !self.pinned.contains_key(&name) {
                self.pinned.insert(name.clone(), Image::open(&name)?);
            }
            self.pinned[&name].check(process, module)?;
            self.invalid = false;
        }
        // D3D12 WARP can be loaded for unrelated WebGPU work. It cannot
        // substantiate a D3D11 software selection.
        self.verified_images(&loaded, pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compositor_is_bound_to_the_previously_verified_warp_pid_and_profile() {
        use crate::pages::bootstrap::{Route, desktop::DesktopRoute};
        let desktop = Boundary::Desktop(DesktopRoute::new(Route::NativeDirect).unwrap());
        let mut images = Images::default();
        assert!(!images.renderer_compositor(&desktop, 71));
        images.backend = Some(Backend::Warp);
        assert!(!images.renderer_compositor(&desktop, 71));
        images.verified_warp = Some(71);
        assert!(!images.renderer_compositor(&desktop, 71));
        images.sampled = true;
        assert_eq!(
            images.renderer_compositor(&desktop, 71),
            !cfg!(feature = "windows-cef-local-qualification")
        );
        assert!(!images.renderer_compositor(&Boundary::Restricted(3500), 71));
        assert!(!images.renderer_compositor(&desktop, 72));
        images.backend = Some(Backend::HardwareOnly);
        assert!(!images.renderer_compositor(&desktop, 71));
        images.backend = Some(Backend::Warp);
        images.invalid = true;
        assert!(!images.renderer_compositor(&desktop, 71));
    }

    #[test]
    fn warp_requires_one_allowed_backend_and_its_own_signed_d3d11_driver() {
        use crate::pages::bootstrap::{Route, desktop::DesktopRoute};

        let mut images = Images::default();
        assert!(
            images
                .select(Backend::Warp, &Boundary::Restricted(3500))
                .is_err()
        );
        assert!(
            images
                .select(Backend::D3d11, &Boundary::Restricted(3500))
                .is_err()
        );
        let desktop = Boundary::Desktop(DesktopRoute::new(Route::NativeDirect).unwrap());
        let mut hardware = Images::default();
        hardware.select(Backend::D3d11, &desktop).unwrap();
        assert!(hardware.select(Backend::Warp, &desktop).is_err());
        let mut software = Images::default();
        if cfg!(feature = "windows-cef-local-qualification") {
            assert!(software.select(Backend::Warp, &desktop).is_err());
        } else {
            software.select(Backend::Warp, &desktop).unwrap();
            software.select(Backend::Warp, &desktop).unwrap();
            assert!(software.select(Backend::D3d11, &desktop).is_err());
        }
        let mut loaded: BTreeSet<_> = REQUIRED.into_iter().map(String::from).collect();
        assert!(complete(&loaded, false));
        assert!(!complete(&loaded, true));
        loaded.insert("d3d12warp.dll".into());
        assert!(!complete(&loaded, true));
        loaded.insert("d3d10warp.dll".into());
        assert!(complete(&loaded, true));
        for name in REQUIRED {
            loaded.remove(name);
            assert!(!complete(&loaded, true));
            loaded.insert(name.into());
        }
    }

    #[test]
    fn d3d11_compositor_needs_the_same_verified_warp_mapping_on_every_poll() {
        use crate::pages::bootstrap::{Route, desktop::DesktopRoute};

        let desktop = Boundary::Desktop(DesktopRoute::new(Route::NativeDirect).unwrap());
        let mut current: BTreeSet<_> = REQUIRED.into_iter().map(String::from).collect();
        let mut images = Images::default();
        images.select(Backend::D3d11, &desktop).unwrap();
        images.verified_images(&current, 31).unwrap();
        assert!(!images.renderer_compositor(&desktop, 31));
        current.insert("d3d12warp.dll".into());
        images.verified_images(&current, 31).unwrap();
        assert!(!images.renderer_compositor(&desktop, 31));
        current.insert("d3d10warp.dll".into());
        images.verified_images(&current, 31).unwrap();
        assert_eq!(
            images.renderer_compositor(&desktop, 31),
            !cfg!(feature = "windows-cef-local-qualification")
        );
        assert!(!images.renderer_compositor(&Boundary::Restricted(3500), 31));
        assert!(!images.renderer_compositor(&desktop, 32));
        assert!(images.verified_images(&current, 32).is_err());
        assert!(!images.renderer_compositor(&desktop, 31));

        let mut changed = Images::default();
        changed.select(Backend::D3d11, &desktop).unwrap();
        changed.verified_images(&current, 31).unwrap();
        current.remove("d3d10warp.dll");
        assert!(changed.verified_images(&current, 31).is_err());
        assert!(!changed.renderer_compositor(&desktop, 31));
        current.insert("d3d10warp.dll".into());
        assert!(changed.verified_images(&current, 31).is_err());

        for hint in ["--disable-d3d11-warp", "--disable-software-rasterizer"] {
            let intent = Backend::intent(&["--use-angle=d3d11".into(), hint.into()]);
            assert_eq!(intent, Backend::HardwareOnly);
            let mut denied = Images::default();
            denied.select(intent, &desktop).unwrap();
            assert!(denied.select(Backend::D3d11, &desktop).is_err());
            assert!(!denied.renderer_compositor(&desktop, 31));
        }
    }

    #[test]
    fn system_graphics_images_require_exact_names_and_a_valid_windows_signature() {
        for name in [
            "../d3d11.dll",
            "d3d11.dll:foo",
            "vk_swiftshader.dll",
            "user32.dll",
        ] {
            assert!(Image::open(name).is_err());
        }
        for image in REQUIRED.into_iter().chain(["d3d10warp.dll"]) {
            let verified = Image::open(image).expect("signed inbox Direct3D image");
            assert!(
                verified
                    .mapped
                    .to_ascii_lowercase()
                    .ends_with(&format!("\\system32\\{image}"))
            );
        }
    }

    #[test]
    fn incomplete_module_names_cannot_be_compared_as_prefixes() {
        let raw = [65u16, 66u16];
        assert!(text(&raw, 0).is_err());
        assert!(text(&raw, 2).is_err());
        assert!(text(&raw, 3).is_err());
        assert_eq!(text(&raw, 1).unwrap(), "A");
    }
}
