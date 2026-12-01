use super::*;

#[test]
fn rotates_crops_and_marks_exact_pixels_without_losing_transparency() {
    let original = RgbaImage::from_fn(6, 4, |x, y| {
        Rgba([(x * 31) as u8, (y * 61) as u8, 50, (x * 19) as u8])
    });
    let mut encoded = Vec::new();
    PngEncoder::new(&mut encoded)
        .write_image(&original, 6, 4, ExtendedColorType::Rgba8)
        .unwrap();
    let raster = Raster::decode(&encoded).unwrap();
    let edits = [
        Edit::RotateRight,
        Edit::Crop {
            region: Region {
                x: 1,
                y: 1,
                width: 3,
                height: 4,
            },
        },
        Edit::Mark {
            region: Region {
                x: 0,
                y: 1,
                width: 3,
                height: 3,
            },
            color: [17, 157, 77],
        },
    ];
    let result = raster.encode(&edits, Output::Png).unwrap();
    assert_eq!((result.width, result.height), (3, 4));
    let actual = image::load_from_memory(&result.bytes).unwrap().into_rgba8();
    assert_eq!(actual.get_pixel(0, 1), &Rgba([17, 157, 77, 255]));
    assert_eq!(actual.get_pixel(1, 2), original.get_pixel(3, 1));
    assert_eq!(actual.get_pixel(2, 0), original.get_pixel(1, 0));
    assert_eq!(raster.pixels, original);
    let invalid = Edit::Crop {
        region: Region {
            x: u32::MAX,
            y: 0,
            width: 2,
            height: 1,
        },
    };
    assert!(matches!(
        raster.encode(&[invalid], Output::Png),
        Err(RasterError::Coordinates)
    ));
}

#[test]
fn applies_jpeg_exif_orientation_once_in_the_export_coordinates() {
    const EXIF_ORIENTATION_6: &[u8] = &[
        b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
    ];
    let original = RgbImage::from_pixel(12, 8, Rgb([94, 61, 26]));
    let mut encoded = Vec::new();
    let mut encoder = JpegEncoder::new(&mut encoded);
    encoder
        .set_exif_metadata(EXIF_ORIENTATION_6.to_vec())
        .unwrap();
    encoder
        .write_image(&original, 12, 8, ExtendedColorType::Rgb8)
        .unwrap();
    let raster = Raster::decode(&encoded).unwrap();
    assert_eq!(raster.pixels.dimensions(), (8, 12));
    let preview = raster.encode(&[], Output::Preview).unwrap();
    assert_eq!((preview.width, preview.height), (8, 12));
    let exported = raster.encode(&[Edit::RotateRight], Output::Jpeg).unwrap();
    let reopened = Raster::decode(&exported.bytes).unwrap();
    assert_eq!(reopened.pixels.dimensions(), (12, 8));
    assert!((i16::from(reopened.pixels.get_pixel(3, 3)[0]) - 94).abs() <= 5);
}
