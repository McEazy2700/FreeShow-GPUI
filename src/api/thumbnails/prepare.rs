//! Only the operator can call this file loader. Decode once for review.
//! The session never retains an original document, an active player or audio.
use super::*;
use crate::{audio::LocalMedia, show::ext};
use hayro::{
    PixmapSettings, RenderCache, RenderSettings,
    hayro_interpret::{InterpreterSettings, InterpreterWarning},
    hayro_syntax::Pdf,
    vello_cpu::color::palette::css::WHITE,
};
use image::{DynamicImage, Frame, ImageFormat, RgbaImage, codecs::jpeg::JpegEncoder};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

pub(super) struct Budget {
    pub stop: Arc<AtomicBool>,
    pub deadline: Instant,
}
impl Budget {
    fn check(&self) -> Result<()> {
        ensure!(
            !self.stop.load(Ordering::Acquire) && Instant::now() < self.deadline,
            "Thumbnail review expired"
        );
        Ok(())
    }
}

fn video(path: &Path, stamp: &LocalMedia, budget: &Budget) -> Result<RgbaImage> {
    ensure!(stamp.len() <= 2 * 1024 * 1024 * 1024, "Video exceeds 2 GiB");
    stamp.video(path)?;
    // Movie players are born muted, before the platform backend starts.
    let player = freeshow_media::Player::open(path, true)?;
    let end = Instant::now() + Duration::from_secs(6);
    loop {
        budget.check()?;
        ensure!(Instant::now() < end, "No video poster frame available");
        if let Some(frame) = player.poll()? {
            ensure!(
                frame.width > 0
                    && frame.height > 0
                    && u64::from(frame.width) * u64::from(frame.height) <= 16_777_216,
                "Video dimensions exceed the preview limit"
            );
            let mut rgba = RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
                .context("Invalid video pixels")?;
            for pixel in rgba.pixels_mut() {
                pixel.0.swap(0, 2);
                pixel.0[3] = 255;
            }
            return Ok(shrink(rgba, EDGE));
        }
        std::thread::sleep(Duration::from_millis(12));
    }
}
fn shrink(image: RgbaImage, edge: u32) -> RgbaImage {
    if image.width() <= edge && image.height() <= edge {
        image
    } else {
        DynamicImage::ImageRgba8(image)
            .thumbnail(edge, edge)
            .into_rgba8()
    }
}

impl Review {
    fn add(&mut self, mut image: RgbaImage) -> Result<()> {
        let (width, height) = image.dimensions();
        ensure!(
            (1..=EDGE).contains(&width) && (1..=EDGE).contains(&height),
            "Invalid preview dimensions"
        );
        let png = self.snapshot.kind == Kind::Image;
        let mut bytes = Vec::new();
        if png {
            // Prevent hidden RGB values under fully transparent pixels from
            // becoming a second, invisible image in an exported PNG.
            for pixel in image.pixels_mut() {
                if pixel[3] == 0 {
                    pixel.0 = [0; 4];
                }
            }
            image.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)?;
        } else {
            JpegEncoder::new_with_quality(&mut bytes, 84).encode_image(&image)?;
        }
        ensure!(
            bytes.len() <= MAX_PAGE && self.snapshot.bytes() + bytes.len() <= MAX_DOCUMENT,
            "This document exceeds the thumbnail storage limit"
        );
        self.snapshot.pages.push(Page {
            bytes,
            width,
            height,
        });
        let mut rgba = shrink(image, 220);
        for pixel in rgba.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        self.previews
            .push(Arc::new(RenderImage::new([Frame::new(rgba)])));
        Ok(())
    }

    fn pdf(&mut self, path: &Path, stamp: &LocalMedia, budget: &Budget) -> Result<()> {
        const INPUT: u64 = 24 * MIB as u64;
        ensure!(stamp.len() <= INPUT, "Choose a PDF of at most 24 MiB");
        let mut data = Vec::with_capacity(stamp.len() as usize);
        File::open(path)?.take(INPUT + 1).read_to_end(&mut data)?;
        ensure!(
            data.len() as u64 == stamp.len()
                && data[..data.len().min(1024)]
                    .windows(5)
                    .any(|b| b == b"%PDF-"),
            "Missing PDF header"
        );
        budget.check()?;
        let pdf = Pdf::new(data).map_err(|_| anyhow::anyhow!("Cannot open this PDF"))?;
        ensure!(
            (1..=MAX_PAGES).contains(&pdf.pages().len()),
            "Choose a PDF with 1 to 64 pages"
        );
        crate::text::preflight_thumbnail(&pdf)?;
        let failed = Arc::new(AtomicBool::new(false));
        let flag = failed.clone();
        let interpreter = InterpreterSettings {
            warning_sink: Arc::new(move |warning| {
                if matches!(
                    warning,
                    InterpreterWarning::ImageDecodeFailure | InterpreterWarning::UnsupportedFont
                ) {
                    flag.store(true, Ordering::Release);
                }
            }),
            ..Default::default()
        };
        let settings = RenderSettings::default();
        for chunk in pdf.pages().chunks(8) {
            let cache = RenderCache::new();
            for page in chunk {
                budget.check()?;
                let (w, h) = page.render_dimensions();
                let scale = EDGE as f32 / w.max(h);
                ensure!(
                    scale.is_finite() && w * scale >= 1.0 && h * scale >= 1.0,
                    "Invalid page geometry"
                );
                if page.raw().contains_key(b"Contents") {
                    ensure!(
                        page.page_stream().context("Invalid PDF page")?.len() <= 8 * MIB,
                        "Page stream exceeds 8 MiB"
                    );
                }
                let bitmap = hayro::render(
                    page,
                    &cache,
                    &interpreter,
                    &settings,
                    &PixmapSettings {
                        x_scale: scale,
                        y_scale: scale,
                        bg_color: WHITE,
                    },
                );
                ensure!(
                    !failed.load(Ordering::Acquire),
                    "Unable to render a PDF image or font"
                );
                let image = RgbaImage::from_raw(
                    bitmap.width().into(),
                    bitmap.height().into(),
                    bitmap.data_as_u8_slice().to_vec(),
                )
                .context("Invalid PDF pixels")?;
                self.add(image)?;
            }
        }
        Ok(())
    }
}

pub(super) fn load(path: PathBuf, budget: Budget) -> Result<Review> {
    budget.check()?;
    let kind = match ext(&path).as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" => Kind::Image,
        "pdf" => Kind::Pdf,
        _ if crate::video::video(&path) => Kind::Video,
        _ => anyhow::bail!("Choose a local picture, video or PDF"),
    };
    let stamp = LocalMedia::read(&path)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .context("Invalid file name")?
        .to_owned();
    ensure!(name.len() <= 1024, "File name too long");
    let mut review = Review {
        snapshot: Snapshot {
            key: crate::id(),
            path: path.clone(),
            name,
            kind,
            pages: vec![],
        },
        previews: vec![],
        current: 0,
    };
    match kind {
        Kind::Image => review.add(stamp.image(&path, 288, 288)?)?,
        Kind::Video => review.add(video(&path, &stamp, &budget)?)?,
        Kind::Pdf => review.pdf(&path, &stamp, &budget)?,
    }
    budget.check()?;
    ensure!(
        LocalMedia::read(&path)? == stamp,
        "File changed during review"
    );
    Ok(review)
}
