//! A native choice permits one bounded local PNG. Return only an opaque,
//! re-encoded RGB image. Hidden alpha channels, comments, EXIF and paths
//! must not enter the recognition engine.
use super::{Result, denied};
use crate::orchestration::{
    directory_identity::directory_id,
    executor::EphemeralSecretFilter,
    local_document::file_identity,
    picker_input,
    search_projection::{restricted, sensitive_name},
};
use image::{ImageEncoder, ImageFormat, ImageReader, Limits, codecs::png::PngEncoder};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};
use zeroize::Zeroizing;

const MAX: usize = 4 * 1024 * 1024;
const SIDE: u32 = 3072;
const PIXELS: u64 = 4_194_304;

#[derive(PartialEq, Eq)]
pub(super) struct Choice {
    path: PathBuf,
    parent: String,
    stamp: (String, SystemTime, usize),
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub digest: String,
}

#[cfg(target_os = "linux")]
fn local(file: &File) -> Result<()> {
    use std::os::fd::AsRawFd;
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // The open descriptor outlives this call. Only a successful fstatfs
    // initializes the output. Unknown and network filesystems are refused.
    if unsafe { libc::fstatfs(file.as_raw_fd(), info.as_mut_ptr()) } != 0 {
        return Err(denied());
    }
    let kind = unsafe { info.assume_init() }.f_type;
    if !matches!(
        kind,
        libc::EXT4_SUPER_MAGIC
            | libc::XFS_SUPER_MAGIC
            | libc::BTRFS_SUPER_MAGIC
            | libc::F2FS_SUPER_MAGIC
            | libc::TMPFS_MAGIC
            | libc::OVERLAYFS_SUPER_MAGIC
    ) {
        return Err(denied());
    }
    Ok(())
}

fn stamp(file: &File) -> Result<(String, SystemTime, usize)> {
    #[cfg(target_os = "linux")]
    local(file)?;
    let meta = file.metadata().map_err(|_| denied())?;
    if !meta.is_file() || !(1..=MAX as u64).contains(&meta.len()) {
        return Err(denied());
    }
    Ok((
        file_identity(file).map_err(|_| denied())?,
        meta.modified().map_err(|_| denied())?,
        meta.len() as usize,
    ))
}

fn number(raw: &[u8]) -> Result<u32> {
    Ok(u32::from_be_bytes(raw.try_into().map_err(|_| denied())?))
}

// Keep the decoder away from animated frames, compressed metadata and
// unbounded allocation requests, even when the image is tiny on disk.
fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    if !(45..=MAX).contains(&data.len())
        || !data.starts_with(b"\x89PNG\r\n\x1a\n")
        || number(&data[8..12])? != 13
        || &data[12..16] != b"IHDR"
        || data[24] != 8
        || !matches!(data[25], 0 | 2 | 4 | 6)
        || data[26..29] != [0, 0, 0]
    {
        return Err(denied());
    }
    let width = number(&data[16..20])?;
    let height = number(&data[20..24])?;
    if !(1..=SIDE).contains(&width)
        || !(1..=SIDE).contains(&height)
        || u64::from(width) * u64::from(height) > PIXELS
    {
        return Err(denied());
    }
    let mut rest = &data[33..];
    let mut image = false;
    let mut count = 0;
    while rest.len() >= 12 {
        count += 1;
        let size = number(&rest[..4])? as usize;
        if count > 1024 || size > rest.len() - 12 {
            return Err(denied());
        }
        match &rest[4..8] {
            b"IDAT" => image = true,
            b"IEND" if size == 0 && image && rest.len() == 12 => return Ok((width, height)),
            b"sRGB" | b"gAMA" | b"pHYs" | b"cHRM" | b"bKGD" | b"tRNS" if size <= 64 && !image => {}
            b"tEXt" | b"eXIf" if size <= 32768 => {}
            _ => return Err(denied()),
        }
        rest = &rest[12 + size..];
    }
    Err(denied())
}

fn normalized(data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let expected = dimensions(data)?;
    let mut reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(SIDE);
    limits.max_image_height = Some(SIDE);
    limits.max_alloc = Some(48 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| denied())?.into_rgba8();
    if image.dimensions() != expected {
        return Err(denied());
    }
    let rgba = Zeroizing::new(image.into_raw());
    let mut rgb = Zeroizing::new(Vec::with_capacity(rgba.len() / 4 * 3));
    for px in rgba.chunks_exact(4) {
        let alpha = u32::from(px[3]);
        for c in &px[..3] {
            rgb.push(((u32::from(*c) * alpha + 255 * (255 - alpha) + 127) / 255) as u8);
        }
    }
    let mut out = Zeroizing::new(Vec::new());
    PngEncoder::new(&mut *out)
        .write_image(&rgb, expected.0, expected.1, image::ExtendedColorType::Rgb8)
        .map_err(|_| denied())?;
    if out.is_empty() || out.len() > MAX {
        return Err(denied());
    }
    Ok(out)
}

impl Choice {
    pub fn bytes(&self) -> usize {
        self.stamp.2
    }
    fn observe(profile: &Path, path: &Path) -> Result<(Self, Zeroizing<Vec<u8>>)> {
        let root = path.parent().ok_or_else(denied)?;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(denied)?;
        if !picker_input::normal(name)
            || !name.to_ascii_lowercase().ends_with(".png")
            || sensitive_name(name)
            || restricted(name, &EphemeralSecretFilter::new(0, vec![]))
            || name.contains(['\u{061c}', '\u{feff}', '\u{2028}', '\u{2029}'])
            || name
                .chars()
                .any(|c| matches!(c,'\u{200b}'..='\u{200f}'|'\u{2060}'..='\u{206f}'))
        {
            return Err(denied());
        }
        picker_input::validate_root(root, profile).map_err(|_| denied())?;
        let parent = directory_id(root).map_err(|_| denied())?;
        let open = || picker_input::input(root, path).map_err(|_| denied());
        let input = open()?;
        let identity = stamp(&input.file)?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(identity.2));
        (&input.file)
            .take((MAX + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| denied())?;
        if bytes.len() != identity.2
            || stamp(&input.file)? != identity
            || stamp(&open()?.file)? != identity
            || directory_id(root).map_err(|_| denied())? != parent
        {
            return Err(denied());
        }
        let (width, height) = dimensions(&bytes)?;
        let digest = hex::encode(Sha256::digest(bytes.as_slice()));
        Ok((
            Self {
                path: path.to_owned(),
                name: name.into(),
                parent,
                stamp: identity,
                width,
                height,
                digest,
            },
            bytes,
        ))
    }
    pub fn review(profile: &Path, path: &Path) -> Result<Self> {
        Self::observe(profile, path).map(|pair| pair.0)
    }
    pub fn pixels(&self, profile: &Path) -> Result<Zeroizing<Vec<u8>>> {
        let (same, bytes) = Self::observe(profile, &self.path)?;
        if same != *self {
            return Err(denied());
        }
        let pixels = normalized(&bytes)?;
        if Self::review(profile, &self.path)? != *self {
            return Err(denied());
        }
        Ok(pixels)
    }
}
