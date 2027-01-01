//! Static slides and thumbnails already have RGBA pixels. Keep the path typed
//! so resizing and saving do not instantiate every DynamicImage encoder.
use image::{
    ExtendedColorType, ImageEncoder, RgbaImage,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
};
pub(crate) fn png(pixels: &RgbaImage) -> image::ImageResult<Vec<u8>> {
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes).write_image(
        pixels.as_raw(),
        pixels.width(),
        pixels.height(),
        ExtendedColorType::Rgba8,
    )?;
    Ok(bytes)
}
pub(crate) fn jpeg(pixels: &RgbaImage, quality: u8) -> image::ImageResult<Vec<u8>> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, quality).encode_image(pixels)?;
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alpha_and_odd_dimensions_survive_the_typed_export_path() {
        let pixels = RgbaImage::from_fn(127, 73, |x, y| {
            image::Rgba([x as u8, y as u8, (x ^ y) as u8, (x * y) as u8])
        });
        let dynamic = image::DynamicImage::ImageRgba8(pixels.clone());
        let rgba = image::imageops::resize(&pixels, 60, 40, image::imageops::FilterType::Triangle);
        assert_eq!(
            rgba,
            dynamic
                .resize_exact(60, 40, image::imageops::FilterType::Triangle)
                .into_rgba8()
        );
        assert_eq!(
            image::load_from_memory(&png(&rgba).unwrap())
                .unwrap()
                .into_rgba8(),
            rgba
        );
        let mut previous = Vec::new();
        JpegEncoder::new_with_quality(&mut previous, 86)
            .encode_image(&image::DynamicImage::ImageRgba8(rgba.clone()).to_rgb8())
            .unwrap();
        assert_eq!(jpeg(&rgba, 86).unwrap(), previous);
    }
}
