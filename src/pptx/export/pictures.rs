//! Only decode bounded local raster files. Re-encoding deliberately discards
//! source filenames, EXIF/GPS metadata, comments and trailing data.
use super::*;
use crate::{decoration::Fit, show::local_file};
use image::{
    DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits,
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType, PngEncoder},
    },
};
use std::io::{Cursor, Read};

#[derive(Clone, Copy)]
pub(super) struct Image {
    index: usize,
    ext: &'static str,
    w: u32,
    h: u32,
}
impl Image {
    pub fn link(self, rid: usize) -> String {
        parts::rel(
            rid,
            "image",
            &format!("../media/image{}.{}", self.index, self.ext),
        )
    }
    /// Intersect the fitted source with the visible box. This composes
    /// FreeShow's manual clip/zoom with cover, contain or scale-down in
    /// one DrawingML source rectangle without another raster conversion.
    pub fn picture(
        self,
        id: usize,
        mut bounds: [f32; 4],
        fit: Fit,
        opacity: f32,
        inner: Option<[f32; 4]>,
        turn: Option<rotation::Orientation>,
    ) -> Option<String> {
        let inner = inner.unwrap_or([0., 0., 1., 1.]);
        let size = [self.w as f32, self.h as f32];
        let sx = bounds[2] * inner[2] / size[0];
        let sy = bounds[3] * inner[3] / size[1];
        let uniform = match fit {
            Fit::Cover => sx.max(sy),
            Fit::Contain => sx.min(sy),
            Fit::Down => sx.min(sy).min(1.),
            Fit::None | Fit::Fill => 1.,
        };
        let mut margins = [0u32; 4];
        for j in 0..2 {
            let box_size = bounds[j + 2];
            let unscaled = inner[j + 2] * box_size;
            let painted = if matches!(fit, Fit::Fill) {
                unscaled
            } else {
                size[j] * uniform
            };
            let start = inner[j] * box_size + (unscaled - painted) * 0.5;
            let end = start + painted;
            let visible_start = start.max(0.);
            let visible_end = end.min(box_size);
            if visible_end <= visible_start || painted <= 0. {
                return None;
            }
            let to_pct = |v: f32| (v / painted * 100_000.).round().clamp(0., 99_999.) as u32;
            margins[j] = to_pct(visible_start - start);
            margins[j + 2] = to_pct(end - visible_end).min(99_999 - margins[j]);
            bounds[j] += visible_start;
            bounds[j + 2] = (visible_end - visible_start).max(1.);
        }
        let [l, t, r, b] = margins;
        let crop = if margins == [0; 4] {
            String::new()
        } else {
            format!(r#"<a:srcRect l="{l}" t="{t}" r="{r}" b="{b}"/>"#)
        };
        let transform = rotation::drawing(bounds, turn);
        let alpha = if opacity < 1. {
            format!(
                r#"<a:alphaModFix amt="{}"/>"#,
                (opacity * 100_000.).round() as u32
            )
        } else {
            String::new()
        };
        Some(format!(
            r#"<p:pic>
<p:nvPicPr><p:cNvPr id="{id}" name="Picture {id}"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>
<p:blipFill><a:blip r:embed="rId{id}">{alpha}</a:blip>{crop}<a:stretch><a:fillRect/></a:stretch></p:blipFill>
<p:spPr>{transform}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln><a:noFill/></a:ln></p:spPr>
</p:pic>"#
        ))
    }
}

fn encode(im: DynamicImage, jpeg: bool) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    if jpeg {
        let rgb = im.into_rgb8();
        JpegEncoder::new_with_quality(&mut output, 92).write_image(
            &rgb,
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )?;
    } else {
        let rgba = im.into_rgba8();
        PngEncoder::new_with_quality(&mut output, CompressionType::Fast, FilterType::Sub)
            .write_image(
                &rgba,
                rgba.width(),
                rgba.height(),
                image::ExtendedColorType::Rgba8,
            )?;
    }
    Ok(output)
}

