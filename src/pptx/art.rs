use super::*;
use image::{
    ImageEncoder, ImageFormat as Format, ImageReader, Limits, Rgba, RgbaImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use std::{
    fs::File,
    io::{BufWriter, Cursor, Write},
};

pub(super) struct Art<'a> {
    dir: &'a Path,
    cache: HashMap<String, PathBuf>,
    pixels: u64,
    bytes: u64,
}
impl<'a> Art<'a> {
    pub fn new(dir: &'a Path) -> Self {
        Self {
            dir,
            cache: HashMap::new(),
            pixels: 100_000_000,
            bytes: 192 * 1024 * 1024,
        }
    }
    pub fn used(&self) -> bool {
        !self.cache.is_empty()
    }
    fn reserve(&mut self, n: u64) -> Result<()> {
        self.pixels = self
            .pixels
            .checked_sub(n)
            .context("PowerPoint image pixel budget exceeded")?;
        ensure!(self.cache.len() < 2000, "Too many PowerPoint images");
        Ok(())
    }
    fn save(&mut self, key: String, image: RgbaImage) -> Result<PathBuf> {
        let path = self.dir.join(format!("{}.png", id()));
        let mut out = BufWriter::new(File::create_new(&path)?);
        PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Sub)
            .write_image(
                &image,
                image.width(),
                image.height(),
                image::ExtendedColorType::Rgba8,
            )?;
        out.flush()?;
        self.bytes = self
            .bytes
            .checked_sub(out.get_ref().metadata()?.len())
            .context("PowerPoint image size budget exceeded")?;
        self.cache.insert(key, path.clone());
        Ok(path)
    }
    pub fn shape(&mut self, shape: &str, color: u32, rect: Rect) -> Result<PathBuf> {
        let (w, h) = rect.pixels(if shape == "rect" { 96. } else { 640. });
        let key = format!("shape:{shape}:{color}:{w}:{h}");
        if let Some(p) = self.cache.get(&key) {
            return Ok(p.clone());
        }
        self.reserve(w as u64 * h as u64)?;
        let ink = Rgba(color.to_be_bytes());
        let data = RgbaImage::from_fn(w, h, |x, y| {
            let x = (x as f64 + 0.5) / w as f64 * 2. - 1.;
            let y = (y as f64 + 0.5) / h as f64 * 2. - 1.;
            let opaque = match shape {
                "ellipse" => x * x + y * y <= 1.,
                "triangle" => x.abs() <= (y + 1.) / 2.,
                "diamond" => x.abs() + y.abs() <= 1.,
                "roundRect" => {
                    let r = w.min(h) as f64 * 0.22;
                    let dx = ((x.abs() - 1.) * w as f64 + r).max(0.);
                    let dy = ((y.abs() - 1.) * h as f64 + r).max(0.);
                    dx * dx + dy * dy <= r * r
                }
                _ => true,
            };
            if opaque { ink } else { Rgba([0; 4]) }
        });
        self.save(key, data)
    }
    pub fn picture(
        &mut self,
        package: &Package,
        path: &str,
        rect: Rect,
        crop: [f64; 4],
        flip: [bool; 2],
    ) -> Result<Option<PathBuf>> {
        let Some(data) = package.parts.get(path) else {
            return Ok(None);
        };
        let (w, h) = rect.pixels(1920.);
        let key = format!("pic:{path}:{w}:{h}:{crop:?}:{flip:?}");
        if let Some(p) = self.cache.get(&key) {
            return Ok(Some(p.clone()));
        }
        let format = image::guess_format(data)?;
        ensure!(
            matches!(
                format,
                Format::Png | Format::Jpeg | Format::Gif | Format::Bmp | Format::WebP
            ),
            "Unsupported embedded PowerPoint image"
        );
        let (width, height) =
            ImageReader::with_format(Cursor::new(data), format).into_dimensions()?;
        ensure!(
            width > 0 && height > 0 && width as u64 * height as u64 <= 24_000_000,
            "Oversized embedded PowerPoint image"
        );
        self.reserve(width as u64 * height as u64 + w as u64 * h as u64)?;
        let mut reader = ImageReader::with_format(Cursor::new(data), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let mut im = reader.decode()?;
        let pct = |v: f64, n: u32| (v.clamp(0., 100000.) * n as f64 / 100000.).round() as u32;
        let (x, y) = (pct(crop[0], width), pct(crop[1], height));
        let (cw, ch) = (
            (width - pct(crop[2], width)).saturating_sub(x),
            (height - pct(crop[3], height)).saturating_sub(y),
        );
        ensure!(cw > 0 && ch > 0, "Empty PowerPoint image crop");
        if (cw, ch) != (width, height) {
            im = im.crop_imm(x, y, cw, ch);
        }
        if flip[0] {
            im = im.fliph();
        }
        if flip[1] {
            im = im.flipv();
        }
        let raster = if (w, h) == (cw, ch) {
            im
        } else {
            ensure!(
                cw as u64 * h as u64 <= 32_000_000 && ch as u64 * w as u64 <= 32_000_000,
                "Oversized PowerPoint image transformation"
            );
            im.resize_exact(w, h, image::imageops::FilterType::Triangle)
        };
        Ok(Some(self.save(key, raster.into_rgba8())?))
    }
}
