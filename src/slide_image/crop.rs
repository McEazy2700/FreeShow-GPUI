//! Crop before any resize, including the downsample for API thumbnails.
//! The original photo never enters the export pixmap.
use crate::{
    Cue, Layer,
    audio::LocalMedia,
    rotation::{Raster, Rotation},
    show::{css, ext},
};
use anyhow::{Context, Result, bail, ensure};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage, codecs::png::PngDecoder};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub(super) fn validate(cue: &Cue, items: &Value) -> Result<()> {
    ensure!(cue.layers.len() <= 128, "Slide exceeds export limits");
    // A malformed or unsupported picture can be absent from compiled
    // layers. Validate source and layer together before opening any files.
    for (index, item) in items.as_array().into_iter().flatten().enumerate() {
        if item["cropping"].is_null() || item["hidden"] == true || item["disabled"] == true {
            continue;
        }
        let style = item["style"].as_str().unwrap_or_default();
        if css(style, "display") == Some("none") || css(style, "visibility") == Some("hidden") {
            continue;
        }
        let layer = cue
            .layers
            .iter()
            .find(|l| l.item == index)
            .context("Missing cropped media")?;
        let image = layer
            .image
            .as_ref()
            .context("Crops require a local picture")?;
        let Some(crop) = &layer.crop else {
            // A valid zero crop is an ordinary untrimmed image.
            ensure!(
                crate::crop::Crop::read(item).is_none(),
                "Invalid image crop"
            );
            continue;
        };
        ensure!(
            matches!(ext(image).as_str(), "png" | "jpg" | "jpeg") && crop.inner().is_some(),
            "Choose a valid crop on a local PNG or JPEG"
        );
        ensure!(
            item["fit"].is_null()
                || matches!(
                    item["fit"].as_str(),
                    Some("" | "contain" | "cover" | "fill" | "stretch" | "scale-down" | "none")
                ),
            "Unsupported image crop fit"
        );
        ensure!(
            layer.text.trim().is_empty()
                && layer.adjustment.is_none()
                && ["flipped", "flippedY"]
                    .iter()
                    .all(|&k| item[k].is_null() || item[k] == false)
                && ["filter", "filters"]
                    .iter()
                    .all(|&k| item[k].is_null() || matches!(item[k].as_str(), Some("" | "none")))
                && (item["blend"].is_null()
                    || matches!(item["blend"].as_str(), Some("" | "normal"))),
            "Crops with effects, flips, blending or composite text cannot be exported"
        );
        validate_style(style, layer)?;
    }
    Ok(())
}

fn validate_style(style: &str, layer: &Layer) -> Result<()> {
    let mut seen = [false; 3];
    for (key, value) in style.split(';').filter_map(|s| s.split_once(':')) {
        let k = key.trim();
        let normalized = k.to_ascii_lowercase();
        if let Some(i) = ["rotate", "transform", "transform-origin"]
            .iter()
            .position(|&name| name == normalized)
        {
            ensure!(!seen[i] && k == normalized, "Ambiguous image transform");
            seen[i] = true;
        }
        if matches!(
            normalized.as_str(),
            "scale"
                | "translate"
                | "clip-path"
                | "mask"
                | "mask-image"
                | "filter"
                | "-webkit-mask-image"
                | "-webkit-clip-path"
                | "clip"
                | "perspective"
        ) {
            ensure!(value.trim() == "none", "Unsupported image crop style");
        }
    }
    let transform = Rotation::editable(style, layer).context("Unsupported image crop transform")?;
    ensure!(
        transform.visible() == layer.rotation,
        "Refresh the cropped picture"
    );
    Ok(())
}

const ALLOC: u64 = 128 * 1024 * 1024;

fn decode(decoder: impl ImageDecoder) -> Result<RgbaImage> {
    let (w, h) = decoder.dimensions();
    ensure!(
        w > 0
            && h > 0
            && u64::from(w) * u64::from(h) <= 24_000_000
            && decoder.total_bytes() <= ALLOC,
        "Cropped picture exceeds decoder limits"
    );
    // GPUI samples stored pixels, without applying EXIF orientation.
    // Rotating a JPEG here would expose a different part of the source.
    Ok(DynamicImage::from_decoder(decoder)?.into_rgba8())
}

fn load(path: &Path, stamp: &LocalMedia) -> Result<RgbaImage> {
    ensure!(stamp.len() <= 48 * 1024 * 1024, "Picture exceeds 48 MiB");
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(ALLOC);
    let mut reader = ImageReader::open(path)?;
    let source = match ext(path).as_str() {
        "png" => {
            let png = PngDecoder::with_limits(reader.into_inner(), limits)?;
            ensure!(!png.is_apng()?, "Animated PNG crops cannot be exported");
            decode(png)?
        }
        "jpg" | "jpeg" => {
            reader.limits(limits);
            decode(reader.into_decoder()?)?
        }
        _ => bail!("Choose a PNG or JPEG"),
    };
    ensure!(
        stamp == &LocalMedia::read(path)?,
        "Picture changed during export"
    );
    Ok(source)
}

/// Repeated cuts from one picture share a single decoded source. Keep it
/// only while composing this preview, and release it before the next file.
#[derive(Default)]
pub(super) struct Source(Option<(PathBuf, LocalMedia, RgbaImage)>);

impl Source {
    pub(super) fn picture(&mut self, layer: &Layer, path: &Path) -> Result<(RgbaImage, [f32; 4])> {
        let stamp = LocalMedia::read(path)?;
        if let Some((stored, identity, source)) = &self.0
            && stored == path
        {
            ensure!(identity == &stamp, "Picture changed during export");
            return Raster::print_crop(layer, source).context("Cannot render the crop safely");
        }
        self.0 = None;
        let source = load(path, &stamp)?;
        let output = Raster::print_crop(layer, &source).context("Cannot render the crop safely")?;
        self.0 = Some((path.to_owned(), stamp, source));
        Ok(output)
    }
}
