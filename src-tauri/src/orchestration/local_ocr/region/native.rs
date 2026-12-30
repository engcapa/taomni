//! Use one region read. No portal, full-display fallback, clipboard, file,
//! monitor name, window enumeration or permission request is allowed here.
use super::*;
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use xcap::Monitor;

#[cfg(any(test, target_os = "linux"))]
pub(super) fn local_x11(display: Option<&str>, session: Option<&str>, wayland: bool) -> bool {
    if wayland || !matches!(session, None | Some("x11")) {
        return false;
    }
    let Some(number) = display.and_then(|v| v.strip_prefix(':')) else {
        return false;
    };
    let main = number.strip_suffix(".0").unwrap_or(number);
    (1..=4).contains(&main.len()) && main.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn allowed_session() -> bool {
    #[cfg(target_os = "linux")]
    {
        let display = std::env::var_os("DISPLAY");
        let session = std::env::var_os("XDG_SESSION_TYPE");
        return local_x11(
            display.as_ref().and_then(|s| s.to_str()),
            session.as_ref().map(|s| s.to_str().unwrap_or("")),
            std::env::var_os("WAYLAND_DISPLAY").is_some()
                || std::env::var_os("WAYLAND_SOCKET").is_some(),
        );
    }
    #[cfg(not(target_os = "linux"))]
    {
        cfg!(any(target_os = "macos", windows))
    }
}

fn permitted() -> Result<()> {
    if !allowed_session() {
        return Err(denied());
    }
    crate::capture::permissions::ensure_capture_permission().map_err(|_| denied())
}

fn describe(monitor: &Monitor) -> Result<Display> {
    // DEVMODE and WGC use physical pixels. X11 can report rounded
    // logical sizes. CoreGraphics rectangles are in display points.
    let scale = monitor.scale_factor().map_err(|_| denied())?;
    let step = if cfg!(target_os = "macos") && scale == 2.0 {
        2u32
    } else {
        1
    };
    if !scale.is_finite()
        || !(0.5..=5.0).contains(&scale)
        || (!cfg!(windows) && scale != step as f32)
        || monitor.rotation().map_err(|_| denied())? != 0.0
    {
        return Err(denied());
    }
    Ok(Display {
        id: monitor.id().map_err(|_| denied())?,
        x: monitor
            .x()
            .map_err(|_| denied())?
            .checked_mul(step as i32)
            .ok_or_else(denied)?,
        y: monitor
            .y()
            .map_err(|_| denied())?
            .checked_mul(step as i32)
            .ok_or_else(denied)?,
        width: monitor
            .width()
            .map_err(|_| denied())?
            .checked_mul(step)
            .ok_or_else(denied)?,
        height: monitor
            .height()
            .map_err(|_| denied())?
            .checked_mul(step)
            .ok_or_else(denied)?,
        step,
        scale: scale.to_bits(),
        primary: monitor.is_primary().map_err(|_| denied())?,
    })
}

fn enumerate() -> Result<(Vec<Monitor>, Vec<Display>)> {
    permitted()?;
    let monitors = Monitor::all().map_err(|_| denied())?;
    if !(1..=MAX_DISPLAYS).contains(&monitors.len()) {
        return Err(denied());
    }
    let all = monitors.iter().map(describe).collect::<Result<_>>()?;
    Ok((monitors, all))
}

pub(super) fn inspect() -> Result<Vec<Display>> {
    Ok(enumerate()?.1)
}

pub(super) fn encode(
    area: Rect,
    dimensions: (u32, u32),
    mut pixels: Zeroizing<Vec<u8>>,
) -> Result<Zeroizing<Vec<u8>>> {
    let w = area.width;
    let h = area.height;
    if !(1..=MAX_SIDE).contains(&w)
        || !(1..=MAX_SIDE).contains(&h)
        || w * h > PIXELS
        || dimensions != (w, h)
        || pixels.len() != (w * h * 4) as usize
    {
        return Err(denied());
    }
    let mut rgb = Zeroizing::new(Vec::with_capacity((w * h * 3) as usize));
    for p in pixels.chunks_exact(4) {
        if p[3] != 255 {
            // A transparent source could disclose otherwise hidden RGB.
            rgb.extend_from_slice(&[0, 0, 0]);
        } else {
            rgb.extend_from_slice(&p[..3]);
        }
    }
    pixels.fill(0);
    let mut image = Zeroizing::new(Vec::new());
    PngEncoder::new(&mut *image)
        .write_image(&rgb, w, h, ExtendedColorType::Rgb8)
        .map_err(|_| denied())?;
    if image.len() > 4 * 1024 * 1024 {
        return Err(denied());
    }
    Ok(image)
}

pub(super) fn read(
    layout: &Layout,
    token: &str,
    area: Rect,
    verify: impl Fn() -> Result<()>,
) -> Result<Zeroizing<Vec<u8>>> {
    let _lease = crate::screenshot::CaptureLease::acquire()
        .map_err(|_| denied())?
        .ok_or_else(denied)?;
    let (monitors, current) = enumerate()?;
    let i = layout.resolve(&current, token, area)?;
    let monitor = monitors.get(i).ok_or_else(denied)?;
    if describe(monitor)? != current[i] {
        return Err(denied());
    }
    let native = current[i].native_area(area)?;
    permitted()?;
    verify()?;
    let image = monitor
        .capture_region(native.x, native.y, native.width, native.height)
        .map_err(|_| denied())?;
    let dimensions = image.dimensions();
    let pixels = Zeroizing::new(image.into_raw());
    verify()?;
    permitted()?;
    if describe(monitor)? != current[i] {
        return Err(denied());
    }
    encode(area, dimensions, pixels)
}
