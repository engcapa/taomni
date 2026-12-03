use std::cell::RefCell;

use serde::Deserialize;

use crate::raster::{Edit, Encoded, MAX_INPUT_BYTES, Output, Raster, RasterError};

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static BASE: RefCell<Option<Raster>> = const { RefCell::new(None) };
    static RESULT: RefCell<Option<Encoded>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Render {
    edits: Vec<Edit>,
    output: Output,
}

#[unsafe(no_mangle)]
extern "C" fn raster_input(length: usize) -> *mut u8 {
    let mut bytes = Vec::new();
    if length == 0 || length > MAX_INPUT_BYTES || bytes.try_reserve_exact(length).is_err() {
        return std::ptr::null_mut();
    }
    bytes.resize(length, 0);
    let pointer = bytes.as_mut_ptr();
    INPUT.set(bytes);
    pointer
}

#[unsafe(no_mangle)]
extern "C" fn raster_load() -> u32 {
    BASE.set(None);
    RESULT.set(None);
    match Raster::decode(&INPUT.take()) {
        Ok(raster) => {
            BASE.set(Some(raster));
            0
        }
        Err(error) => error as u32,
    }
}

#[unsafe(no_mangle)]
extern "C" fn raster_render() -> u32 {
    RESULT.set(None);
    let input = INPUT.take();
    if input.len() > 16 * 1024 {
        return RasterError::Limits as u32;
    }
    let Ok(action) = serde_json::from_slice::<Render>(&input) else {
        return RasterError::Format as u32;
    };
    let result = BASE.with_borrow(|base| {
        base.as_ref()
            .ok_or(RasterError::Format)?
            .encode(&action.edits, action.output)
    });
    match result {
        Ok(output) => {
            RESULT.set(Some(output));
            0
        }
        Err(error) => error as u32,
    }
}

#[unsafe(no_mangle)]
extern "C" fn raster_bytes() -> *const u8 {
    RESULT.with_borrow(|value| {
        value
            .as_ref()
            .map_or(std::ptr::null(), |image| image.bytes.as_ptr())
    })
}

#[unsafe(no_mangle)]
extern "C" fn raster_length() -> usize {
    RESULT.with_borrow(|value| value.as_ref().map_or(0, |image| image.bytes.len()))
}

#[unsafe(no_mangle)]
extern "C" fn raster_width() -> u32 {
    RESULT.with_borrow(|value| value.as_ref().map_or(0, |image| image.width))
}

#[unsafe(no_mangle)]
extern "C" fn raster_height() -> u32 {
    RESULT.with_borrow(|value| value.as_ref().map_or(0, |image| image.height))
}
