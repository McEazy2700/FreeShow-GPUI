//! An image is resampled once per design, not once per output frame.
//! GPUI's existing asynchronous photo variant cache bounds retention.
use super::{P, Turn};
use crate::{Layer, decoration::Fit};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use std::sync::Arc;

#[derive(Clone, Hash, PartialEq, Eq)]
pub(crate) struct Raster {
    // Store finite float bits so cache keys preserve exact authored bounds.
    geometry: [u32; 3],
    fit: Fit,
    // Expanded media bounds relative to the cropped viewport. Two
    // opposing cuts of equal size must never share a cached texture.
    inner: [u32; 4],
    padding: [u32; 4],
    corners: [u32; 4],
}

impl Raster {
    pub(super) fn new(l: &Layer, rotation: super::Rotation) -> Self {
        let mut size = [l.bounds[2], l.bounds[3]];
        let mut padding = [0.; 4];
        let mut corners = [0.; 4];
        if let Some(panel) = &l.panel {
            let border = panel.stroke.map_or(0., |s| s.0);
            padding = panel.padding.map(|n| n + border);
            corners = panel.corners;
        }
        // A pointer drag on rotated layers is proportional. Keep the
        // original asset throughout preview and resample only on Apply.
        let [w, h] = rotation.design;
        if w > 0.
            && h > 0.
            && padding == [0.; 4]
            && corners == [0.; 4]
            && !matches!(l.fit, Fit::Down | Fit::None)
            && (size[0] * h - size[1] * w).abs() < 0.0001 * w * h
        {
            size = rotation.design;
        }
        let size = rotation.visible_size(size);
        let inner = match &l.crop {
            Some(crop) => crop.inner().unwrap_or([0.; 4]),
            None => [0., 0., 1., 1.],
        };
        Self {
            geometry: [size[0], size[1], rotation.degrees].map(f32::to_bits),
            inner: inner.map(f32::to_bits),
            fit: l.fit,
            padding: padding.map(f32::to_bits),
            corners: corners.map(f32::to_bits),
        }
    }
    fn grid(&self) -> Option<(u32, u32)> {
        let [w, h, a] = self.geometry.map(f32::from_bits);
        let [_, _, zoom_x, zoom_y] = self.inner.map(f32::from_bits);
        if zoom_x <= 0. || zoom_y <= 0. {
            return None;
        }
        let [rw, rh] = Turn::new(a).size([w, h]);
        if ![rw, rh]
            .iter()
            .all(|n| n.is_finite() && *n > 0. && *n < 8192.)
        {
            return None;
        }
        let factor = (1920. * 1080. / (rw * rh))
            .sqrt()
            .min(1.)
            .min(4096. / rw.max(rh));
        Some((
            (rw * factor).round().max(1.) as u32,
            (rh * factor).round().max(1.) as u32,
        ))
    }
    pub(crate) fn bytes(&self) -> usize {
        self.grid().map_or(0, |(w, h)| w as usize * h as usize * 4)
    }
    pub(crate) fn render(&self, source: &RenderImage) -> Option<(Arc<RenderImage>, usize)> {
        // Only single-frame PNGs and JPEGs use this path.
        if source.frame_count() != 1 {
            return None;
        }
        let bytes = source.as_bytes(0)?;
        let dim = source.size(0);
        let iw = usize::try_from(dim.width.0).ok()?;
        let ih = usize::try_from(dim.height.0).ok()?;
        let out = self.rasterize(bytes, iw, ih)?;
        let size = out.as_raw().len();
        Some((Arc::new(RenderImage::new([Frame::new(out)])), size))
    }

    /// The static exporter and GPUI use different color orders. Sampling
    /// is symmetric in the three color channels, so keep either one intact.
    pub(crate) fn print_crop(layer: &Layer, source: &RgbaImage) -> Option<(RgbaImage, [f32; 4])> {
        layer.crop.as_ref()?.inner()?;
        let rotation = layer
            .rotation
            .or_else(|| super::Rotation::editable("", layer))?;
        let raster = Self::new(layer, rotation);
        let image = raster.rasterize(
            source.as_raw(),
            source.width() as usize,
            source.height() as usize,
        )?;
        Some((image, rotation.bounds(layer.bounds, 1.)))
    }

