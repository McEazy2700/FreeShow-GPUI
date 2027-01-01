//! CPU-only PDF import. One PNG per page backs all of the available views,
//! so changing the selected layout never parses or renders the PDF again.
use crate::show::{Show, id};
use anyhow::{Context, Result, ensure};
use hayro::{
    PixmapSettings, RenderCache, RenderSettings,
    hayro_interpret::{InterpreterSettings, InterpreterWarning},
    hayro_syntax::Pdf,
    vello_cpu::color::palette::css::WHITE,
};
use image::{
    ExtendedColorType, ImageEncoder,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use serde_json::{Value as V, json};
use std::{
    fs::File,
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};
mod limits;
pub(crate) fn preflight_thumbnail(pdf: &Pdf) -> Result<()> {
    limits::preflight(pdf)
}
use limits::MIB;
#[cfg(test)]
mod tests;

const MAX_INPUT: u64 = 48 * MIB;
const MAX_OUTPUT: u64 = 384 * MIB;
const MAX_PIXELS: u64 = 420_000_000;

#[derive(Clone, Copy)]
enum Split {
    None,
    Vertical(i32),
    Horizontal(i32),
}
#[derive(Clone, Copy)]
struct Plan {
    scale: f32,
    split: Split,
    pixels: u64,
}

impl Plan {
    fn for_page(w: f32, h: f32) -> Result<Self> {
        // Only offer zoomed halves when the slide's aspect ratio benefits.
        // A single raster at most twice the area of a 1080p frame is shared.
        let (mw, mh) = if w / h < 1.35 {
            (1920., 2160.)
        } else if w / h > 2.1 {
            (3840., 1080.)
        } else {
            (1920., 1080.)
        };
        let scale = (mw / w).min(mh / h);
        let (x, y) = ((w * scale) as u32, (h * scale) as u32);
        ensure!(
            scale.is_finite() && x >= 1 && y >= 1 && x as u64 * y as u64 <= 4_147_200,
            "Unsupported PDF page aspect ratio"
        );
        let split = if y > 1080 {
            Split::Vertical(y as i32)
        } else if x > 1920 {
            Split::Horizontal(x as i32)
        } else {
            Split::None
        };
        Ok(Self {
            scale,
            split,
            pixels: x as u64 * y as u64,
        })
    }
}

struct Page {
    path: PathBuf,
    number: usize,
    split: Split,
    unresolved: bool,
}

impl Page {
    fn item(&self, x: i32, y: i32, w: i32, h: i32) -> V {
        json!({"type":"media","src":self.path,"style":format!("left:{x}px;top:{y}px;width:{w}px;height:{h}px;")})
    }
    fn add(&self, s: &mut Show, label: &str, items: Vec<V>) -> V {
        let key = id();
        let notes = if self.unresolved {
            "Some PDF annotations had no printable appearance."
        } else {
            ""
        };
        s.data["slides"][&key] = json!({"group":label,"settings":{"color":"#000000"},"items":items,"notes":notes,"gpuiPdfPage":self.number});
        json!({"id":key,"transition":{"type":"none","duration":0}})
    }
    fn zoom(&self, s: &mut Show, views: &mut Vec<V>, full: &V) {
        // FreeShow's 1920×1080 stage clips the part of the image outside
        // these boxes. Both halves therefore refer to exactly the same file.
        let (first, second, a, b) = match self.split {
            Split::Vertical(h) => (
                self.item(0, 0, 1920, h),
                self.item(0, 1080 - h, 1920, h),
                "top",
                "bottom",
            ),
            Split::Horizontal(w) => (
                self.item(0, 0, w, 1080),
                self.item(1920 - w, 0, w, 1080),
                "left",
                "right",
            ),
            Split::None => {
                views.push(full.clone());
                return;
            }
        };
        views.push(self.add(s, &format!("Page {} • {a}", self.number), vec![first]));
        views.push(self.add(s, &format!("Page {} • {b}", self.number), vec![second]));
    }
}

fn document(name: &str, pages: &[Page]) -> Result<Show> {
    let mut s = Show::new(name, &[]);
    let main = s.layout().to_owned();
    s.data["slides"] = json!({});
    s.data["origin"] = json!("pdf");
    let mut full = vec![];
    let mut zoom = vec![];
    let mut spreads = vec![];
    for page in pages {
        let item = page.add(
            &mut s,
            &format!("Page {}", page.number),
            vec![page.item(0, 0, 1920, 1080)],
        );
        page.zoom(&mut s, &mut zoom, &item);
        full.push(item);
    }
    if zoom.len() > full.len() {
        s.data["layouts"][id()] = json!({"name":"Split pages","slides":zoom,"notes":""});
    }
    if pages.len() > 1 {
        for pair in pages.chunks(2) {
            if let [left, right] = pair {
                let label = format!("Pages {}–{}", left.number, right.number);
                let entry = left.add(
                    &mut s,
                    &label,
                    vec![left.item(0, 0, 960, 1080), right.item(960, 0, 960, 1080)],
                );
                spreads.push(entry);
            } else {
                spreads.push(full[pair[0].number - 1].clone());
            }
        }
        s.data["layouts"][id()] = json!({"name":"Two pages","slides":spreads,"notes":""});
    }
    s.data["layouts"][main] = json!({"name":"Full pages","slides":full,"notes":""});
    s.compile()?;
    Ok(s)
}

pub(super) fn read(path: &Path) -> Result<Show> {
    convert(path, &crate::home().join("imports"))
}

fn convert(path: &Path, imports: &Path) -> Result<Show> {
    let f = File::open(path)?;
    let info = f.metadata()?;
    ensure!(
        info.is_file() && info.len() <= MAX_INPUT,
        "Choose a PDF no larger than 48 MiB"
    );
    let mut data = Vec::with_capacity(info.len() as usize);
    f.take(MAX_INPUT + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MAX_INPUT,
        "PDF grew beyond 48 MiB while reading"
    );
    ensure!(
        data[..data.len().min(1024)]
            .windows(5)
            .any(|w| w == b"%PDF-"),
        "Missing PDF header"
    );
    let pdf = Pdf::new(data).map_err(|e| anyhow::anyhow!("Cannot open PDF • {e}"))?;
    limits::preflight(&pdf)?;
    let plans = pdf
        .pages()
        .iter()
        .map(|p| {
            let (w, h) = p.render_dimensions();
            Plan::for_page(w, h)
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        plans.iter().map(|p| p.pixels).sum::<u64>() <= MAX_PIXELS,
        "PDF exceeds 420 megapixels of rendered pages"
    );
    std::fs::create_dir_all(imports)?;
    let stage = tempfile::Builder::new()
        .prefix("pdf-")
        .tempdir_in(imports)?;
    let mut pages = Vec::with_capacity(plans.len());
    let mut output_left = MAX_OUTPUT;
    let flags = Arc::new(AtomicU8::new(0));
    let capture = flags.clone();
    let interpreter = InterpreterSettings {
        warning_sink: Arc::new(move |warning| {
            capture.fetch_or(
                match warning {
                    InterpreterWarning::ImageDecodeFailure => 1,
                    InterpreterWarning::UnsupportedFont => 2,
                    _ => 4,
                },
                Ordering::Relaxed,
            );
        }),
        ..Default::default()
    };
    let settings = RenderSettings::default();
    // Release retained fonts/images periodically, keeping only one output
    // bitmap and one PNG encoder alive at a time.
    for chunk in pdf.pages().chunks(8) {
        let cache = RenderCache::new();
        for page in chunk {
            let plan = plans[pages.len()];
            let number = pages.len() + 1;
            flags.store(0, Ordering::Relaxed);
            if page.raw().contains_key(b"Contents") {
                let bytes = page
                    .page_stream()
                    .with_context(|| format!("Invalid content on PDF page {number}"))?;
                ensure!(
                    bytes.len() as u64 <= 8 * MIB,
                    "Oversized content on PDF page {number}"
                );
            }
            let pixmap = hayro::render(
                page,
                &cache,
                &interpreter,
                &settings,
                &PixmapSettings {
                    x_scale: plan.scale,
                    y_scale: plan.scale,
                    bg_color: WHITE,
                },
            );
            let warnings = flags.load(Ordering::Relaxed);
            ensure!(
                warnings & 1 == 0,
                "Unable to decode an image on PDF page {number}"
            );
            ensure!(
                warnings & 2 == 0,
                "Unable to load a font on PDF page {number}"
            );
            let path = stage.path().join(format!("page-{number:04}.png"));
            let mut out = BufWriter::new(File::create_new(&path)?);
            PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Sub)
                .write_image(
                    pixmap.data_as_u8_slice(),
                    u32::from(pixmap.width()),
                    u32::from(pixmap.height()),
                    ExtendedColorType::Rgba8,
                )?;
            out.flush()?;
            output_left = output_left
                .checked_sub(out.get_ref().metadata()?.len())
                .context("PDF images exceed 384 MiB")?;
            pages.push(Page {
                path,
                number,
                split: plan.split,
                unresolved: warnings & 4 != 0,
            });
        }
    }
    let show = document(
        &path.file_stem().unwrap_or_default().to_string_lossy(),
        &pages,
    )?;
    let _ = stage.keep();
    Ok(show)
}
