use std::io::{self, Cursor, Write};

use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits,
    Rgb, RgbImage, Rgba, RgbaImage,
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType, PngEncoder},
    },
    imageops,
};
use serde::Deserialize;

pub const MAX_INPUT_BYTES: usize = 512 << 20;
const MAX_OUTPUT_BYTES: usize = 32 << 20;
const PREVIEW_EDGE: u32 = 1440;
const MAX_EDGE: u32 = 8192;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum RasterError {
    Format = 1,
    Limits = 2,
    Coordinates = 3,
    Encode = 4,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Region {
    fn valid(self, image: &RgbaImage) -> bool {
        self.width > 0
            && self.height > 0
            && self
                .x
                .checked_add(self.width)
                .is_some_and(|right| right <= image.width())
            && self
                .y
                .checked_add(self.height)
                .is_some_and(|bottom| bottom <= image.height())
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Edit {
    RotateLeft,
    RotateRight,
    Crop { region: Region },
    Mark { region: Region, color: [u8; 3] },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Output {
    Preview,
    Png,
    Jpeg,
}

pub struct Raster {
    pixels: RgbaImage,
    profile: Option<Vec<u8>>,
}

pub struct Encoded {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Raster {
    pub fn decode(bytes: &[u8]) -> Result<Self, RasterError> {
        if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES {
            return Err(RasterError::Limits);
        }
        let format = image::guess_format(bytes).map_err(|_| RasterError::Format)?;
        if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
            return Err(RasterError::Format);
        }
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_EDGE);
        limits.max_image_height = Some(MAX_EDGE);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(decode_error)?;
        let (width, height) = decoder.dimensions();
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err(RasterError::Limits);
        }
        let profile = decoder
            .icc_profile()
            .map_err(decode_error)?
            .filter(|profile| {
                (128..=1024 * 1024).contains(&profile.len())
                    && &profile[16..20] == b"RGB "
                    && &profile[36..40] == b"acsp"
            });
        let orientation = decoder.orientation().map_err(decode_error)?;
        let mut pixels = DynamicImage::ImageRgba8(
            DynamicImage::from_decoder(decoder)
                .map_err(decode_error)?
                .into_rgba8(),
        );
        pixels.apply_orientation(orientation);
        Ok(Self {
            pixels: pixels.into_rgba8(),
            profile,
        })
    }

    pub fn encode(&self, edits: &[Edit], output: Output) -> Result<Encoded, RasterError> {
        if edits.len() > 64 {
            return Err(RasterError::Limits);
        }
        let mut pixels = self.pixels.clone();
        for edit in edits {
            pixels = match *edit {
                Edit::RotateLeft => imageops::rotate270(&pixels),
                Edit::RotateRight => imageops::rotate90(&pixels),
                Edit::Crop { region } if region.valid(&pixels) => {
                    imageops::crop_imm(&pixels, region.x, region.y, region.width, region.height)
                        .to_image()
                }
                Edit::Mark { region, color } if region.valid(&pixels) => {
                    draw_border(&mut pixels, region, color);
                    pixels
                }
                Edit::Crop { .. } | Edit::Mark { .. } => return Err(RasterError::Coordinates),
            };
        }
        let (width, height) = pixels.dimensions();
        let mut encoded = LimitedOutput(Vec::new());
        if matches!(output, Output::Jpeg) {
            let flattened = flatten(&pixels);
            let mut encoder = JpegEncoder::new_with_quality(&mut encoded, 92);
            if let Some(profile) = &self.profile {
                encoder
                    .set_icc_profile(profile.clone())
                    .map_err(|_| RasterError::Encode)?;
            }
            encoder
                .write_image(&flattened, width, height, ExtendedColorType::Rgb8)
                .map_err(encode_error)?;
        } else {
            if matches!(output, Output::Preview) && width.max(height) > PREVIEW_EDGE {
                let edge = width.max(height);
                pixels = imageops::thumbnail(
                    &pixels,
                    (width * PREVIEW_EDGE / edge).max(1),
                    (height * PREVIEW_EDGE / edge).max(1),
                );
            }
            let mut encoder = PngEncoder::new_with_quality(
                &mut encoded,
                CompressionType::Fast,
                FilterType::Adaptive,
            );
            if let Some(profile) = &self.profile {
                encoder
                    .set_icc_profile(profile.clone())
                    .map_err(|_| RasterError::Encode)?;
            }
            encoder
                .write_image(
                    &pixels,
                    pixels.width(),
                    pixels.height(),
                    ExtendedColorType::Rgba8,
                )
                .map_err(encode_error)?;
        }
        Ok(Encoded {
            bytes: encoded.0,
            width,
            height,
        })
    }
}

fn decode_error(error: image::ImageError) -> RasterError {
    if matches!(error, image::ImageError::Limits(_)) {
        RasterError::Limits
    } else {
        RasterError::Format
    }
}

fn encode_error(error: image::ImageError) -> RasterError {
    if matches!(error, image::ImageError::IoError(error) if error.kind() == io::ErrorKind::FileTooLarge)
    {
        RasterError::Limits
    } else {
        RasterError::Encode
    }
}

fn draw_border(image: &mut RgbaImage, region: Region, [r, g, b]: [u8; 3]) {
    let color = Rgba([r, g, b, 255]);
    let right = region.x + region.width - 1;
    let bottom = region.y + region.height - 1;
    for x in region.x..=right {
        image.put_pixel(x, region.y, color);
        image.put_pixel(x, bottom, color);
    }
    for y in region.y..=bottom {
        image.put_pixel(region.x, y, color);
        image.put_pixel(right, y, color);
    }
}

fn flatten(image: &RgbaImage) -> RgbImage {
    RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b, alpha] = image.get_pixel(x, y).0;
        let alpha = u16::from(alpha);
        Rgb([r, g, b]
            .map(|value| ((u16::from(value) * alpha + 255 * (255 - alpha) + 127) / 255) as u8))
    })
}

struct LimitedOutput(Vec<u8>);

impl Write for LimitedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_OUTPUT_BYTES.saturating_sub(self.0.len()) {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "Image copy exceeds 32 MiB",
            ));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "raster_tests.rs"]
mod tests;