    fn rasterize(&self, bytes: &[u8], iw: usize, ih: usize) -> Option<RgbaImage> {
        let (width, height) = self.grid()?;
        if iw == 0 || ih == 0 || iw.checked_mul(ih)?.checked_mul(4)? != bytes.len() {
            return None;
        }
        let [w, h, a] = self.geometry.map(f32::from_bits);
        let inverse = Turn::new(-a);
        let [rw, rh] = inverse.size([w, h]);
        let native = [iw as f32, ih as f32];
        let [t, r, b, l] = self.padding.map(f32::from_bits);
        let corners = self.corners.map(f32::from_bits);
        let [inner_w, inner_h] = [(w - r - l).max(0.), (h - t - b).max(0.)];
        // Apply object-fit to the expanded media element before clipping.
        // Even a 99% cut only allocates the final visible, turned image.
        let [ox, oy, zoom_x, zoom_y] = self.inner.map(f32::from_bits);
        let [fw, fh] = fitted(
            self.fit,
            [(inner_w * zoom_x).max(0.01), (inner_h * zoom_y).max(0.01)],
            native,
        );
        let horizontal = Axis::new(inner_w, fw, native[0], ox, zoom_x);
        let vertical = Axis::new(inner_h, fh, native[1], oy, zoom_y);
        let [step_x, step_y] = [rw / width as f32, rh / height as f32];
        let mut out = RgbaImage::new(width, height);
        for (x, y, pixel) in out.enumerate_pixels_mut() {
            let [u, v] = inverse.vector([
                (x as f32 + 0.5) * step_x - rw * 0.5,
                (y as f32 + 0.5) * step_y - rh * 0.5,
            ]);
            let dx = w * 0.5 - u.abs();
            let dy = h * 0.5 - v.abs();
            if dx < 0. || dy < 0. {
                continue;
            }
            let radius = corners[match (u < 0., v < 0.) {
                (true, true) => 0,
                (false, true) => 1,
                (false, false) => 2,
                (true, false) => 3,
            }]
            .min(w.min(h) * 0.5);
            if dx < radius
                && dy < radius
                && (dx - radius).powi(2) + (dy - radius).powi(2) > radius * radius
            {
                continue;
            }
            let (u, v) = (u + (r - l) * 0.5, v + (b - t) * 0.5);
            let (Some(x), Some(y)) = (horizontal.source(u), vertical.source(v)) else {
                continue;
            };
            pixel.0 = sample(bytes, iw, ih, x, y);
        }
        Some(out)
    }
}

/// Inverse mapping on one image axis, in unrotated coordinates relative
/// to the viewport center. The crop window and the fit can both add clipping.
struct Axis {
    start: f32,
    end: f32,
    origin: f32,
    scale: f32,
    first: f32,
    last: f32,
}

impl Axis {
    fn new(view: f32, fitted: f32, pixels: f32, offset: f32, expansion: f32) -> Self {
        let center = view * (offset + 0.5 * expansion - 0.5);
        let origin = center - 0.5 * fitted;
        let start = origin.max(-0.5 * view);
        let end = (center + 0.5 * fitted).min(0.5 * view);
        let scale = pixels / fitted;
        // Bilinear taps must not borrow hidden texels across a crop edge
        // when an image is enlarged. For a sub-texel sliver the nearest
        // texel at its midpoint is the only available sample.
        let mut first = ((start - origin) * scale - 0.5).ceil().max(0.);
        let mut last = ((end - origin) * scale - 0.5).floor().min(pixels - 1.);
        if expansion == 1. && offset == 0. {
            // No crop on this axis. Keep ordinary cover/contain interpolation.
            first = 0.;
            last = pixels - 1.;
        } else if first > last {
            first = ((0.5 * (start + end) - origin) * scale)
                .floor()
                .clamp(0., pixels - 1.);
            last = first;
        }
        Self {
            start,
            end,
            origin,
            scale,
            first,
            last,
        }
    }

    #[inline]
    fn source(&self, local: f32) -> Option<f32> {
        if local <= self.start || local >= self.end {
            return None;
        }
        Some(((local - self.origin) * self.scale - 0.5).clamp(self.first, self.last))
    }
}

fn fitted(fit: Fit, [w, h]: P, [iw, ih]: P) -> P {
    let (x, y) = (w / iw, h / ih);
    let scale = match fit {
        Fit::Fill => return [w, h],
        Fit::Cover => x.max(y),
        Fit::Contain => x.min(y),
        Fit::Down => x.min(y).min(1.),
        Fit::None => 1.,
    };
    [iw * scale, ih * scale]
}

