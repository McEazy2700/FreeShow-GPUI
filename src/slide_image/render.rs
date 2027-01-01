//! Render a frozen design. Never read a screen, microphone or live source.
use crate::{
    Cue, Layer,
    animation::spin::{Segment, print_paths},
    decoration::Fit,
};
use anyhow::{Context, Result, ensure};
use cosmic_text::FontSystem;
use image::RgbaImage;
use tiny_skia::{
    Color, FillRule, FilterQuality, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke,
    Transform,
};

fn ink(c: gpui::Rgba, opacity: f32) -> Color {
    Color::from_rgba(c.r, c.g, c.b, c.a * opacity).unwrap_or(Color::TRANSPARENT)
}
fn file(path: &std::path::Path) -> Result<RgbaImage> {
    crate::audio::LocalMedia::read(path)?.image(path, 1920, 1080)
}
fn picture(
    dst: &mut Pixmap,
    mut rgba: RgbaImage,
    size: [f32; 2],
    fit: Fit,
    alpha: f32,
    transform: Transform,
    clip: Option<(&Path, Transform)>,
) -> Result<()> {
    let (iw, ih) = rgba.dimensions();
    let [w, h] = size;
    let (a, b) = (w / iw as f32, h / ih as f32);
    let (sx, sy) = match fit {
        Fit::Cover => (a.max(b), a.max(b)),
        Fit::Fill => (a, b),
        Fit::Contain => (a.min(b), a.min(b)),
        Fit::None => (1., 1.),
        Fit::Down => (a.min(b).min(1.), a.min(b).min(1.)),
    };
    for px in rgba.pixels_mut() {
        let opacity = px[3] as u16;
        for c in &mut px.0[..3] {
            *c = ((*c as u16 * opacity + 127) / 255) as u8;
        }
    }
    let src = Pixmap::from_vec(
        rgba.into_raw(),
        tiny_skia::IntSize::from_wh(iw, ih).context("Invalid dimensions")?,
    )
    .context("Invalid image")?;
    let mut mask = None;
    if let Some((path, clip_transform)) = clip {
        let mut stencil = Mask::new(dst.width(), dst.height()).context("Invalid mask")?;
        stencil.fill_path(path, FillRule::Winding, true, clip_transform);
        mask = Some(stencil);
    }
    let frame = transform
        .pre_translate((w - sx * iw as f32) * 0.5, (h - sy * ih as f32) * 0.5)
        .pre_scale(sx, sy);
    dst.draw_pixmap(
        0,
        0,
        src.as_ref(),
        &PixmapPaint {
            opacity: alpha,
            quality: FilterQuality::Bilinear,
            ..Default::default()
        },
        frame,
        mask.as_ref(),
    );
    Ok(())
}
fn panel(layer: &Layer, size: [f32; 2]) -> Result<Path> {
    let dec = layer.panel.as_ref();
    let points = match dec.and_then(|p| p.art.as_deref()) {
        Some(art) => art.print_path(size),
        None => crate::shapes::Art::rounded_path(size, dec.map_or([0.; 4], |p| p.corners)),
    };
    let mut path = PathBuilder::new();
    for (i, [x, y]) in points.into_iter().enumerate() {
        if i == 0 {
            path.move_to(x, y)
        } else {
            path.line_to(x, y)
        }
    }
    path.close();
    path.finish().context("Unsupported outline")
}
fn layer(
    dst: &mut Pixmap,
    l: &Layer,
    fonts: &mut Option<FontSystem>,
    crops: &mut super::crop::Source,
) -> Result<()> {
    let [x, y, w, h] = l.bounds;
    let p = l.panel.as_deref();
    let alpha = p.map_or(1., |a| a.opacity);
    if alpha <= 0. || w <= 0. || h <= 0. {
        return Ok(());
    }
    ensure!(
        l.bounds.iter().all(|v| v.is_finite() && v.abs() <= 100000.),
        "Invalid layer dimensions"
    );
    ensure!(
        l.video.is_none()
            && l.camera.is_none()
            && l.widget.is_none()
            && l.timing.is_none()
            && l.scrolling.is_none()
            && !l.line_reveal
            && !l.click_reveal,
        "Select a static slide without video, widgets, motion or reveals"
    );
    ensure!(
        l.adjustment.is_none(),
        "Media effects are unavailable in PNG export"
    );
    let mut tx = Transform::from_translate(x, y);
    if let Some(rotation) = l.rotation {
        let [cx, cy] = rotation.origin(w, h);
        tx = tx.pre_rotate_at(rotation.degrees(), cx, cy);
    }
    let [w, h] = if let Some(crop) = &l.crop {
        let [left, top, width, height] = crop.bounds([0., 0., w, h]).context("Invalid crop")?;
        // The clip moves in item space. Its pivot remains that of the
        // original box, including when the crop trims just one edge.
        tx = tx.pre_translate(left, top);
        [width, height]
    } else {
        [w, h]
    };
    let size = [w, h];
    let outline = panel(l, size)?;
    let mut paint = Paint::default();
    if let Some(p) = p {
        if let Some(gradient) = p.art.as_ref().and_then(|s| s.print_fill(size, alpha)) {
            paint.shader = gradient;
            dst.fill_path(&outline, &paint, FillRule::Winding, tx, None);
        } else if let Some(fill) = p.fill {
            paint.set_color(ink(fill, alpha));
            dst.fill_path(&outline, &paint, FillRule::Winding, tx, None);
        }
    }
    if let Some(path) = &l.image {
        if l.crop.is_some() {
            let (image, [left, top, width, height]) = crops.picture(l, path)?;
            // The crop raster already contains the turn and the fitted
            // pixels. Use its axis-aligned bounds for placement, preserving
            // the independently transformed panel outline for the mask.
            picture(
                dst,
                image,
                [width, height],
                Fit::Fill,
                alpha,
                Transform::from_translate(left, top),
                Some((&outline, tx)),
            )?;
        } else {
            // Avoid overlapping the full crop source with the next decode.
            *crops = super::crop::Source::default();
            picture(
                dst,
                file(path)?,
                size,
                l.fit,
                alpha,
                tx,
                Some((&outline, tx)),
            )?;
        }
    }
    if let Some((width, color)) = p.and_then(|p| p.stroke) {
        paint.set_color(ink(color, alpha));
        dst.stroke_path(
            &outline,
            &paint,
            &Stroke {
                width,
                ..Default::default()
            },
            tx,
            None,
        );
    }
    if l.text.trim().is_empty() {
        return Ok(());
    }
    let [top, right, bottom, left] = p.map_or([0.; 4], |p| p.padding);
    let (tw, th) = ((w - left - right).max(1.), (h - top - bottom).max(1.));
    let plan = print_paths(l, tw, th, fonts.get_or_insert_with(FontSystem::new))
        .context("Cannot draw these glyphs with installed fonts")?;
    let text = tx.pre_translate(left + tw * 0.5, top + th * 0.5);
    for (color, segments) in plan.iter() {
        let mut b = PathBuilder::new();
        for &command in segments {
            match command {
                Segment::Move(p) => b.move_to(p.x.into(), p.y.into()),
                Segment::Line(p) => b.line_to(p.x.into(), p.y.into()),
                Segment::Quad(p, q) => b.quad_to(q.x.into(), q.y.into(), p.x.into(), p.y.into()),
                Segment::Cubic(p, q, r) => b.cubic_to(
                    q.x.into(),
                    q.y.into(),
                    r.x.into(),
                    r.y.into(),
                    p.x.into(),
                    p.y.into(),
                ),
                Segment::Close => b.close(),
            }
        }
        if let Some(path) = b.finish() {
            paint.set_color(ink((*color).into(), alpha));
            dst.fill_path(&path, &paint, FillRule::Winding, text, None);
        }
    }
    Ok(())
}
pub(super) fn draw(cue: &Cue) -> Result<RgbaImage> {
    ensure!(
        !cue.disabled && cue.motion.is_none(),
        "Choose an enabled slide with a still background"
    );
    ensure!(
        cue.layers.len() <= 128 && cue.layers.iter().map(|l| l.text.len()).sum::<usize>() <= 32768,
        "Slide exceeds export limits"
    );
    let mut dst = Pixmap::new(1920, 1080).context("Invalid dimensions")?;
    let [_, r, g, b] = crate::filters::solid(cue).to_be_bytes();
    dst.fill(Color::from_rgba8(r, g, b, 255));
    if cue.image.is_some() || cue.bg == "night" {
        ensure!(
            cue.adjustment.is_none(),
            "Background effects are unavailable in PNG export"
        );
        let (rgba, alpha) = match &cue.image {
            Some(path) => (file(path)?, 1.),
            None => (
                image::load_from_memory(include_bytes!("../../assets/night.jpg"))?.into_rgba8(),
                205. / 255.,
            ),
        };
        picture(
            &mut dst,
            rgba,
            [1920., 1080.],
            Fit::Cover,
            alpha,
            Transform::identity(),
            None,
        )?;
    }
    let mut fonts = None;
    let mut crops = super::crop::Source::default();
    for l in cue.layers.iter() {
        let cased = l.display_case();
        layer(
            &mut dst,
            cased.as_ref().unwrap_or(l),
            &mut fonts,
            &mut crops,
        )?;
    }
    RgbaImage::from_raw(1920, 1080, dst.take()).context("Invalid frame")
}