impl Deck<'_> {
    fn decode(&mut self, path: &Path) -> Result<(DynamicImage, ImageFormat)> {
        ensure!(
            path.is_absolute() && local_file(path) && path.as_os_str().len() <= 4096,
            "Expected a local image"
        );
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        ensure!(
            matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif"),
            "Unsupported image"
        );
        let meta = path.symlink_metadata()?;
        let limit = 32 * MIB as u64;
        ensure!(
            meta.is_file() && meta.len() <= limit && meta.len() <= self.input_bytes,
            "Image source limit"
        );
        let mut bytes = Vec::new();
        File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
        self.input_bytes = self.input_bytes.saturating_sub(bytes.len() as u64);
        ensure!(bytes.len() <= limit as usize, "Image source exceeds 32 MiB");
        let format = image::guess_format(&bytes)?;
        ensure!(
            matches!(
                format,
                ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP
            ),
            "Unsupported raster image"
        );
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(128 * MIB as u64);
        reader.limits(limits);
        let mut decoder = reader.into_decoder()?;
        let (w, h) = decoder.dimensions();
        let pixels = u64::from(w) * u64::from(h);
        ensure!(
            pixels > 0 && pixels <= 24_000_000,
            "Invalid picture dimensions"
        );
        self.pixels = self
            .pixels
            .checked_sub(pixels)
            .context("Image pixel limit")?;
        let orientation = decoder.orientation()?;
        let mut im = DynamicImage::from_decoder(decoder)?;
        im.apply_orientation(orientation);
        Ok((im, format))
    }

    async fn embed(&mut self, im: DynamicImage, jpeg: bool) -> Result<Image> {
        ensure!(self.media_count < 1800, "Too many PowerPoint images");
        self.media_count += 1;
        let index = self.media_count;
        let ext = if jpeg { "jpg" } else { "png" };
        let info = Image {
            index,
            ext,
            w: im.width(),
            h: im.height(),
        };
        let bytes = encode(im, jpeg)?;
        ensure!(
            bytes.len() <= 32 * MIB,
            "Encoded PowerPoint picture exceeds 32 MiB"
        );
        self.entry(
            format!("ppt/media/image{index}.{ext}"),
            &bytes,
            Compression::Stored,
        )
        .await?;
        Ok(info)
    }
    pub(super) async fn image(&mut self, path: &Path, destination: &Path) -> Result<Option<Image>> {
        if let Some(hit) = self.images.get(path) {
            return Ok(*hit);
        }
        ensure!(
            path != destination,
            "Choose a destination other than a source picture"
        );
        ensure!(
            self.images.len() < 1800,
            "Too many PowerPoint source images"
        );
        if path.as_os_str().len() > 4096 {
            self.work.warn("unavailable pictures omitted");
            return Ok(None);
        }
        let result = match self.decode(path) {
            Ok((im, format)) => {
                if matches!(format, ImageFormat::Gif | ImageFormat::WebP) {
                    self.work.warn("GIF/WebP still frames");
                }
                Some(self.embed(im, format == ImageFormat::Jpeg).await?)
            }
            Err(_) => {
                self.work.warn("unavailable pictures omitted");
                None
            }
        };
        self.images.insert(path.to_owned(), result);
        Ok(result)
    }
    pub(super) async fn qr(
        &mut self,
        size: u16,
        spans: &[(u16, u16, u16)],
        ink: gpui::Rgba,
        bg: gpui::Rgba,
    ) -> Result<Image> {
        let n = u32::from(size) * 4;
        ensure!((1..=800).contains(&n), "Invalid QR code size");
        self.pixels = self
            .pixels
            .checked_sub(u64::from(n) * u64::from(n))
            .context("Too many QR images")?;
        let color =
            |c: gpui::Rgba| image::Rgba([c.r, c.g, c.b, c.a].map(|x| (255. * x).round() as u8));
        let mut pixels = image::RgbaImage::from_pixel(n, n, color(bg));
        let ink = color(ink);
        for &(start, end, row) in spans {
            for y in u32::from(row) * 4..(u32::from(row) + 1) * 4 {
                for x in u32::from(start) * 4..u32::from(end) * 4 {
                    pixels.put_pixel(x, y, ink);
                }
            }
        }
        self.embed(DynamicImage::ImageRgba8(pixels), false).await
    }
}