// BGRA in, BGRA out. Interpolate with premultiplied alpha so transparent
// pixels carrying arbitrary color do not create a fringe.
fn sample(bytes: &[u8], w: usize, h: usize, x: f32, y: f32) -> [u8; 4] {
    let x = x.clamp(0., (w - 1) as f32);
    let y = y.clamp(0., (h - 1) as f32);
    let (i, j) = (x as usize, y as usize);
    let (a, b) = (x - i as f32, y - j as f32);
    let (right, bottom) = ((i + 1).min(w - 1), (j + 1).min(h - 1));
    let mut rgba = [0.; 4];
    for (px, py, t) in [
        (i, j, (1. - a) * (1. - b)),
        (right, j, a * (1. - b)),
        (i, bottom, (1. - a) * b),
        (right, bottom, a * b),
    ] {
        let k = (py * w + px) * 4;
        let alpha = t * bytes[k + 3] as f32;
        rgba[3] += alpha;
        for c in 0..3 {
            rgba[c] += alpha * bytes[k + c] as f32
        }
    }
    if rgba[3] < 0.5 {
        return [0; 4];
    }
    let mut out = [0; 4];
    out[3] = rgba[3].round() as u8;
    for c in 0..3 {
        out[c] = (rgba[c] / rgba[3]).round() as u8
    }
    out
}

#[cfg(test)]
#[path = "crops.rs"]
mod crops;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotates_real_bgra_rows_and_preserves_transparent_edges() {
        let bytes = [1, 2, 3, 4, 5, 6]
            .into_iter()
            .flat_map(|b| [b, 0, 0, 255])
            .collect();
        let source = RenderImage::new([Frame::new(RgbaImage::from_raw(3, 2, bytes).unwrap())]);
        let raster = Raster {
            geometry: [3., 2., 90.].map(f32::to_bits),
            fit: Fit::Fill,
            inner: [0., 0., 1., 1.].map(f32::to_bits),
            padding: [0; 4],
            corners: [0; 4],
        };
        let (out, size) = raster.render(&source).unwrap();
        assert_eq!(size, 24);
        assert_eq!(raster.grid(), Some((2, 3)));
        let blues = out
            .as_bytes(0)
            .unwrap()
            .chunks_exact(4)
            .map(|p| p[0])
            .collect::<Vec<_>>();
        assert_eq!(blues, [4, 1, 5, 2, 6, 3]);
        assert_eq!(
            sample(&[255, 0, 0, 0, 0, 0, 200, 255], 2, 1, 0.5, 0.),
            [0, 0, 200, 128]
        );
    }
    #[test]
    fn uniform_preview_reuses_the_original_asset_and_preserves_masks() {
        let mut layer = Layer::read(
            0,
            &serde_json::json!({"src":"art.png","style":"width:120px;height:80px;transform:rotate(90deg)"}),
        );
        let r = layer.rotation.unwrap();
        let key = Raster::new(&layer, r);
        layer.bounds = [5., 10., 240., 160.];
        assert!(Raster::new(&layer, r) == key);
        layer.bounds[2] = 200.;
        assert!(Raster::new(&layer, r) != key);
        let layer = Layer::read(
            0,
            &serde_json::json!({"src":"art.png","fit":"fill","style":"width:100px;height:100px;padding:10px;border-radius:50%;transform:rotate(90deg)"}),
        );
        let key = Raster::new(&layer, layer.rotation.unwrap());
        let source = RenderImage::new([Frame::new(RgbaImage::from_pixel(
            1,
            1,
            image::Rgba([255; 4]),
        ))]);
        let out = key.render(&source).unwrap().0;
        let alpha = |x: usize, y: usize| out.as_bytes(0).unwrap()[(y * 100 + x) * 4 + 3];
        assert_eq!(alpha(50, 50), 255);
        assert_eq!(alpha(11, 11), 0);
        assert_eq!(alpha(6, 50), 0);
    }

    #[test]
    fn image_fit_and_cache_bounds_are_independent_of_viewport() {
        assert_eq!(fitted(Fit::Cover, [120., 90.], [100., 50.]), [180., 90.]);
        let [w, h] = fitted(Fit::Contain, [120., 90.], [100., 50.]);
        assert!((w - 120.).abs() < 0.001 && (h - 60.).abs() < 0.001);
        assert_eq!(fitted(Fit::Down, [120., 90.], [100., 50.]), [100., 50.]);
        let raster = Raster {
            geometry: [3840., 2160., 45.].map(f32::to_bits),
            fit: Fit::Fill,
            inner: [0., 0., 1., 1.].map(f32::to_bits),
            padding: [0; 4],
            corners: [0; 4],
        };
        let (w, h) = raster.grid().unwrap();
        assert!(w * h <= 2_080_000);
    }
}
